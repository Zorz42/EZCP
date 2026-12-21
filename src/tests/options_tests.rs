use crate::RunOptions;
use crate::options::{CliOptions, Mode};

#[test]
fn no_arguments_means_files_mode() {
    let options = CliOptions::parse::<[&str; 0], &str>([]).unwrap();
    assert_eq!(options.run, RunOptions::default());
    assert_eq!(options.run.mode, Mode::Files);
    assert!(!options.help);
}

#[test]
fn report_options_are_recognised() {
    let options = CliOptions::parse(["--no-cache", "--json"]).unwrap();
    assert!(!options.run.cache && options.json);
    assert!(CliOptions::parse(["--keep-going"]).is_err(), "it always keeps going now");
}

#[test]
fn modes_are_recognised() {
    assert_eq!(CliOptions::parse(["--seeds"]).unwrap().run.mode, Mode::Seeds);
    assert_eq!(CliOptions::parse(["--serve"]).unwrap().run.mode, Mode::Serve);
    assert_eq!(CliOptions::parse(["--files"]).unwrap().run.mode, Mode::Files);
}

#[test]
fn two_different_modes_are_rejected() {
    let err = CliOptions::parse(["--seeds", "--serve"]).unwrap_err();
    assert!(err.to_string().contains("cannot both be given"), "{err}");
}

#[test]
fn the_same_mode_twice_is_fine() {
    assert_eq!(CliOptions::parse(["--seeds", "--seeds"]).unwrap().run.mode, Mode::Seeds);
}

#[test]
fn seeds_are_parsed_in_every_spelling() {
    assert_eq!(CliOptions::parse(["--seed", "42"]).unwrap().run.seed, Some(42));
    assert_eq!(CliOptions::parse(["--seed=42"]).unwrap().run.seed, Some(42));
    assert_eq!(CliOptions::parse(["--seed", "0xff"]).unwrap().run.seed, Some(255));
    assert_eq!(CliOptions::parse(["--seed", "18446744073709551615"]).unwrap().run.seed, Some(u64::MAX));
}

#[test]
fn a_bad_seed_is_rejected() {
    CliOptions::parse(["--seed", "nonsense"]).unwrap_err();
    CliOptions::parse(["--seed", "-1"]).unwrap_err();
    CliOptions::parse(["--seed"]).unwrap_err();
}

#[test]
fn unknown_arguments_are_rejected() {
    let err = CliOptions::parse(["--nonsense"]).unwrap_err();
    assert!(err.to_string().contains("--nonsense"), "{err}");
}

#[test]
fn jobs_are_parsed_in_every_spelling() {
    assert_eq!(CliOptions::parse::<[&str; 0], &str>([]).unwrap().run.jobs, None);
    assert_eq!(CliOptions::parse(["--jobs", "3"]).unwrap().run.jobs, Some(3));
    assert_eq!(CliOptions::parse(["--jobs=12"]).unwrap().run.jobs, Some(12));
}

#[test]
fn a_bad_number_of_jobs_is_rejected() {
    for arguments in [["--jobs", "0"].as_slice(), &["--jobs", "many"], &["--jobs", "-2"], &["--jobs"], &["--jobs="]] {
        let err = CliOptions::parse(arguments).unwrap_err();
        assert!(err.to_string().contains("jobs"), "{arguments:?} gave {err}");
    }
}

#[test]
fn fail_fast_is_recognised() {
    assert!(!CliOptions::parse(["--seeds"]).unwrap().run.fail_fast);
    assert!(CliOptions::parse(["--fail-fast", "--seeds"]).unwrap().run.fail_fast);
}

#[test]
fn help_is_recognised() {
    assert!(CliOptions::parse(["--help"]).unwrap().help);
    assert!(CliOptions::parse(["-h"]).unwrap().help);
}

#[test]
fn a_random_seed_is_a_new_one_every_time() {
    let seed = || CliOptions::parse(["--seed", "random"]).unwrap().run.seed;
    assert!(seed().is_some());
    assert_ne!(seed(), seed());
}
