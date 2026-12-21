//! The final run of every solution on the finished tests, and the table of how each did.

use crate::generate::GeneratedTest;
use crate::progress::ScopedProgressBar;
use crate::report::{Mismatch, Report, SubtaskResult};
use crate::verdict::Verdict;
use crate::{Error, Result, Task, ToOutput};
use console::{Alignment, measure_text_width, pad_str};
use cpprunner::{RunResult, Runner};
use log::warn;

const OFFICIAL: &str = "official";

/// A row per solution with its points and a column per subtask. Rows are logged as the solutions
/// finish, so the columns leave room for the slowest time there can be, or for the skipped tests.
struct Table {
    name_width: usize,
    points_width: usize,
    column_widths: Vec<usize>,
}

impl Table {
    fn new<T: ToOutput>(task: &Task<T>, all_tests: &[Vec<GeneratedTest>]) -> Self {
        let names = task.partial_solutions.iter().map(|solution| solution.name.as_str());
        Self {
            name_width: names.chain([OFFICIAL]).map(measure_text_width).max().unwrap_or(0),
            points_width: task.subtasks.iter().map(|subtask| subtask.points).sum::<u32>().to_string().len(),
            column_widths: all_tests
                .iter()
                .map(|tests| {
                    let passed = format!("{} OK {}ms", tests.len(), task.limits.time_ms).len();
                    let skipped = format!("1 TLE {} skipped", tests.len()).len();
                    if task.options.fail_fast { passed.max(skipped) } else { passed }
                })
                .collect(),
        }
    }

    fn row<I: IntoIterator<Item = String>>(&self, name: &str, points: &str, cells: I) -> String {
        let name = pad_str(name, self.name_width, Alignment::Left, None);
        let points = pad_str(points, self.points_width, Alignment::Right, None);
        let cells = cells
            .into_iter()
            .zip(&self.column_widths)
            .map(|(cell, &width)| pad_str(&cell, width, Alignment::Left, None).into_owned());
        let columns: Vec<_> = [name.into_owned(), points.into_owned()].into_iter().chain(cells).collect();
        columns.join("   ").trim_end().to_owned()
    }

    fn header(&self) -> String {
        self.row("", "", (1..=self.column_widths.len()).map(|subtask| subtask.to_string()))
    }
}

/// `5 OK 12ms` with the slowest time, or `3 OK 1 WA 4 skipped`.
fn describe(result: &SubtaskResult) -> String {
    let mut parts: Vec<_> = result.verdicts.iter().map(|(verdict, count)| format!("{count} {verdict}")).collect();
    if result.skipped > 0 {
        parts.push(format!("{} skipped", result.skipped));
    }
    if result.passed() {
        parts.push(format!("{}ms", result.time_ms));
    }
    if parts.is_empty() { "no tests".to_owned() } else { parts.join(" ") }
}

impl<T: ToOutput> Task<T> {
    /// Leaves out the partial solutions that already did other than declared. Generation only finds one
    /// passing a subtask it should fail when it runs out of tries, so this records the rest.
    pub(crate) fn run_solutions(&self, all_tests: &[Vec<GeneratedTest>], runner: &Runner, report: &mut Report) -> Result<()> {
        let table = Table::new(self, all_tests);
        self.log_result(&table.header())?;

        report.official = self.run_solution(all_tests, runner, &self.solution_source, |_subtask_idx| false)?;
        self.log_result(&self.result_row(&table, OFFICIAL, &report.official))?;
        self.warn_about_unreproduced_passes("The official solution", |_subtask_idx| true, &report.official, all_tests);

        for (i, solution) in self.partial_solutions.iter().enumerate() {
            if Self::has_mismatch(&report.mismatches, i) {
                self.log_result(&format!("{}   not as declared", table.row(&solution.name, "-", [])))?;
                continue;
            }
            let results = self.run_solution(all_tests, runner, &solution.source, |subtask_idx| solution.should_fail(subtask_idx))?;
            self.log_result(&self.result_row(&table, &solution.name, &results))?;
            for subtask_idx in (0..self.subtasks.len()).filter(|&idx| results[idx].passed() && solution.should_fail(idx)) {
                self.record_mismatch(&mut report.mismatches, Mismatch::Passes { solution: i, subtask: subtask_idx });
            }
            self.warn_about_unreproduced_passes(&format!("Partial solution {} ({})", i + 1, solution.name), |idx| !solution.should_fail(idx), &results, all_tests);
            report.partials[i].results = results;
        }
        Ok(())
    }

    fn result_row(&self, table: &Table, name: &str, results: &[SubtaskResult]) -> String {
        let points: u32 = results.iter().zip(&self.subtasks).filter(|(result, _)| result.passed()).map(|(_, subtask)| subtask.points).sum();
        table.row(name, &points.to_string(), results.iter().map(describe))
    }

    /// Returns how the solution did on each subtask. With fail-fast, the subtasks `expected_to_fail`
    /// names skip their tests after the first failure.
    fn run_solution<F: Fn(usize) -> bool>(&self, all_tests: &[Vec<GeneratedTest>], runner: &Runner, program: &str, expected_to_fail: F) -> Result<Vec<SubtaskResult>> {
        let runs = all_tests
            .iter()
            .map(|subtask_tests| {
                subtask_tests
                    .iter()
                    .map(|test| runner.spawn_checked(program, test.input.clone(), test.output.clone(), &self.checker, self.limits))
                    .collect::<cpprunner::Result<Vec<_>>>()
            })
            .collect::<cpprunner::Result<Vec<_>>>()
            .map_err(Error::from_runner)?;

        let progress_bar = ScopedProgressBar::new(&self.logger, all_tests.iter().map(Vec::len).sum::<usize>() as u64);
        let mut results = Vec::new();
        for (subtask_idx, runs) in runs.into_iter().enumerate() {
            let stops_early = self.options.fail_fast && expected_to_fail(subtask_idx);
            let mut result = SubtaskResult::default();
            let count = runs.len();
            // Waited for in order, so the report does not depend on the order the runs finish in.
            // Breaking out drops, and so cancels, the subtask's remaining runs.
            for (test_idx, run) in runs.into_iter().enumerate() {
                let run = run.wait().map_err(Error::from_runner)?;
                progress_bar.inc(1);
                let verdict = Verdict::from(&run);
                *result.verdicts.entry(verdict).or_insert(0) += 1;
                if let RunResult::Ok { time_ms, memory_kb, output: true } = run {
                    result.time_ms = result.time_ms.max(time_ms);
                    result.memory_kb = result.memory_kb.max(memory_kb);
                }
                if verdict != Verdict::Ok && result.first_failure.is_none() {
                    result.first_failure = Some(test_idx);
                    if stops_early {
                        result.skipped = count - test_idx - 1;
                        progress_bar.inc(result.skipped as u64);
                        break;
                    }
                }
            }
            results.push(result);
        }
        Ok(results)
    }

    /// Every test already passed these solutions during generation, so this means flaky verdicts,
    /// usually from a solution right at the time limit.
    fn warn_about_unreproduced_passes<F: Fn(usize) -> bool>(&self, solution: &str, meant_to_pass: F, results: &[SubtaskResult], all_tests: &[Vec<GeneratedTest>]) {
        for (subtask_idx, subtask) in self.subtasks.iter().enumerate() {
            if meant_to_pass(subtask_idx) && !results[subtask_idx].passed() && !all_tests[subtask_idx].is_empty() {
                warn!("{solution} did not pass subtask {} ({}) when it was run on the finished tests.", subtask_idx + 1, subtask.name);
            }
        }
    }
}
