use crate::tests::test_task;
use crate::{Error, Result, Subtask};

/// What the subtask's generator makes of the seed.
fn input(subtask: Subtask<String>, generator: usize, seed: u64) -> Result<String> {
    test_task().1.subtask(subtask).generate_input(0, generator, seed)
}

#[test]
fn a_seed_decides_the_test() {
    let (_dir, task) = test_task();
    let task = task.subtask(Subtask::new(0, "t").test(1, |rng| rng.range(0..1_000_000)));
    let first = task.generate_input(0, 0, 99).unwrap();
    for seed in 0..50 {
        task.generate_input(0, 0, seed).unwrap();
    }
    assert_eq!(task.generate_input(0, 0, 99).unwrap(), first);
    assert_ne!(task.generate_input(0, 0, 100).unwrap(), first);
}

#[test]
fn a_validator_rejects_a_test_outside_the_constraints() {
    let bound = 10;
    let subtask = |n: i64| {
        Subtask::new(0, "t")
            .test(1, move |_rng| n.to_string())
            .validator(move |test| assert!(test.parse::<i64>().unwrap() <= bound, "too large"))
    };
    assert_eq!(input(subtask(7), 0, 0).unwrap(), "7\n");
    assert!(matches!(input(subtask(11), 0, 5), Err(Error::ValidatorRejected { subtask: 0, generator: 0, seed: 5, message }) if message == "too large"));
}

#[test]
#[allow(clippy::panic)]
fn a_panicking_generator_is_told_from_a_validator() {
    let subtask = Subtask::new(0, "t").test(1, |_rng| panic!("no test {}", "today")).validator(|_| ());
    assert!(matches!(input(subtask, 0, 5), Err(Error::GeneratorPanicked { subtask: 0, generator: 0, seed: 5, message }) if message == "no test today"));
}

#[test]
fn a_fixed_test_is_its_own_generator() {
    let subtask = || Subtask::new(0, "t").fixed_test("1 2\n".to_owned()).fixed_test("3 4\n".to_owned());
    assert_eq!((input(subtask(), 0, 5).unwrap(), input(subtask(), 1, 6).unwrap()), ("1 2\n".to_owned(), "3 4\n".to_owned()));
}

#[test]
fn whitespace_is_normalised_unless_turned_off() {
    for (normalised, expected) in [(true, "1 2\n"), (false, " 1  2 ")] {
        let (_dir, task) = test_task();
        let task = task.normalised_whitespace(normalised).subtask(Subtask::new(0, "t").fixed_test(" 1  2 ".to_owned()));
        assert_eq!(task.generate_input(0, 0, 0).unwrap(), expected);
    }
}
