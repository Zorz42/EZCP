use crate::report::{Mismatch, Verdict};
use crate::rng::Rng;
use crate::tests::{DOUBLE, test_files, test_task, wrong_when};
use crate::{Error, Mode, PartialSolution, Subtask, Task};
use serde_json::{Value, json};

fn number(range: std::ops::RangeInclusive<i64>) -> impl Fn(&mut Rng) -> String + Send + Sync {
    move |rng| format!("{}\n", rng.random_range(range.clone()))
}

fn two_subtasks(task: Task<String>) -> Task<String> {
    task.with_solution(DOUBLE)
        .with_subtask(Subtask::new(50, "small").with_test(6, number(1..=100)))
        .with_subtask(Subtask::new(50, "large").with_test(6, number(101..=1_000_000)))
}

#[test]
fn keep_going_records_every_mismatch_and_writes_no_tests() {
    let (dir, task) = test_task();
    let report = two_subtasks(task)
        // Declared to pass the large subtask, which it fails.
        .with_partial_solution(PartialSolution::new("small only", wrong_when("n > 100")).passes(&[0, 1]))
        // Declared to fail the small subtask, which it passes.
        .with_partial_solution(PartialSolution::new("correct", DOUBLE).passes(&[1]))
        .with_max_tries(10)
        .with_keep_going(true)
        .run_report(Mode::Files);

    assert!(matches!(report.error, Some(Error::DeclarationsMismatch { count: 2 })), "got {:?}", report.error);
    // In the order the subtasks are generated.
    assert!(matches!(report.mismatches.first(), Some(Mismatch::Passes { solution: 1, subtask: 0 })), "got {:?}", report.mismatches);
    let Some(Mismatch::Fails {
        solution: 0,
        subtask: 1,
        verdict: Verdict::WrongAnswer,
        test,
    }) = report.mismatches.get(1)
    else {
        unreachable!("got {:?}", report.mismatches);
    };
    assert!(test.input.trim().parse::<i64>().unwrap() > 100);
    assert_eq!(test.output.as_deref().map(str::trim), test.input.trim().parse::<i64>().ok().map(|n| (2 * n + 1).to_string()).as_deref());
    // Both still ran on every finished test.
    assert!(report.partials[0].results[0].passed() && !report.partials[0].results[1].passed());
    assert!(report.partials[1].results[0].passed() && report.partials[1].results[1].passed());
    assert_eq!(test_files(dir.path()), []);
}

#[test]
fn the_json_report_has_results_mismatches_and_tests() {
    let (_dir, task) = test_task();
    let report = two_subtasks(task)
        .with_partial_solution(PartialSolution::new("small only", wrong_when("n > 100")).passes(&[0]))
        .run_report(Mode::Files);
    assert!(report.error.is_none(), "got {:?}", report.error);

    let json: Value = serde_json::from_str(&report.to_json()).unwrap();
    assert_eq!(json["passed"], true);
    assert_eq!(json["error"], Value::Null);
    assert_eq!(json["subtasks"][1], json!({ "name": "large", "points": 50 }));
    assert_eq!(json["official"][0]["verdicts"]["OK"], 6);
    assert_eq!(json["partials"][0]["declared"], json!([0]));
    assert_eq!(json["partials"][0]["results"][0]["passed"], true);
    assert_eq!(json["partials"][0]["results"][1]["passed"], false);
    assert!(json["partials"][0]["results"][1]["first_failure"].is_u64());
    assert_eq!(json["mismatches"], json!([]));
    assert_eq!(json["tests"].as_array().map(Vec::len), Some(report.tests.len()));
    assert_eq!(json["tests"][0]["input_file"], "test.01.001.in");
}

#[test]
fn an_error_is_in_the_json_report_by_kind() {
    let (_dir, task) = test_task::<String>();
    let json: Value = serde_json::from_str(&task.run_report(Mode::Files).to_json()).unwrap();
    assert_eq!(json["passed"], false);
    assert_eq!(json["error"]["kind"], "MissingSolution");
}

#[test]
fn the_outcome_cache_spares_runs_it_has_seen() {
    let (dir, task) = test_task();
    let log = dir.path().join("runs.log");
    let counting = format!(
        "#include <cstdio>\nint main() {{ long long n; if (scanf(\"%lld\", &n) != 1) return 1; FILE* f = fopen({:?}, \"a\"); fputs(\"x\\n\", f); fclose(f); printf(\"%lld\\n\", 2 * n); }}",
        log.display().to_string()
    );
    let build = |task: Task<String>| {
        task.with_solution(DOUBLE)
            .with_subtask(Subtask::new(100, "all").with_test(5, number(1..=1_000_000_000)))
            .with_partial_solution(PartialSolution::new("counting", &counting).passes(&[0]))
            .with_cache(true)
            // Appends from runs at once can overwrite each other on Windows.
            .with_jobs(1)
    };
    let runs = || std::fs::read_to_string(&log).unwrap().lines().count();

    build(task).run_report(Mode::Files).into_result().unwrap();
    // The final run finds what generation ran.
    assert_eq!(runs(), 5);
    build(Task::new("again", dir.path())).run_report(Mode::Files).into_result().unwrap();
    assert_eq!(runs(), 5);
}

#[test]
fn a_partial_min_failures_override_ends_the_hunt_sooner() {
    for (min_failures, files) in [(None, 10), (Some(1), 2)] {
        let (dir, task) = test_task();
        let partial = PartialSolution::new("always wrong", wrong_when("true"));
        let partial = match min_failures {
            Some(n) => partial.with_min_failures(0, n),
            None => partial,
        };
        task.with_solution(DOUBLE)
            .with_subtask(Subtask::new(100, "all").with_test(0, number(1..=1_000_000)))
            .with_partial_solution(partial)
            .run_report(Mode::Files)
            .into_result()
            .unwrap();
        assert_eq!(test_files(dir.path()).len(), files, "with {min_failures:?}");
    }
}

#[test]
fn runs_near_the_time_limit_are_measured_again() {
    let (dir, task) = test_task();
    let log = dir.path().join("runs.log");
    // MinGW's clock() measures wall time, which a loaded machine stretches.
    let cpu_ms = [
        "#ifdef _WIN32",
        "#include <windows.h>",
        "static long long cpu_ms() { FILETIME c, e, k, u; GetProcessTimes(GetCurrentProcess(), &c, &e, &k, &u); return ((long long)k.dwHighDateTime << 32 | k.dwLowDateTime) / 10000 + ((long long)u.dwHighDateTime << 32 | u.dwLowDateTime) / 10000; }",
        "#else",
        "#include <ctime>",
        "static long long cpu_ms() { return std::clock() * 1000LL / CLOCKS_PER_SEC; }",
        "#endif",
    ]
    .join("\n");
    let slow = format!(
        "#include <cstdio>\n{cpu_ms}\nint main() {{ long long n; if (scanf(\"%lld\", &n) != 1) return 1; while (cpu_ms() < 300) {{}} FILE* f = fopen({:?}, \"a\"); fputs(\"x\\n\", f); fclose(f); printf(\"%lld\\n\", 2 * n); }}",
        log.display().to_string()
    );
    task.with_solution(DOUBLE)
        .with_time_limit(500)
        .with_subtask(Subtask::new(100, "all").with_test(2, number(1..=1_000_000_000)))
        .with_partial_solution(PartialSolution::new("slow", &slow).passes(&[0]))
        .with_timing_retries(2)
        // Appends from runs at once can overwrite each other on Windows.
        .with_jobs(1)
        .run_report(Mode::Files)
        .into_result()
        .unwrap();
    // Three times each while generating; the report reuses the best, which is cached.
    assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), 2 * 3);
}
