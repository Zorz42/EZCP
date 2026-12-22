//! Pins the bytes seeds produce: a stub names a generator and a seed, so changing these silently
//! changes or invalidates every test set ever written.

use crate::generators::Graph;
use crate::rng::Rng;
use crate::stub::stable_hash;
use crate::tests::{DOUBLE, in_mode, test_files, wrong_when};
use crate::{Mode, PartialSolution, RunOptions, Subtask, Task, ToOutput};
use std::path::Path;
use tempfile::TempDir;

fn graph_hash(seed: u64, build: fn(&mut Rng) -> Graph) -> u64 {
    stable_hash(&build(&mut Rng::from_seed(seed)).to_output())
}

#[test]
fn graph_constructors_are_frozen() {
    let builders: [(&str, fn(&mut Rng) -> Graph, [u64; 2]); 11] = [
        ("empty", |rng| Graph::empty(rng, 7), [0x835d_37e1_d55b_8c74, 0x835d_37e1_d55b_8c74]),
        ("full", |rng| Graph::full(rng, 12), [0xabdd_511e_357a_f049, 0x634f_5c2e_6874_d579]),
        ("random sparse", |rng| Graph::random(rng, 40, 60), [0x2364_a7fd_2b86_2eb4, 0x95cd_cdbb_9d67_af29]),
        ("random dense", |rng| Graph::random(rng, 20, 170), [0x5174_f4c6_f47a_2027, 0xe822_4c3e_a9a5_a237]),
        ("path", |rng| Graph::random_path(rng, 30), [0x95ff_e7cf_e9fe_a57e, 0xd121_7b8b_900a_82aa]),
        ("tree", |rng| Graph::random_tree(rng, 30), [0x9512_c244_fdf3_5421, 0x729f_8087_a426_e8c7]),
        ("deep tree", |rng| Graph::random_deep_tree(rng, 30), [0x8c32_48d3_ef0a_6321, 0xa641_cb00_0e36_ff57]),
        ("connected", |rng| Graph::random_connected(rng, 25, 60), [0xf04d_8801_a948_b09e, 0x04af_ffd7_f996_cb1a]),
        ("connected dense", |rng| Graph::random_connected(rng, 12, 60), [0x25db_9dc8_c120_040a, 0x7209_316b_cc14_f53a]),
        ("bipartite sparse", |rng| Graph::random_bipartite(rng, 30, 40), [0xe9ca_0643_5b1f_449d, 0x4b4e_5b8a_d047_a51e]),
        ("bipartite dense", |rng| Graph::random_bipartite(rng, 16, 60), [0x41b8_2259_b44f_6086, 0xd9ae_9fb4_f476_67e1]),
    ];
    let got: Vec<_> = builders.iter().map(|&(name, build, _)| (name, [graph_hash(1, build), graph_hash(2, build)])).collect();
    let expected: Vec<_> = builders.iter().map(|&(name, _, expected)| (name, expected)).collect();
    assert_eq!(got, expected, "\n{got:#018x?}");
}

fn fingerprint(path: &Path) -> (usize, u64) {
    let files = test_files(path);
    let listing: Vec<&str> = files.iter().flat_map(|(name, contents)| [name.as_str(), "\n", contents.as_str(), "\u{0}"]).collect();
    (files.len(), stable_hash(&listing.concat()))
}

/// Exercises duplicates, fixed tests, generators that only hunt, and partial solutions that are broken often,
/// rarely and never.
fn scenario(path: &Path) -> Task<String> {
    Task::new("Golden", path)
        .solution(DOUBLE)
        .subtask(
            Subtask::new(20, "small")
                .test(4, |rng| format!("{}\n", rng.range(1..=6)))
                .test(3, |rng| format!("{}\n", rng.range(1..=3)))
                .test(2, |_rng| "5\n".to_owned())
                .fixed_test("6\n".to_owned())
                .fixed_test("2\n".to_owned()),
        )
        .subtask(
            Subtask::new(30, "medium")
                .test(5, |rng| format!("{}\n", rng.range(1..=1000)))
                .test(0, |rng| format!("{}\n", rng.range(900..=1000))),
        )
        .subtask(
            Subtask::new(50, "large")
                .test(6, |rng| format!("{}\n", rng.range(1..=1_000_000)))
                .test(2, |rng| format!("{}\n", rng.range(999_000..=1_000_000))),
        )
        .partial_solution(PartialSolution::new("small only", wrong_when("n > 6")).passes(&[0]).min_failures(1, 4))
        .partial_solution(PartialSolution::new("not large", wrong_when("n > 1000")).passes(&[0, 1]))
        .partial_solution(PartialSolution::new("multiples of 7", wrong_when("n % 7 == 0 && n > 6")).passes(&[0]).min_failures(1, 4))
        .partial_solution(PartialSolution::new("rarely wrong", wrong_when("n > 1000 && n % 40 == 3")).passes(&[0, 1]))
        .min_failures(3)
        .max_tries(400)
}

#[test]
fn a_seed_keeps_producing_the_same_test_set() {
    let runs = [(Mode::Files, None), (Mode::Files, Some(7)), (Mode::Seeds, None), (Mode::Seeds, Some(7))];
    let got = runs.map(|(mode, seed)| {
        let dir = TempDir::new().unwrap();
        let task = scenario(dir.path());
        seed.map_or(task, |seed| scenario(dir.path()).seed(seed)).run_report(in_mode(mode)).into_result().unwrap();
        fingerprint(dir.path())
    });
    let expected = [(54, 0x448e_81ce_9c5a_9027), (56, 0x1f1e_4aca_6ae9_712a), (54, 0x0840_7697_8efc_3414), (56, 0x94f8_75ce_39c3_ecdb)];
    assert_eq!(got, expected, "\n{got:#018x?}");
}

/// Candidates are drawn as many at a time as there are jobs, but which become tests may not depend on that.
#[test]
fn the_test_set_does_not_depend_on_the_number_of_jobs() {
    for jobs in [1, 2, 3, 7, 32] {
        let dir = TempDir::new().unwrap();
        let options = RunOptions {
            jobs: Some(jobs),
            fail_fast: jobs % 2 == 1,
            ..RunOptions::default()
        };
        scenario(dir.path()).run_report(options).into_result().unwrap();
        assert_eq!(fingerprint(dir.path()), (54, 0x448e_81ce_9c5a_9027), "with {jobs} jobs");
    }
}
