use crate::report::Verdict;
use crate::tests::test_task;
use crate::{Error, Mode, Subtask, Task};

const RETURN_ZERO: &str = "int main() { return 0; }";
const PRINT_ONE: &str = "#include <iostream>\nint main() { std::cout << \"1\\n\"; }";

/// Eight tests in three subtasks.
fn with_three_subtasks(task: Task<String>) -> Task<String> {
    let subtask = |count: usize| (1..=count).fold(Subtask::new(0, ""), |subtask, i| subtask.with_test(1, move |_rng| format!("{i}\n")));
    task.with_solution_source(PRINT_ONE).with_subtask(subtask(3)).with_subtask(subtask(3)).with_subtask(subtask(2))
}

#[test]
fn a_task_without_subtasks_succeeds() {
    let (_dir, task) = test_task::<String>();
    task.with_solution_source(RETURN_ZERO).run_mode(Mode::Files).unwrap();
}

#[test]
fn create_with_empty_subtasks() {
    let (_dir, task) = test_task::<String>();
    task.with_solution_source(PRINT_ONE)
        .with_subtask(Subtask::new(0, ""))
        .with_subtask(Subtask::new(0, ""))
        .run_mode(Mode::Files)
        .unwrap();
}

#[test]
fn create_with_tests() {
    let (_dir, task) = test_task();
    with_three_subtasks(task).run_mode(Mode::Files).unwrap();
}

#[test]
fn create_with_custom_names() {
    let schemes: [fn(usize, usize, usize) -> String; 3] = [
        |test_id, subtask_id, id_in_subtask| format!("{subtask_id}_{id_in_subtask}_{test_id}"),
        |_test_id, subtask_id, id_in_subtask| format!("{subtask_id}_{id_in_subtask}"),
        |test_id, _subtask_id, _id_in_subtask| format!("{test_id}"),
    ];
    for name in schemes {
        let (dir, task) = test_task();
        with_three_subtasks(task)
            .with_input_file_name(move |a, b, c| format!("in_{}.txt", name(a, b, c)))
            .with_output_file_name(move |a, b, c| format!("out_{}.txt", name(a, b, c)))
            .run_mode(Mode::Files)
            .unwrap();
        assert_eq!(std::fs::read_dir(dir.path().join("tests")).unwrap().count(), 16);
    }
}

#[test]
fn test_fails_without_solution() {
    let (_dir, task) = test_task::<String>();
    assert!(matches!(task.run_mode(Mode::Files), Err(Error::MissingSolution)));
}

#[test]
fn test_times_out() {
    let (_dir, task) = test_task();
    let fibonacci = "#include <iostream>\nint fib(int a) { return a <= 2 ? 1 : fib(a - 1) + fib(a - 2); }\nint main() { std::cout << fib(100); }";
    let task = task
        .with_time_limit(100)
        .with_solution_source(fibonacci)
        .with_subtask(Subtask::new(0, "").with_test(1, |_rng| "1\n".to_owned()));
    assert!(matches!(task.run_mode(Mode::Files), Err(Error::OfficialSolutionFailed { verdict: Verdict::TimedOut, .. })));
}

#[test]
fn test_compile_error() {
    let (_dir, task) = test_task();
    let task = task
        .with_solution_source("int main() { this is a compile error }")
        .with_subtask(Subtask::new(0, "").with_test(1, |_rng| "1\n".to_owned()));
    assert!(matches!(task.run_mode(Mode::Files), Err(Error::CompileFailed { .. })));
}

#[test]
fn test_colliding_test_file_names_are_reported() {
    let (_dir, task) = test_task();
    let task = task
        .with_solution_source(RETURN_ZERO)
        .with_input_file_name(|_, _, _| "test.in".to_owned())
        .with_output_file_name(|_, _, _| "test.out".to_owned())
        .with_subtask(Subtask::new(0, "").with_test(1, |_rng| "1\n".to_owned()).with_test(1, |_rng| "2\n".to_owned()));
    assert!(matches!(task.run_mode(Mode::Files), Err(Error::DuplicateFileName { .. })));
}

#[test]
fn test_task_large_time_limit_does_not_panic() {
    let (_dir, task) = test_task();
    let _ = task
        .with_time_limit(1_000_000)
        .with_solution_source(RETURN_ZERO)
        .with_subtask(Subtask::new(0, "").with_test(1, |_rng| "\n".to_owned()))
        .run_mode(Mode::Files);
}
