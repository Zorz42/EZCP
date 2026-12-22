//! Generating one subtask's tests.
//!
//! Candidates are drawn, built and run a wave at a time on several threads, yet the outcome is that of
//! taking them one by one: a wave is judged in order, and where that order says to stop, the rest of
//! it is forgotten and the `Rng` put back to before them. So the tests do not depend on the threads.

use crate::error::catch_panic;
use crate::parallel::parallel_map;
use crate::progress::ScopedProgressBar;
use crate::report::{FailedTest, Mismatch, excerpt};
use crate::rng::Rng;
use crate::stub::stable_hash;
use crate::verdict::Verdict;
use crate::whitespace::trim_whitespace_owned;
use crate::{Error, Result, Subtask, Task, ToOutput};
use console::style;
use cpprunner::{RunHandle, RunResult, Runner};
use log::{error, warn};
use std::collections::{HashSet, VecDeque};
use std::sync::Arc;

/// Repeats a generator may produce in its initial batch before it is given up on; one with a small
/// range may never reach its count.
const MAX_REPEATED_TESTS: usize = 100;

pub struct GeneratedTest {
    pub generator: usize,
    pub seed: u64,
    pub input: Arc<str>,
    pub answer: Answer,
}

/// What the official solution made of a test.
pub struct Answer {
    /// Normalised.
    pub output: Arc<str>,
    pub time_ms: u64,
    pub memory_kb: u64,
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
    answer: Answer,
    /// Whether the checker accepts the answer's output as an answer to the same input.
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
    fn normalise(&self, text: String) -> String {
        if self.trim_whitespace { trim_whitespace_owned(text) } else { text }
    }

    /// Shared by generation and serving, so a served test matches its file byte for byte. Writing the
    /// test out counts as the generator's.
    pub(crate) fn generate_input(&self, subtask: usize, generator: usize, seed: u64) -> Result<String> {
        let Subtask { generators, validator, .. } = &self.subtasks[subtask];
        let panicked = |message| Error::GeneratorPanicked { subtask, generator, seed, message };
        let test = catch_panic(|| (generators[generator].build)(&mut Rng::from_seed(seed))).map_err(panicked)?;
        if let Some(validator) = validator {
            catch_panic(|| validator(&test)).map_err(|message| Error::ValidatorRejected { subtask, generator, seed, message })?;
        }
        Ok(self.normalise(catch_panic(|| test.to_output()).map_err(panicked)?))
    }

    /// Also shared by the two. An error if the official solution failed.
    pub(crate) fn official_answer(&self, result: RunResult, subtask: usize, generator: usize, seed: u64) -> Result<Answer> {
        let verdict = match result {
            RunResult::Ok { output, time_ms, memory_kb } => {
                return Ok(Answer {
                    output: self.normalise(output).into(),
                    time_ms,
                    memory_kb,
                });
            }
            RunResult::TimedOut => Verdict::TimedOut,
            RunResult::MemoryLimitExceeded => Verdict::MemoryLimitExceeded,
            RunResult::ExitCode(_) | RunResult::Signal(_) | RunResult::OutputLimitExceeded => Verdict::Crashed,
        };
        Err(Error::OfficialSolutionFailed { subtask, generator, seed, verdict })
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
            good,
            bad,
            targets,
            failures: vec![0; self.partial_solutions.len()],
            tried_inputs: HashSet::new(),
            tests: Vec::new(),
            mismatches,
        };

        let total_initial: usize = subtask.generators.iter().map(|generator| generator.count).sum();
        let found_progress_bar = ScopedProgressBar::new(total_initial + progress_target);
        let tries_progress_bar = ScopedProgressBar::new(self.max_tries);

        generation.generate_initial_tests(rng, &found_progress_bar)?;
        generation.hunt_for_failures(rng, &found_progress_bar, &tries_progress_bar)?;
        if !subtask.generators.is_empty() {
            generation.report_failures();
        }

        let mut tests = generation.tests;
        let fixed = tests.iter().take_while(|test| subtask.generators[test.generator].is_fixed).count();
        rng.shuffle(&mut tests[fixed..]);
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

    fn subtask(&self) -> &'task Subtask<T> {
        &self.task.subtasks[self.subtask_idx]
    }

    /// Draws `count` candidates, the i-th from the generator `pick` chooses for `i`, and runs the
    /// official solution on the new inputs, then the good solutions and `bad` where it finished. To
    /// stop before a candidate, the caller puts `rng` back to its `rng_before`, and the candidate is as
    /// good as never drawn.
    fn wave(&self, rng: &mut Rng, count: usize, mut pick: impl FnMut(&mut Rng, usize) -> usize, bad: &[IndexedProgram]) -> Vec<Candidate> {
        let draws: Vec<_> = (0..count)
            .map(|i| {
                let rng_before = rng.clone();
                let generator = pick(rng, i);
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
        let texts = parallel_map(draws, self.task.options.workers(), |draw| self.task.generate_input(self.subtask_idx, draw.generator, draw.seed));

        let mut hashes = HashSet::new();
        texts
            .into_iter()
            .map(|text| {
                let text = text?;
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
                let official = match self.task.official_answer(result, self.subtask_idx, draw.generator, draw.seed) {
                    Ok(answer) => Ok(self.start_partials(&input, answer, bad)?),
                    Err(err) => Err(err),
                };
                Ok(Some(Run { input, official }))
            })
            .collect()
    }

    fn start_partials(&self, input: &Input, answer: Answer, bad: &[IndexedProgram]) -> Result<Official> {
        let (checker, output) = (&self.task.checker, &answer.output);
        let accepted = self.runner.spawn_check(checker, input.text.clone(), output.clone(), output.clone()).map_err(Error::from_runner)?;
        let partials = self
            .good
            .iter()
            .chain(bad)
            .map(|&(i, program)| Ok((i, self.runner.spawn_checked(program, input.text.clone(), output.clone(), checker, self.task.limits)?)))
            .collect::<cpprunner::Result<_>>()
            .map_err(Error::from_runner)?;
        Ok(Official { answer, accepted, partials })
    }

    /// Waits for the candidate's runs. The official solution failing is an error; a solution meant to
    /// pass failing is recorded.
    fn judge(&mut self, draw: &Draw, run: Run, bad: &[IndexedProgram]) -> Result<Judgement> {
        let official = match run.official {
            Ok(official) => official,
            Err(err) => return self.task.write_failing_test([Some(&run.input.text), None, None]).and(Err(err)),
        };
        if !official.accepted.wait().map_err(Error::from_runner)? {
            self.task.write_failing_test([Some(&run.input.text), None, None])?;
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
                answer: official.answer,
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
                    expected: excerpt(&test.answer.output),
                    output: output.as_deref().map(excerpt),
                },
            },
        );
        if first {
            self.task.write_failing_test([Some(&test.input), Some(&test.answer.output), output.as_deref()])?;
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

    /// Kept whatever the bad solutions do, though failures on them count. A wave is drawn as if none of
    /// it were repeats, and ends where a repeat leaves the next draw to another generator.
    fn generate_initial_tests(&mut self, rng: &mut Rng, found_progress_bar: &ScopedProgressBar) -> Result<()> {
        // The generator of each test still to come, the fixed ones first so that no other test takes
        // their place.
        let mut generators: Vec<_> = self.subtask().generators.iter().enumerate().collect();
        generators.sort_by_key(|(_, generator)| !generator.is_fixed);
        let mut due: VecDeque<usize> = generators.iter().flat_map(|&(i, generator)| std::iter::repeat_n(i, generator.count)).collect();
        let mut repeats = 0;
        while !due.is_empty() {
            let owed = self.still_owed();
            for candidate in self.wave(rng, due.len().min(self.task.options.workers()), |_rng, i| due[i], &owed) {
                let generator = candidate.draw.generator;
                if due.front() != Some(&generator) {
                    *rng = candidate.draw.rng_before;
                    break;
                }
                if let Some(run) = candidate.run? {
                    let (test, _) = self.try_out(&candidate.draw, run, &owed)?;
                    self.tests.push(test);
                    found_progress_bar.inc(1);
                    due.pop_front();
                } else {
                    repeats += 1;
                }
                if repeats == MAX_REPEATED_TESTS {
                    let needed = self.subtask().generators[generator].count;
                    let missing = due.iter().filter(|&&i| i == generator).count();
                    warn!(
                        "Generator {} of subtask {} produced only {} of {needed} tests, because it kept repeating tests it had already generated.",
                        generator + 1,
                        self.subtask_idx + 1,
                        needed - missing
                    );
                    due.drain(..missing);
                }
                if due.front() != Some(&generator) {
                    repeats = 0;
                }
            }
        }
        Ok(())
    }

    /// Kept only if they break a solution: one that still owes failures, or one meant to pass. The
    /// target is per solution, as one test rarely breaks all of them.
    fn hunt_for_failures(&mut self, rng: &mut Rng, found_progress_bar: &ScopedProgressBar, tries_progress_bar: &ScopedProgressBar) -> Result<()> {
        let generators: Vec<usize> = (0..).zip(&self.subtask().generators).filter(|(_, generator)| !generator.is_fixed).map(|(i, _)| i).collect();
        if generators.is_empty() {
            return Ok(());
        }
        let max_tries = self.task.max_tries;
        // Both in a row. Repeats are not run, so they are no tries.
        let (mut tries, mut repeats) = (0, 0);
        while !self.nothing_is_owed() && tries < max_tries && repeats < max_tries {
            let owed = self.still_owed();
            // No more than the tries left, so they cannot run out mid-wave.
            let wave_size = self.task.options.workers().min(max_tries - tries);
            for candidate in self.wave(rng, wave_size, |rng, _| *rng.choose(&generators), &owed) {
                if self.nothing_is_owed() || repeats == max_tries {
                    *rng = candidate.draw.rng_before;
                    break;
                }
                let Some(run) = candidate.run? else {
                    repeats += 1;
                    continue;
                };
                (tries, repeats) = (tries + 1, 0);
                tries_progress_bar.inc(1);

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
        Ok(())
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
                self.subtask().name,
                self.failures[i],
                self.targets[i],
                i + 1,
                self.task.partial_solutions[i].name
            );
        }
    }
}
