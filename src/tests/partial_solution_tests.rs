use crate::report::Mismatch;
use crate::tests::{mismatches, test_task};
use crate::{Counted, Error, Mode, PartialSolution, Rng, Subtask};

const SUM: &str = "#include <iostream>
    int main() { int n; std::cin >> n; long long sum = 0; for (int i = 0; i < n; i++) { int a; std::cin >> a; sum += a; } std::cout << sum << '\\n'; }";

fn array(values: std::ops::RangeInclusive<i32>) -> impl Fn(&mut Rng) -> Counted<i32> + Send + Sync {
    move |rng| {
        let n = rng.random_range(1..=100);
        Counted(rng.random_vec(n, values.clone()))
    }
}

/// Runs `partial` against [`SUM`] on a subtask of small values and one whose
/// sums overflow `int`.
fn run_against_sum(partial: &str, passes_subtasks: &[usize]) {
    let (_dir, task) = test_task();
    task.with_solution(SUM)
        .with_subtask(Subtask::new(0, "").with_test(5, array(1..=100)))
        .with_subtask(Subtask::new(0, "").with_test(5, array(1..=1_000_000_000)))
        .with_partial_solution(PartialSolution::new("partial", partial).passes(passes_subtasks))
        .run_report(Mode::Files)
        .into_result()
        .unwrap();
}

#[test]
fn test_partial_solution_that_overflows() {
    run_against_sum(
        "#include <iostream>
        int main() { int n; std::cin >> n; int sum = 0; for (int i = 0; i < n; i++) { int a; std::cin >> a; sum += a; } std::cout << sum << '\\n'; }",
        &[0],
    );
}

#[test]
fn test_partial_solution_tle() {
    run_against_sum(
        "#include <iostream>
        int main() { int n; std::cin >> n; int sum = 0; for (int i = 0; i < n; i++) { int a; std::cin >> a; while (a--) sum++; } std::cout << sum << '\\n'; }",
        &[0],
    );
}

/// Through a volatile pointer: the compiler may turn a plain null write,
/// which is undefined, into anything, such as an endless loop.
#[test]
fn test_partial_solution_crash() {
    run_against_sum("int main() { volatile int* n = nullptr; *n = 1; }", &[]);
}

#[test]
fn test_partial_solution_tle_everywhere() {
    run_against_sum(
        "#include <iostream>
        int main() { int n; std::cin >> n; int sum = 0; for (int i = 0; i < n; i++) { long long a; std::cin >> a; while (a++) sum++; } std::cout << sum << '\\n'; }",
        &[],
    );
}

#[test]
fn test_partial_solution_that_is_never_broken_is_reported() {
    let echo = "#include <iostream>\nint main() { int n; std::cin >> n; std::cout << n << '\\n'; }";
    let (_dir, task) = test_task();
    let task = task
        .with_solution(echo)
        .with_subtask(Subtask::new(0, "first").with_test(2, |_rng| "1\n".to_owned()))
        .with_subtask(Subtask::new(0, "second").with_test(2, |_rng| "2\n".to_owned()))
        .with_partial_solution(PartialSolution::new("indistinguishable", echo).passes(&[0]))
        .with_min_failures(1)
        .with_max_tries(3);

    let mismatches = mismatches(task.run_report(Mode::Files));
    assert!(matches!(mismatches.as_slice(), [Mismatch::Passes { subtask: 1, solution: 0 }]), "got {mismatches:?}");
}

#[test]
fn test_partial_solution_with_unknown_subtask_index_is_rejected() {
    let solution = "int main() { return 0; }";
    let (_dir, task) = test_task();
    let task = task
        .with_solution(solution)
        .with_subtask(Subtask::new(0, "only subtask").with_test(1, |_rng| "1\n".to_owned()))
        .with_partial_solution(PartialSolution::new("partial", solution).passes(&[1]));

    assert!(matches!(
        task.run_report(Mode::Files).into_result(),
        Err(Error::InvalidSubtaskIndex {
            subtask: 1,
            num_subtasks: 1,
            solution: 0,
            ..
        })
    ));
}
