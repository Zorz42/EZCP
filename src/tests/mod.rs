#![allow(clippy::expect_used)]

mod archiver_tests;
mod checker_tests;
mod feature_tests;
mod frankenstein_tests;
mod generic_tests;
mod golden_tests;
mod graph_tests;
mod options_tests;
mod partial_solution_tests;
mod report_tests;
mod rng_tests;
mod seed_mode_tests;
mod stub_tests;
mod subtask_tests;
mod to_output_tests;
mod trim_whitespace_tests;

use crate::report::{Mismatch, Report};
use crate::{Error, Mode, Rng, RunOptions, Task, ToOutput};
use std::path::Path;
use tempfile::TempDir;

pub const DOUBLE: &str = "#include <iostream>\nint main() { long long n; std::cin >> n; std::cout << 2 * n << '\\n'; }";

/// [`DOUBLE`], but one more where `condition` holds.
pub fn wrong_when(condition: &str) -> String {
    format!("#include <iostream>\nint main() {{ long long n; std::cin >> n; std::cout << (({condition}) ? 2 * n + 1 : 2 * n) << '\\n'; }}")
}

/// A generator of a number alone on its line.
pub fn number(range: std::ops::RangeInclusive<i64>) -> impl Fn(&mut Rng) -> String + Send + Sync {
    move |rng| format!("{}\n", rng.range(range.clone()))
}

/// The mismatches of a run that had to end with [`Error::DeclarationsMismatch`] for them.
pub fn mismatches(report: Report) -> Vec<Mismatch> {
    let count = report.mismatches.len();
    assert!(
        matches!(report.error, Some(Error::DeclarationsMismatch { count: reported }) if reported == count && count > 0),
        "got {:?} with {:?}",
        report.error,
        report.mismatches
    );
    report.mismatches
}

pub fn in_mode(mode: Mode) -> RunOptions {
    RunOptions { mode, ..RunOptions::default() }
}

/// In a fresh directory, deleted with the guard.
pub fn test_task<T: ToOutput>() -> (TempDir, Task<T>) {
    let dir = TempDir::new().unwrap();
    let task = Task::new("Test task", dir.path());
    (dir, task)
}

/// `(name, contents)` of every test file, sorted.
pub fn test_files(path: &Path) -> Vec<(String, String)> {
    let mut files: Vec<_> = std::fs::read_dir(path.join("tests"))
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            (entry.file_name().to_string_lossy().into_owned(), std::fs::read_to_string(entry.path()).unwrap())
        })
        .collect();
    files.sort();
    files
}
