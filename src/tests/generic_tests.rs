use crate::report::Verdict;
use crate::tests::test_task;
use crate::{Error, Mode, Subtask, Task, TestId};

const RETURN_ZERO: &str = "int main() { return 0; }";
const PRINT_ONE: &str = "#include <iostream>\nint main() { std::cout << \"1\\n\"; }";

/// Eight tests in three subtasks.
fn with_three_subtasks(task: Task<String>) -> Task<String> {
    let subtask = |count: usize| (1..=count).fold(Subtask::new(0, ""), |subtask, i| subtask.with_test(1, move |_rng| format!("{i}\n")));
    task.with_solution(PRINT_ONE).with_subtask(subtask(3)).with_subtask(subtask(3)).with_subtask(subtask(2))
}

#[test]
fn a_task_without_subtasks_succeeds() {
    let (_dir, task) = test_task::<String>();
    task.with_solution(RETURN_ZERO).run_report(Mode::Files).into_result().unwrap();
}

#[test]
fn create_with_empty_subtasks() {
    let (_dir, task) = test_task::<String>();
    task.with_solution(PRINT_ONE)
        .with_subtask(Subtask::new(0, ""))
        .with_subtask(Subtask::new(0, ""))
        .run_report(Mode::Files)
        .into_result()
        .unwrap();
}

#[test]
fn create_with_tests() {
    let (_dir, task) = test_task();
    with_three_subtasks(task).run_report(Mode::Files).into_result().unwrap();
}

#[test]
fn create_with_custom_names() {
    let schemes: [fn(TestId) -> String; 3] = [
        |id| format!("{}_{}_{}", id.subtask, id.index_in_subtask, id.index),
        |id| format!("{}_{}", id.subtask, id.index_in_subtask),
        |id| format!("{}", id.index),
    ];
    for name in schemes {
        let (dir, task) = test_task();
        with_three_subtasks(task)
            .with_input_file_name(move |id| format!("in_{}.txt", name(id)))
            .with_output_file_name(move |id| format!("out_{}.txt", name(id)))
            .run_report(Mode::Files)
            .into_result()
            .unwrap();
        assert_eq!(std::fs::read_dir(dir.path().join("tests")).unwrap().count(), 16);
    }
}

#[test]
fn test_fails_without_solution() {
    let (_dir, task) = test_task::<String>();
    assert!(matches!(task.run_report(Mode::Files).into_result(), Err(Error::MissingSolution)));
}

#[test]
fn test_times_out() {
    let (_dir, task) = test_task();
    let fibonacci = "#include <iostream>\nint fib(int a) { return a <= 2 ? 1 : fib(a - 1) + fib(a - 2); }\nint main() { std::cout << fib(100); }";
    let task = task
        .with_time_limit(100)
        .with_solution(fibonacci)
        .with_subtask(Subtask::new(0, "").with_test(1, |_rng| "1\n".to_owned()));
    assert!(matches!(
        task.run_report(Mode::Files).into_result(),
        Err(Error::OfficialSolutionFailed { verdict: Verdict::TimedOut, .. })
    ));
}

#[test]
fn test_compile_error() {
    let (_dir, task) = test_task();
    let task = task
        .with_solution("int main() { this is a compile error }")
        .with_subtask(Subtask::new(0, "").with_test(1, |_rng| "1\n".to_owned()));
    assert!(matches!(task.run_report(Mode::Files).into_result(), Err(Error::CompileFailed { .. })));
}

#[test]
fn test_colliding_test_file_names_are_reported() {
    let (_dir, task) = test_task();
    let task = task
        .with_solution(RETURN_ZERO)
        .with_input_file_name(|_| "test.in".to_owned())
        .with_output_file_name(|_| "test.out".to_owned())
        .with_subtask(Subtask::new(0, "").with_test(1, |_rng| "1\n".to_owned()).with_test(1, |_rng| "2\n".to_owned()));
    assert!(matches!(task.run_report(Mode::Files).into_result(), Err(Error::DuplicateFileName { .. })));
}

#[test]
fn test_task_large_time_limit_does_not_panic() {
    let (_dir, task) = test_task();
    let _ = task
        .with_time_limit(1_000_000)
        .with_solution(RETURN_ZERO)
        .with_subtask(Subtask::new(0, "").with_test(1, |_rng| "\n".to_owned()))
        .run_report(Mode::Files)
        .into_result();
}
