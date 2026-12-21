//! Generating one subtask's tests.
//!
//! Candidates are drawn, built and run a wave at a time on several threads, yet the outcome is that of
//! taking them one by one: a wave is judged in order, and where that order says to stop, the rest of
//! it is forgotten and the `Rng` put back to before them. So the tests do not depend on the threads.

use crate::error::panic_message;
use crate::parallel::parallel_map;
use crate::progress::ScopedProgressBar;
use crate::report::{FailedTest, Mismatch, excerpt};
use crate::rng::Rng;
use crate::stub::stable_hash;
use crate::subtask::Fault;
use crate::verdict::{Verdict, official_output};
use crate::whitespace::trim_whitespace_owned;
use crate::{Error, Result, Subtask, Task, ToOutput};
use console::style;
use cpprunner::{RunHandle, RunResult, Runner};
use log::{error, info, warn};
use std::collections::HashSet;
use std::sync::Arc;

/// Repeats a generator may produce in its initial batch before it is given up on; one with a small
/// range may never reach its count.
const MAX_REPEATED_TESTS: usize = 100;

pub struct GeneratedTest {
    pub generator: usize,
    pub seed: u64,
    pub input: Arc<str>,
    pub output: Arc<str>,
}

/// An index into `Task::partial_solutions`, and the program's source.
type IndexedProgram<'task> = (usize, &'task str);

struct Draw {
    generator: usize,
    seed: u64,
    /// Where the `Rng` goes back to if the draw's turn never comes.
    rng_before: Rng,
}

struct Input {
    text: Arc<str>,
    hash: u64,
}

struct Candidate {
    draw: Draw,
    /// `None` for an input tried before, which was not run. An error, such as the generator's panic,
    /// counts only once the candidate's turn comes, since an earlier one may already have ended the run.
    run: Result<Option<Run>>,
}

/// Its runs are only waited for once the candidate's turn comes; dropping it cancels those not yet started.
struct Run {
    input: Input,
    /// The official solution failing is kept apart from other errors, as its input is written out.
    official: Result<Official>,
}

struct Official {
    /// Normalised.
    output: Arc<str>,
    /// Whether the checker accepts the output as an answer to the same input.
    accepted: RunHandle<bool>,
    /// Of the good solutions and the bad ones that were run, by index into `Task::partial_solutions`.
    partials: Vec<(usize, RunHandle<RunResult<bool>>)>,
}

/// What a candidate's runs came to.
struct Judgement {
    test: GeneratedTest,
    broke_a_good_solution: bool,
    /// The bad solutions it broke.
    broken: Vec<usize>,
}

struct Generation<'task, T: ToOutput> {
    task: &'task Task<T>,
    runner: &'task Runner,
    subtask_idx: usize,
    subtask: &'task Subtask<T>,
    /// The partial solutions meant to pass this subtask and not yet seen failing it, and those meant
    /// to fail it; neither has any that did other than declared.
    good: Vec<IndexedProgram<'task>>,
    bad: Vec<IndexedProgram<'task>>,
    /// How many tests each solution meant to fail has to fail; indexed like `Task::partial_solutions`.
    targets: Vec<usize>,
    failures: Vec<usize>,
    tried_inputs: HashSet<u64>,
    tests: Vec<GeneratedTest>,
    mismatches: &'task mut Vec<Mismatch>,
}

impl<T: ToOutput> Task<T> {
    pub(crate) fn normalise_output(&self, raw: String) -> String {
        if self.trim_whitespace { trim_whitespace_owned(raw) } else { raw.trim().to_owned() + "\n" }
    }

    pub(crate) fn generate_input(&self, subtask_idx: usize, generator: usize, seed: u64) -> Result<String> {
        self.subtasks[subtask_idx]
            .generate_input(generator, seed, self.trim_whitespace)
            .map_err(|fault| fault.into_error(subtask_idx, generator, seed))
    }

    /// Logs the mismatch and records it, which leaves the solution out of the rest of the run.
    pub(crate) fn record_mismatch(&self, mismatches: &mut Vec<Mismatch>, mismatch: Mismatch) {
        let solution = mismatch.solution();
        let name = &self.partial_solutions[solution].name;
        let message = match &mismatch {
            Mismatch::Fails { subtask, verdict, test, .. } => format!(
                "Partial solution {} ({name}) got {} on the test of generator {} of subtask {} ({}) with seed {:#018x}, which it is declared to pass",
                solution + 1,
                verdict.code(),
                test.generator + 1,
                subtask + 1,
                self.subtasks[*subtask].name,
                test.seed
            ),
            Mismatch::Passes { subtask, .. } => format!(
                "Partial solution {} ({name}) passes subtask {} ({}), which it is declared to fail",
                solution + 1,
                subtask + 1,
                self.subtasks[*subtask].name
            ),
        };
        error!("{}", style(message).red().bright());
        mismatches.push(mismatch);
    }

    pub(crate) fn has_mismatch(mismatches: &[Mismatch], solution: usize) -> bool {
        mismatches.iter().any(|mismatch| mismatch.solution() == solution)
    }

    pub(crate) fn create_tests_for_subtask(&self, subtask_idx: usize, rng: &mut Rng, runner: &Runner, mismatches: &mut Vec<Mismatch>) -> Result<Vec<GeneratedTest>> {
        let subtask = &self.subtasks[subtask_idx];
        let (good, bad): (Vec<IndexedProgram>, Vec<IndexedProgram>) = self
            .partial_solutions
            .iter()
            .map(|solution| solution.source.as_str())
            .enumerate()
            .filter(|&(i, _)| !Self::has_mismatch(mismatches, i))
            .partition(|&(i, _)| !self.partial_solutions[i].should_fail(subtask_idx));
        let targets = self
            .partial_solutions
            .iter()
            .map(|solution| solution.min_failures.get(&subtask_idx).copied().unwrap_or(self.min_failures))
            .collect();
        let progress_target = if bad.is_empty() { 0 } else { self.min_failures };
        let mut generation = Generation {
            task: self,
            runner,
            subtask_idx,
            subtask,
            good,
            bad,
            targets,
            failures: vec![0; self.partial_solutions.len()],
            tried_inputs: HashSet::new(),
            tests: Vec::new(),
            mismatches,
        };

        let total_initial: usize = subtask.initial_counts.iter().sum();
        let found_progress_bar = ScopedProgressBar::new(&self.logger, (total_initial + progress_target) as u64);
        let tries_progress_bar = ScopedProgressBar::new(&self.logger, self.max_tries as u64);

        generation.stress_test(rng)?;
        generation.generate_initial_tests(rng, &found_progress_bar)?;
        generation.hunt_for_failures(rng, &found_progress_bar, &tries_progress_bar)?;
        if !generation.tests.is_empty() {
            generation.report_failures();
        }

        let mut tests = generation.tests;
        rng.shuffle(&mut tests);
        Ok(tests)
    }
}

impl<'task, T: ToOutput> Generation<'task, T> {
    /// Only these are run: the others can no longer change anything, and bad solutions are the slow
    /// ones, often running into the time limit.
    fn still_owed(&self) -> Vec<IndexedProgram<'task>> {
        self.bad.iter().copied().filter(|&(i, _)| self.owes(i)).collect()
    }

    fn owes(&self, solution: usize) -> bool {
        self.failures[solution] < self.targets[solution]
    }

    fn nothing_is_owed(&self) -> bool {
        !self.bad.iter().any(|&(i, _)| self.owes(i))
    }

    /// Draws `count` candidates from the generators `pick` chooses, and runs the official solution on
    /// the new inputs, then the good solutions and `bad` where it finished. To stop before a
    /// candidate, the caller puts `rng` back to its `rng_before`, and the candidate is as good as never
    /// drawn.
    fn wave(&self, rng: &mut Rng, count: usize, mut pick: impl FnMut(&mut Rng) -> usize, bad: &[IndexedProgram]) -> Vec<Candidate> {
        let draws: Vec<_> = (0..count)
            .map(|_| {
                let rng_before = rng.clone();
                let generator = pick(rng);
                Draw {
                    generator,
                    seed: rng.next_u64(),
                    rng_before,
                }
            })
            .collect();
        let inputs = self.build_inputs(&draws);
        let runs = self.start_runs(&draws, inputs, bad);
        draws.into_iter().zip(runs).map(|(draw, run)| Candidate { draw, run }).collect()
    }

    /// `None` for an input that is not new to both the earlier tests and the earlier draws.
    fn build_inputs(&self, draws: &[Draw]) -> Vec<Result<Option<Input>>> {
        let (subtask_idx, subtask, trim_whitespace) = (self.subtask_idx, self.subtask, self.task.trim_whitespace);
        let texts = parallel_map(draws, self.task.options.workers(), |draw| subtask.generate_input(draw.generator, draw.seed, trim_whitespace));

        let mut hashes = HashSet::new();
        draws
            .iter()
            .zip(texts)
            .map(|(draw, text)| {
                let text = text
                    .unwrap_or_else(|panic| Err(Fault::Generator(panic_message(&*panic))))
                    .map_err(|fault| fault.into_error(subtask_idx, draw.generator, draw.seed))?;
                let hash = stable_hash(&text);
                let is_new = !self.tried_inputs.contains(&hash) && hashes.insert(hash);
                Ok(is_new.then(|| Input { text: text.into(), hash }))
            })
            .collect()
    }

    /// Waits for the official solution's runs, but not for the partial solutions'.
    fn start_runs(&self, draws: &[Draw], inputs: Vec<Result<Option<Input>>>, bad: &[IndexedProgram]) -> Vec<Result<Option<Run>>> {
        // All queued before the first is waited for.
        let official_runs: Vec<Result<Option<(Input, RunHandle)>>> = inputs
            .into_iter()
            .map(|input| {
                let Some(input) = input? else { return Ok(None) };
                let run = self.runner.spawn(&self.task.solution_source, input.text.clone(), self.task.limits).map_err(Error::from_runner)?;
                Ok(Some((input, run)))
            })
            .collect();

        draws
            .iter()
            .zip(official_runs)
            .map(|(draw, run)| {
                let Some((input, run)) = run? else { return Ok(None) };
                let result = run.wait().map_err(Error::from_runner)?;
                let official = match official_output(result, self.subtask_idx, draw.generator, draw.seed) {
                    Ok(output) => Ok(self.start_partials(&input, self.task.normalise_output(output).into(), bad)?),
                    Err(err) => Err(err),
                };
                Ok(Some(Run { input, official }))
            })
            .collect()
    }

    fn start_partials(&self, input: &Input, output: Arc<str>, bad: &[IndexedProgram]) -> Result<Official> {
        let checker = &self.task.checker;
        let accepted = self.runner.spawn_check(checker, input.text.clone(), output.clone(), output.clone()).map_err(Error::from_runner)?;
        let partials = self
            .good
            .iter()
            .chain(bad)
            .map(|&(i, program)| Ok((i, self.runner.spawn_checked(program, input.text.clone(), output.clone(), checker, self.task.limits)?)))
            .collect::<cpprunner::Result<_>>()
            .map_err(Error::from_runner)?;
        Ok(Official { output, accepted, partials })
    }

    fn write_problem_file(&self, name: &str, contents: &str) -> Result<()> {
        let path = self.task.path.join(name);
        std::fs::write(&path, contents).map_err(Error::io(&path))
    }

    /// Waits for the candidate's runs. The official solution failing is an error; a solution meant to
    /// pass failing is recorded.
    fn judge(&mut self, draw: &Draw, run: Run, bad: &[IndexedProgram]) -> Result<Judgement> {
        let official = match run.official {
            Ok(official) => official,
            Err(err) => return self.write_problem_file("failing_test.in", &run.input.text).and(Err(err)),
        };
        if !official.accepted.wait().map_err(Error::from_runner)? {
            self.write_problem_file("failing_test.in", &run.input.text)?;
            return Err(Error::OfficialSolutionFailed {
                subtask: self.subtask_idx,
                generator: draw.generator,
                seed: draw.seed,
                verdict: Verdict::WrongAnswer,
            });
        }

        let mut judgement = Judgement {
            test: GeneratedTest {
                generator: draw.generator,
                seed: draw.seed,
                input: run.input.text,
                output: official.output,
            },
            broke_a_good_solution: false,
            broken: Vec::new(),
        };
        for (i, partial) in official.partials {
            let verdict = Verdict::from(&partial.wait().map_err(Error::from_runner)?);
            if verdict == Verdict::Ok {
                continue;
            }
            // One meant to pass may have left `good` earlier in the wave.
            if self.good.iter().any(|&(j, _)| j == i) {
                judgement.broke_a_good_solution = true;
                self.good_failed(i, verdict, &judgement.test)?;
            } else if bad.iter().any(|&(j, _)| j == i) {
                judgement.broken.push(i);
            }
        }
        Ok(judgement)
    }

    /// Records a solution meant to pass the subtask failing a test of it, which leaves it out of the
    /// rest of the run. The first such test is written out to debug it with.
    fn good_failed(&mut self, solution: usize, verdict: Verdict, test: &GeneratedTest) -> Result<()> {
        let Some(&(_, program)) = self.good.iter().find(|&&(i, _)| i == solution) else { return Ok(()) };
        self.good.retain(|&(i, _)| i != solution);
        // Outputs are not kept, so it is run again for its own.
        let output = match self.runner.spawn(program, test.input.clone(), self.task.limits).and_then(RunHandle::wait).map_err(Error::from_runner)? {
            RunResult::Ok { output, .. } => Some(output),
            _ => None,
        };
        let first = !self.mismatches.iter().any(|mismatch| matches!(mismatch, Mismatch::Fails { .. }));
        self.task.record_mismatch(
            self.mismatches,
            Mismatch::Fails {
                solution,
                subtask: self.subtask_idx,
                verdict,
                test: FailedTest {
                    generator: test.generator,
                    seed: test.seed,
                    input: excerpt(&test.input),
                    expected: excerpt(&test.output),
                    output: output.as_deref().map(excerpt),
                },
            },
        );
        if !first {
            return Ok(());
        }

        self.write_problem_file("failing_test.in", &test.input)?;
        self.write_problem_file("failing_test_correct_output.out", &test.output)?;
        let wrong_output = self.task.path.join("failing_test_wrong_output.out");
        match &output {
            Some(output) => self.write_problem_file("failing_test_wrong_output.out", output)?,
            None if wrong_output.is_file() => std::fs::remove_file(&wrong_output).map_err(Error::io(&wrong_output))?,
            None => {}
        }
        Ok(())
    }

    /// Returns the test, and whether it broke a solution: one meant to pass, or a bad one that still
    /// owed failures.
    fn try_out(&mut self, draw: &Draw, run: Run, bad: &[IndexedProgram]) -> Result<(GeneratedTest, bool)> {
        self.tried_inputs.insert(run.input.hash);
        let judgement = self.judge(draw, run, bad)?;
        let mut counted = judgement.broke_a_good_solution;
        for i in judgement.broken {
            if self.owes(i) {
                self.failures[i] += 1;
                counted = true;
            }
        }
        Ok((judgement.test, counted))
    }

    fn stress_test(&mut self, rng: &mut Rng) -> Result<()> {
        for generator in (0..self.subtask.num_generators()).filter(|_| self.subtask.stress_tests > 0) {
            info!("Stress testing generator {} of subtask {}", generator + 1, self.subtask_idx + 1);
            let progress_bar = ScopedProgressBar::new(&self.task.logger, self.subtask.stress_tests as u64);
            let mut left = self.subtask.stress_tests;
            while left > 0 {
                let wave = self.wave(rng, left.min(self.task.options.workers()), |_rng| generator, &[]);
                left -= wave.len();
                for candidate in wave {
                    if let Some(run) = candidate.run? {
                        self.judge(&candidate.draw, run, &[])?;
                    }
                    progress_bar.inc(1);
                }
            }
        }
        Ok(())
    }

    /// Kept whatever the bad solutions do, though failures on them count.
    fn generate_initial_tests(&mut self, rng: &mut Rng, found_progress_bar: &ScopedProgressBar) -> Result<()> {
        for (generator, &needed) in self.subtask.initial_counts.iter().enumerate() {
            let (mut got, mut repeats) = (0, 0);
            while got < needed && repeats < MAX_REPEATED_TESTS {
                let owed = self.still_owed();
                for candidate in self.wave(rng, (needed - got).min(self.task.options.workers()), |_rng| generator, &owed) {
                    if repeats == MAX_REPEATED_TESTS {
                        *rng = candidate.draw.rng_before;
                        break;
                    }
                    let Some(run) = candidate.run? else {
                        repeats += 1;
                        continue;
                    };
                    let (test, _) = self.try_out(&candidate.draw, run, &owed)?;
                    self.tests.push(test);
                    found_progress_bar.inc(1);
                    got += 1;
                }
            }
            if got < needed {
                warn!(
                    "Generator {} of subtask {} produced only {got} of {needed} tests, because it kept repeating tests it had already generated.",
                    generator + 1,
                    self.subtask_idx + 1
                );
            }
        }
        Ok(())
    }

    /// Kept only if they break a solution: one that still owes failures, or one meant to pass. The
    /// target is per solution, as one test rarely breaks all of them.
    fn hunt_for_failures(&mut self, rng: &mut Rng, found_progress_bar: &ScopedProgressBar, tries_progress_bar: &ScopedProgressBar) -> Result<()> {
        let subtask = self.subtask;
        let mut tries = 0;
        loop {
            let owed = self.still_owed();
            if owed.is_empty() || tries >= self.task.max_tries || subtask.num_generators() == 0 {
                return Ok(());
            }

            // No more than the tries left, so only finding every failure can end the hunt mid-wave.
            let wave_size = self.task.options.workers().min(self.task.max_tries - tries);
            for candidate in self.wave(rng, wave_size, |rng| subtask.pick_generator(rng).unwrap_or_default(), &owed) {
                if self.nothing_is_owed() {
                    *rng = candidate.draw.rng_before;
                    return Ok(());
                }
                tries += 1;
                tries_progress_bar.inc(1);
                let Some(run) = candidate.run? else { continue };

                let (test, broke_a_solution) = self.try_out(&candidate.draw, run, &owed)?;
                if broke_a_solution {
                    self.tests.push(test);
                    tries = 0;
                    tries_progress_bar.reset();
                    found_progress_bar.inc(1);
                    found_progress_bar.set_length(found_progress_bar.length().unwrap_or(0).max(found_progress_bar.position()));
                }
            }
        }
    }

    /// A bad solution that failed nothing passes the subtask, which is found now rather than in the
    /// final run, so it is left out of the remaining subtasks. Falling short of the target only
    /// weakens the tests, so that is logged.
    fn report_failures(&mut self) {
        let passing: Vec<_> = self.bad.iter().map(|&(i, _)| i).filter(|&i| self.targets[i] > 0 && self.failures[i] == 0).collect();
        for i in passing {
            self.task.record_mismatch(
                self.mismatches,
                Mismatch::Passes {
                    solution: i,
                    subtask: self.subtask_idx,
                },
            );
        }

        for &(i, _) in self.bad.iter().filter(|&&(i, _)| self.failures[i] > 0 && self.owes(i)) {
            error!(
                "Subtask {} ({}) only has {} of the {} tests that partial solution {} ({}) is supposed to fail.",
                self.subtask_idx + 1,
                self.subtask.name,
                self.failures[i],
                self.targets[i],
                i + 1,
                self.task.partial_solutions[i].name
            );
        }
    }
}
