use crate::archiver::archive_files;
use crate::generate::GeneratedTest;
use crate::options::Mode;
use crate::parallel::parallel_map;
use crate::progress::{ScopedProgressBar, TERMINAL};
use crate::report::{Mismatch, PartialReport, Report, SubtaskInfo, TestInfo};
use crate::rng::Rng;
use crate::stub::{Part, Stub, stable_hash};
use crate::{Error, Result, Task, TestId, ToOutput};
use console::style;
use cpprunner::{Check, Runner};
use log::{debug, warn};
use std::borrow::Cow;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

type TestFile<'test> = (String, Cow<'test, str>);

fn format_size(bytes: usize) -> String {
    let bytes = bytes as f32;
    if bytes < 1_000_000.0 {
        format!("{:.1}kB", bytes / 1_000.0)
    } else {
        format!("{:.2}MB", bytes / 1_000_000.0)
    }
}

/// The test the last run failed on: its input, the right output and the wrong one.
const FAILING_TEST_FILES: [&str; 3] = ["failing_test.in", "failing_test_correct_output.out", "failing_test_wrong_output.out"];

/// On Windows a virus scanner or the indexer often holds an old file open for a moment.
fn remove_with_retry<F: Fn(&Path) -> std::io::Result<()>>(path: &Path, remove: F) -> Result<()> {
    if !path.exists() {
        return Ok(());
    }
    for attempt in 1..5 {
        match remove(path) {
            Ok(()) => return Ok(()),
            Err(err) => debug!("Could not remove {} (attempt {attempt}): {err}", path.display()),
        }
        std::thread::sleep(Duration::from_millis(50 * attempt));
    }
    remove(path).map_err(Error::io(path))
}

fn describe_difference(first: &str, second: &str) -> String {
    const EXCERPT_WIDTH: usize = 24;

    fn excerpt(text: &str, offset: usize) -> String {
        let bytes = text.as_bytes();
        let end = offset.saturating_add(EXCERPT_WIDTH).min(bytes.len());
        // The cut may split a character.
        String::from_utf8_lossy(&bytes[offset.min(bytes.len())..end]).into_owned()
    }

    first.bytes().zip(second.bytes()).position(|(a, b)| a != b).map_or_else(
        || format!("one is {} bytes long and the other {}", first.len(), second.len()),
        |offset| {
            format!(
                "they first differ at byte {offset}, where the original has {:?} and the rebuilt one has {:?}",
                excerpt(first, offset),
                excerpt(second, offset)
            )
        },
    )
}

fn with_subtasks(all_tests: &[Vec<GeneratedTest>]) -> impl Iterator<Item = (usize, &GeneratedTest)> {
    all_tests.iter().enumerate().flat_map(|(subtask_idx, tests)| tests.iter().map(move |test| (subtask_idx, test)))
}

impl<T: ToOutput> Task<T> {
    /// Fills in `report` as it goes.
    pub(crate) fn create_tests(&self, seed: u64, report: &mut Report) -> Result<()> {
        let start_time = Instant::now();
        self.describe_task(seed, report);
        if self.subtasks.is_empty() {
            warn!("No subtasks defined.");
        }
        self.check_declared_subtasks_exist()?;
        if self.solution_source.is_empty() {
            return Err(Error::MissingSolution);
        }
        self.check_nothing_else_is_overwritten()?;

        TERMINAL.println(style(&self.name).bold().to_string()).ok();
        let runner = self.runner()?;
        self.compile_all(&runner)?;
        self.clear_last_run()?;
        let size = self.create_and_write_tests(seed, &runner, report);
        let tests = size.as_ref().map_or_else(|_| String::new(), |&size| format!("{} tests, {}, ", report.tests.len(), format_size(size)));
        // Also after a failure, which may take a random seed to repeat.
        let logged = self.log_result(&format!("{tests}seed {seed:#018x}, {:.2}s", start_time.elapsed().as_secs_f32()));
        size.and(logged)
    }

    fn describe_task(&self, seed: u64, report: &mut Report) {
        report.seed = Some(seed);
        report.subtasks = self
            .subtasks
            .iter()
            .map(|subtask| SubtaskInfo {
                name: subtask.name.clone(),
                points: subtask.points,
            })
            .collect();
        report.partials = self
            .partial_solutions
            .iter()
            .map(|solution| {
                let mut declared: Vec<_> = solution.passes_subtasks.iter().copied().collect();
                declared.sort_unstable();
                PartialReport {
                    name: solution.name.clone(),
                    declared,
                    results: Vec::new(),
                }
            })
            .collect();
    }

    /// A path such as `.` would otherwise lose the `tests` folder of a Rust project.
    fn check_nothing_else_is_overwritten(&self) -> Result<()> {
        let is_there = |path: &PathBuf| path.is_file() || fs::read_dir(path).is_ok_and(|mut entries| entries.next().is_some());
        match [self.tests_dir(), self.archive_file()].into_iter().find(is_there) {
            Some(path) if !self.results_file().exists() => Err(Error::NotFromEarlierRun { path }),
            _ => Ok(()),
        }
    }

    /// All at once, and before the last run's tests are removed, so that a typo does not cost them.
    fn compile_all(&self, runner: &Runner) -> Result<()> {
        let checker = if let Check::Program(source) = &self.checker { Some(source) } else { None };
        let partials = self.partial_solutions.iter().map(|solution| &solution.source);
        let sources: Vec<_> = std::iter::once(&self.solution_source).chain(checker).chain(partials).collect();
        let compiled = parallel_map(&sources, self.options.workers(), |source| runner.compile(source));
        compiled.into_iter().collect::<cpprunner::Result<()>>().map_err(Error::from_runner)
    }

    /// Replaces what an earlier failure left, `None` with nothing, so the files are always of one test.
    pub(crate) fn write_failing_test(&self, contents: [Option<&str>; 3]) -> Result<()> {
        for (name, contents) in FAILING_TEST_FILES.into_iter().zip(contents) {
            let path = self.path.join(name);
            match contents {
                Some(contents) => fs::write(&path, contents).map_err(Error::io(&path))?,
                None => remove_with_retry(&path, |path| fs::remove_file(path))?,
            }
        }
        Ok(())
    }

    /// The archive too, so a failed run does not leave the last one's behind.
    fn clear_last_run(&self) -> Result<()> {
        self.write_failing_test([None; 3])?;
        let tests_dir = self.tests_dir();
        remove_with_retry(&tests_dir, |path| fs::remove_dir_all(path))?;
        remove_with_retry(&self.archive_file(), |path| fs::remove_file(path))?;
        fs::create_dir_all(&tests_dir).map_err(Error::io(&tests_dir))?;
        fs::write(self.results_file(), "").map_err(Error::io(&self.results_file()))
    }

    /// Returns how many bytes the tests take.
    fn create_and_write_tests(&self, seed: u64, runner: &Runner, report: &mut Report) -> Result<usize> {
        let all_tests = self.generate_tests(seed, runner, &mut report.mismatches)?;
        self.check_tests_are_reproducible(&all_tests)?;
        let names = self.assign_file_names(&all_tests)?;
        report.tests = names
            .iter()
            .zip(with_subtasks(&all_tests))
            .map(|((input_file, output_file), (subtask, test))| TestInfo {
                subtask,
                generator: test.generator,
                seed: test.seed,
                input_file: input_file.clone(),
                output_file: output_file.clone(),
            })
            .collect();

        self.run_solutions(&all_tests, runner, report)?;
        if !report.mismatches.is_empty() {
            return Err(Error::DeclarationsMismatch { count: report.mismatches.len() });
        }
        // Only now, so a failed run leaves no tests.
        self.write_tests(names, &all_tests)
    }

    fn generate_tests(&self, seed: u64, runner: &Runner, mismatches: &mut Vec<Mismatch>) -> Result<Vec<Vec<GeneratedTest>>> {
        let mut rng = Rng::from_seed(seed);
        let mut all_tests = Vec::new();
        for (subtask_idx, subtask) in self.subtasks.iter().enumerate() {
            let progress = format!("[{}/{}] {}", subtask_idx + 1, self.subtasks.len(), subtask.name);
            TERMINAL.println(style(progress).cyan().to_string()).ok();
            all_tests.push(self.create_tests_for_subtask(subtask_idx, &mut rng, runner, mismatches)?);
        }
        Ok(all_tests)
    }

    fn write_tests(&self, names: Vec<(String, String)>, all_tests: &[Vec<GeneratedTest>]) -> Result<usize> {
        let files = self.test_files(names, all_tests);
        let tests_dir = self.tests_dir();
        for (name, contents) in &files {
            let path = tests_dir.join(name);
            fs::write(&path, contents.as_bytes()).map_err(Error::io(&path))?;
        }
        archive_files(&files, &self.archive_file(), self.options.workers())?;
        Ok(files.iter().map(|(_, contents)| contents.len()).sum())
    }

    /// Nothing stops a generator from using randomness other than its `Rng`; this catches one before
    /// its seeds are written down.
    fn check_tests_are_reproducible(&self, all_tests: &[Vec<GeneratedTest>]) -> Result<()> {
        let times = self.options.num_reproducibility_checks();
        let tests: Vec<_> = with_subtasks(all_tests).collect();
        if times == 0 || tests.is_empty() {
            return Ok(());
        }

        debug!("Checking that all {} tests can be rebuilt from their seeds ({times} times each)", tests.len());
        let progress_bar = ScopedProgressBar::new(tests.len() * times);
        let mismatches = parallel_map(&tests, self.options.workers(), |&(subtask_idx, test)| {
            (1..=times).find_map(|attempt| {
                // A generator that panics on a seed it built a test from is not reproducible either.
                let rebuilt = self.generate_input(subtask_idx, test.generator, test.seed).unwrap_or_else(|err| err.to_string());
                progress_bar.inc(1);
                (*rebuilt != *test.input).then_some((attempt, rebuilt))
            })
        });

        for (&(subtask_idx, test), mismatch) in tests.iter().zip(mismatches) {
            if let Some((attempt, rebuilt)) = mismatch {
                return Err(Error::GeneratorNotReproducible {
                    subtask: subtask_idx,
                    generator: test.generator,
                    seed: test.seed,
                    attempt,
                    attempts: times,
                    details: describe_difference(&test.input, &rebuilt),
                });
            }
        }
        Ok(())
    }

    fn assign_file_names(&self, all_tests: &[Vec<GeneratedTest>]) -> Result<Vec<(String, String)>> {
        let mut names = Vec::new();
        let mut used_names = HashSet::new();
        for (subtask_idx, subtask_tests) in all_tests.iter().enumerate() {
            for test_in_subtask in 0..subtask_tests.len() {
                let id = TestId {
                    index: names.len(),
                    subtask: subtask_idx,
                    index_in_subtask: test_in_subtask,
                };
                let files = (self.file_names)(id);
                if let Some(name) = [&files.0, &files.1].into_iter().find(|&name| !used_names.insert(name.clone())) {
                    return Err(Error::DuplicateFileName { name: name.clone() });
                }
                names.push(files);
            }
        }
        Ok(names)
    }

    fn test_files<'test>(&self, names: Vec<(String, String)>, all_tests: &'test [Vec<GeneratedTest>]) -> Vec<TestFile<'test>> {
        let mut files = Vec::with_capacity(2 * names.len());
        for ((input_name, output_name), (subtask, test)) in names.into_iter().zip(with_subtasks(all_tests)) {
            for (name, part, contents) in [(input_name, Part::Input, &test.input), (output_name, Part::Output, &test.answer.output)] {
                let contents = if self.options.mode == Mode::Files {
                    Cow::Borrowed(&**contents)
                } else {
                    let stub = Stub {
                        subtask,
                        generator: test.generator,
                        seed: test.seed,
                        part,
                        hash: Some(stable_hash(contents)),
                    };
                    Cow::Owned(stub.to_line())
                };
                files.push((name, contents));
            }
        }
        files
    }

    /// Otherwise a wrong (usually 1-based) index silently makes a solution one that fails everywhere.
    fn check_declared_subtasks_exist(&self) -> Result<()> {
        for (partial_idx, solution) in self.partial_solutions.iter().enumerate() {
            // The smallest, so the error does not depend on hash order.
            if let Some(&subtask) = solution.passes_subtasks.iter().filter(|&&idx| idx >= self.subtasks.len()).min() {
                return Err(Error::InvalidSubtaskIndex {
                    solution: partial_idx,
                    solution_name: solution.name.clone(),
                    subtask,
                    num_subtasks: self.subtasks.len(),
                });
            }
        }
        Ok(())
    }
}
