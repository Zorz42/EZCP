# Writing tasks with EZCP

A manual for agents that build test data with EZCP. It assumes Rust and competitive programming;
`README.md` has the overview.

## What you write, what you get

A task is one Rust binary. You give it the official solution's C++ source, subtasks with points and
generators, and usually partial solutions: wrong or slow C++ solutions, each declared to pass some
subtasks and fail the rest. Running the binary writes, under the task's path:

| Path | Contents |
| --- | --- |
| `tests/test.SS.TTT.in`, `.out` | the tests: subtask `SS`, overall test `TTT`, both from 1 |
| `tests.zip` | the same files |
| `results.txt` | each solution's points and verdicts per subtask, the size of the tests and the master seed |
| `build/` | compiled solutions, cached by source |
| `failing_test.in`, `failing_test_correct_output.out`, `failing_test_wrong_output.out` | if the official solution failed, or a partial solution meant to pass, the test it failed (the first such partial solution's) |

The partial solutions are how a test set is proven strong. EZCP keeps hunting for tests until each
partial solution has failed at least 5 tests of every subtask it is declared to fail, and fails the
run if one cannot be made to fail there at all. A partial solution that does other than declared is
logged as soon as it is found and left out of the rest of the run, which carries on so that one run
finds every such solution, and then ends with `DeclarationsMismatch` without writing tests. Write one for every way a contestant can go wrong
that a subtask is meant to catch: too slow, overflow, a wrong greedy, a missed edge case.

## A complete task

```rust,no_run
use ezcp::{Lines, PartialSolution, Result, Rng, Subtask, Task, ToOutput};
use std::ops::RangeInclusive;

// Usually `include_str!("solutions/official.cpp")`. Never read sources at run time.
const OFFICIAL: &str = r"
#include <iostream>
#include <vector>
int main() {
    int n, q; std::cin >> n >> q;
    std::vector<long long> prefix(n + 1);
    for (int i = 1; i <= n; i++) { long long a; std::cin >> a; prefix[i] = prefix[i - 1] + a; }
    while (q--) { int l, r; std::cin >> l >> r; std::cout << prefix[r] - prefix[l - 1] << '\n'; }
}
";

/// O(nq): passes the small subtasks only.
const BRUTE_FORCE: &str = r"
#include <iostream>
#include <vector>
int main() {
    int n, q; std::cin >> n >> q;
    std::vector<long long> a(n + 1);
    for (int i = 1; i <= n; i++) std::cin >> a[i];
    while (q--) { int l, r; std::cin >> l >> r; long long s = 0; for (int i = l; i <= r; i++) s += a[i]; std::cout << s << '\n'; }
}
";

/// Overflows once sums pass 2^31.
const INT_SUMS: &str = r"
#include <iostream>
#include <vector>
int main() {
    int n, q; std::cin >> n >> q;
    std::vector<int> prefix(n + 1);
    for (int i = 1; i <= n; i++) { int a; std::cin >> a; prefix[i] = prefix[i - 1] + a; }
    while (q--) { int l, r; std::cin >> l >> r; std::cout << prefix[r] - prefix[l - 1] << '\n'; }
}
";

/// `n q`, the values, then one query per line.
#[derive(Clone, ToOutput)]
struct Input {
    header: (usize, usize),
    values: Vec<i64>,
    queries: Lines<(usize, usize)>,
}

fn input(rng: &mut Rng, size: RangeInclusive<usize>, values: RangeInclusive<i64>) -> Input {
    // Skewed towards the upper end: large tests break more solutions.
    let (n, q) = (rng.skewed(size.clone(), 2), rng.skewed(size, 2));
    Input {
        header: (n, q),
        values: rng.vec(n, values),
        queries: Lines((0..q).map(|_| rng.interval(1..=n)).collect()),
    }
}

fn check(input: &Input, max_n: usize, max_value: i64) {
    let (n, q) = input.header;
    assert!((1..=max_n).contains(&n) && (1..=max_n).contains(&q) && input.values.len() == n && input.queries.0.len() == q);
    assert!(input.values.iter().all(|value| (1..=max_value).contains(value)));
    assert!(input.queries.0.iter().all(|&(l, r)| 1 <= l && l <= r && r <= n));
}

fn main() -> Result<()> {
    let sample = Input { header: (3, 2), values: vec![1, 2, 3], queries: Lines(vec![(1, 2), (2, 3)]) };

    Task::new("Range sums", "range_sums")
        .solution(OFFICIAL)
        .time_limit(1000)
        .memory_limit(256)
        .subtask(
            Subtask::new(20, "n, q <= 1000, a_i <= 1000")
                .fixed_test(sample)
                .test(4, |rng| input(rng, 1..=1000, 1..=1000))
                .test(2, |rng| input(rng, 1000..=1000, 1000..=1000))
                .validator(|input: &Input| check(input, 1000, 1000)),
        )
        .subtask(
            Subtask::new(30, "n, q <= 1000")
                .test(4, |rng| input(rng, 1..=1000, 1..=1_000_000_000))
                .test(2, |rng| input(rng, 1000..=1000, 1_000_000_000..=1_000_000_000))
                // Only for the hunt: tests that overflow for sure.
                .test(0, |rng| input(rng, 900..=1000, 900_000_000..=1_000_000_000))
                .validator(|input: &Input| check(input, 1000, 1_000_000_000)),
        )
        .subtask(
            Subtask::new(50, "n, q <= 200000")
                .test(6, |rng| input(rng, 1..=200_000, 1..=1_000_000_000))
                .test(2, |rng| input(rng, 200_000..=200_000, 1..=1_000_000_000))
                .validator(|input: &Input| check(input, 200_000, 1_000_000_000)),
        )
        .partial_solution(PartialSolution::new("brute force", BRUTE_FORCE).passes(&[0, 1]))
        .partial_solution(PartialSolution::new("int sums", INT_SUMS).passes(&[0]))
        .run()
}
```

Run it with `cargo run --release` (generators of large tests are slow in debug builds), optionally
followed by `-- --fail-fast`, `--seed <n>` or `--seeds`. The binary returns an error, and so a
non-zero exit code, on any failure.

## Rules

- **All randomness comes from the generator's `rng`.** A test is stored and rebuilt as its generator
  plus a seed. Never use `rand`, the clock, `HashMap`/`HashSet` iteration order, or a random value
  drawn outside the generator and captured. Captured constants are fine. `--seeds`
  catches violations (`GeneratorNotReproducible`).
- Generators and validators are `Fn + Send + Sync + 'static`: `move` constants in, keep no mutable
  state.
- Every subtask of a task has the same input type `T`: a derived struct, a `Graph`, a `String`, etc.
- `PartialSolution::passes` and `min_failures` count subtasks from **zero**; numbers in messages and file names
  count from one.
- `fixed_test` needs `T: Clone`.
- Validators assert the subtask's constraints. A panic in a generator or validator ends the run with
  its message, so validate every subtask.
- Inputs and official outputs have their whitespace normalised (runs collapse, one trailing newline)
  unless `normalised_whitespace(false)`, which writes both exactly as they are.
- Time limits are CPU milliseconds, memory limits megabytes of peak memory.

## Writing inputs

| Value | Written as |
| --- | --- |
| number, `char`, `bool`, `&str`, `String` | itself (`bool` as `1`/`0`) |
| `Vec`, slice, array, tuple | one line, space-separated |
| `#[derive(ToOutput)]` struct | each field on its own line, in order; empty fields skipped |
| `Counted(vec)` | length line, then the `Vec` |
| `Lines(vec)` | one value per line |
| `CountedLines(vec)` | length line, then one value per line |
| `Graph` | per its `GraphFormat` |

A value that already ends a line (tuple, struct, `Lines`, `Graph`) is not followed by a space, so a
`Vec` of them is one per line. Several test cases in one input:

```rust,ignore
#[derive(ToOutput)]
struct Case { n: usize, values: Vec<i64> }

// t cases whose n add up to 200000.
let sizes = rng.partition(200_000_usize, t, 1);
Counted(sizes.into_iter().map(|n| Case { n, values: rng.vec(n, 1..=1_000_000_000) }).collect())
```

A hand-written impl writes into the buffer: `impl ToOutput for X { fn write_output(&self, out: &mut String) { ... } }`.

## Rng

`range(a..=b)` (integers, floats, `char`), `skewed(range, k)` (max of `k + 1`
draws; negative `k`: min of `1 - k`), `vec(n, range)`, `interval(range)` (`l <= r`),
`distinct(k, range)`, `shuffled(iter)` (`shuffled(1..=n)` for a permutation), `shuffle(&mut slice)`,
`partition(total, parts, min_part)`, `string(n, alphabet)`, `choose(&slice)`,
`weighted_index(&[w0, w1, ...])`, `bool(p)`, `next_u64()`.

## Graph

Nodes are `0..n` in code and written from 1 (`zero_based()` to change that). Edges are written in
random order with random end order (directed edges keep their direction).

- Trees (format `Tree`: `n`, then `n - 1` edges): `random_tree` (about `ln n` deep),
  `random_uniform_tree` (`sqrt n`), `random_deep_tree` (`n / 2`), `random_path`,
  `star`, `caterpillar(rng, n, spine)`, `binary_tree`.
- Graphs (format `EdgeList`: `n m`, then the edges): `empty`, `full`, `random(rng, n, m)`,
  `random_connected(rng, n, m)`, `random_bipartite(rng, n, m)`, `random_forest(rng, n,
  trees)`, `cycle`, `grid(rng, rows, columns)`, and directed `empty_directed`,
  `random_directed`, `random_dag`.
- `with_format(GraphFormat::ParentList)`: `n`, then the parents of nodes 2..n rooted at 1, and the
  weights on a third line if any. `GraphFormat::EdgesOnly`: the edges alone, for a custom header.
- `with_random_weights(rng, 1..=x)` / `with_weights(vec)` add a weight after each edge; add every
  edge first. `with_shuffled_labels(rng)` hides structure left in the numbering (grids, paths).
- `add_edge(u, v)` (ignores loops and duplicates), `has_edge`, `edges()`, `neighbours`, `degree`,
  `num_nodes`, `num_edges`, `is_tree`, `is_connected`, `is_bipartite`, `connected_components`.

Mix tree shapes in one generator: a solution is often slow or wrong on only one of them.

```rust,ignore
match rng.weighted_index(&[3, 2, 2, 1, 1]) {
    0 => Graph::random_uniform_tree(rng, n),
    1 => Graph::random_deep_tree(rng, n),
    2 => Graph::random_path(rng, n),
    3 => Graph::star(rng, n),
    _ => Graph::caterpillar(rng, n, n.div_ceil(2)),
}
```

## Designing a test set

- Per subtask, cover: random sizes skewed large; the maximum size exactly; the minimum (`n = 1`);
  extreme values (all maximal, all equal, sorted, alternating); structures that break naive or
  recursive solutions (paths, stars, deep trees). Validators keep each within the subtask.
- A few initial tests per generator (2–6) is enough; the hunt adds what the partial solutions need.
- Targeted generators that are only for the hunt get count 0, so they add tests only when those tests
  break something.
- Add the statement's samples with `fixed_test`, in the first subtask they satisfy. A subtask's fixed
  tests come before its others, in the order given.
- `Task::min_failures(n)` and `Task::max_tries(n)` tune how hard the hunt tries (5 and 100).
- `PartialSolution::min_failures(subtask, n)` sets a partial solution's own target there; 1 suits
  a subtask it is far too slow for.
- Slow partial solutions spend the whole time limit on each test they are meant to fail; `--fail-fast`
  stops them at the first failure of such a subtask in the final run.
- Several correct answers: `checker(source)`, a C++ checker run as `checker input output
  official_output` that exits with 0 to accept and 1 or 2 to reject. It must accept the official
  output itself.

## When a run fails

| Error | Meaning and fix |
| --- | --- |
| `CompileFailed` | A C++ source did not compile; the message has the compiler's output. The last run's tests are still there. |
| `NotFromEarlierRun` | `tests/` or `tests.zip` is there without a `results.txt`, so EZCP did not write it (or the results were deleted). Delete it, or give the task another path. |
| `OfficialSolutionFailed` | The official solution failed on a test (`failing_test.in`); `verdict` says how. Either it is wrong or slow, or the generator breaks the constraints: add or tighten the validator. `WrongAnswer` means the checker rejected its own output. |
| `CheckerFailed` | The checker crashed, ran out of time or exited with a code other than 0, 1 or 2. |
| `InvalidSubtaskIndex` | A subtask index counted from one. |
| `GeneratorNotReproducible` | A generator uses randomness other than its `rng`. |
| `GeneratorPanicked`, `ValidatorRejected` | A generator panicked, or a validator rejected its test: the subtask, generator, seed and message say which. |
| `DeclarationsMismatch` | Partial solutions do other than declared; the log and the report (`--json`) list each. One that failed a subtask it is declared to pass names the verdict, generator and seed, and the first such test is in the `failing_test*` files: fix the solution, its subtask list, or the generator. One that passes a subtask it is declared to fail has no test there that breaks it: add a generator aimed at its weakness (count 0 if it should only hunt), raise `max_tries`, or fix the subtask list. |
| `DuplicateFileName` | Custom file names collide. |

Warnings that do not fail the run but weaken the tests: "only has X of the Y tests that partial
solution ... is supposed to fail" (the hunt ran out of tries) and "produced only k of n tests" (a
generator with too small a range keeps repeating itself).

## Reading `results.txt`

```text
                 1             2
official   100   5 OK 0ms      10 OK 114ms
x/2         10   5 OK 0ms      10 WA
15 tests, 23.74MB, seed 0x455a435053454544, 4.92s
```

A row per solution: its points, then its verdicts on each subtask (`OK`, `WA`, `TLE`, `MLE`, `RTE`,
`skipped` with `--fail-fast`) and the slowest time if all passed. Peak memory is in the `--json`
report. Check that the official solution's slowest time is well below the limit, and that every
partial solution scores what it should. One that is `not as declared` was left out; the log says why.

## Checklist

1. The official solution is correct and fast.
2. Every subtask has a validator and tests at its maximum size.
3. Every intended mistake has a partial solution with the right 0-based subtask list.
4. The run succeeds without "only has X of the Y tests" warnings.
5. `results.txt` shows the official solution comfortably within the limits.
6. `--seeds` succeeds too, if the tests will be stored as seeds.
