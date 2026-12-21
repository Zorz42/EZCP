use crate::rng::Rng;
use crate::{Error, Result};

pub const DEFAULT_REPRODUCIBILITY_CHECKS: usize = 10;
const MAX_DEFAULT_JOBS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum Mode {
    /// Write the tests and archive them.
    #[default]
    Files,
    /// As `Files`, but each file holds the one-line stub that rebuilds it.
    Seeds,
    /// Answer stubs on stdin with the test data they stand for.
    Serve,
}

/// How [`Task::run_report`](crate::Task::run_report) runs a task. [`Task::run`](crate::Task::run)
/// takes these from the command line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunOptions {
    pub mode: Mode,
    /// The master seed, in place of the task's.
    pub seed: Option<u64>,
    /// How many solutions run at once: by default one per CPU core, at most 4, as solutions competing
    /// for the machine get less reliable verdicts. The tests do not depend on it.
    pub jobs: Option<usize>,
    /// In the final run, stop a partial solution on a subtask it is meant to fail at its first failed
    /// test there; the rest are reported as skipped.
    pub fail_fast: bool,
    /// On by default: keep the outcomes of the solutions' runs in the build folder and reuse them, so
    /// that a run is not repeated while the program, the input, the official output, the checker and
    /// the limits stay the same.
    pub cache: bool,
    /// A solution that timed out or took over half the time limit on a test runs on it this many more
    /// times, and the best of the runs counts and is cached.
    pub timing_retries: usize,
    /// How many times each kept test is rebuilt from its seed and compared: by default 10 in seed mode
    /// and none otherwise.
    pub reproducibility_checks: Option<usize>,
}

impl Default for RunOptions {
    fn default() -> Self {
        Self {
            mode: Mode::default(),
            seed: None,
            jobs: None,
            fail_fast: false,
            cache: true,
            timing_retries: 0,
            reproducibility_checks: None,
        }
    }
}

impl RunOptions {
    pub(crate) fn workers(&self) -> usize {
        self.jobs
            .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get).min(MAX_DEFAULT_JOBS))
    }

    pub(crate) fn num_reproducibility_checks(&self) -> usize {
        self.reproducibility_checks.unwrap_or(if self.mode == Mode::Seeds { DEFAULT_REPRODUCIBILITY_CHECKS } else { 0 })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct CliOptions {
    pub run: RunOptions,
    pub json: bool,
    pub help: bool,
}

pub const USAGE: &str = "\
Usage: <task> [options]

Modes:
  (no mode given)   Generate the tests, write them to files and pack them into a
                    zip archive.
  --seeds           Generate and verify the tests exactly as above, but write
                    each test file as the seed that rebuilds it rather than as
                    the test data itself.
  --serve           Read those seeds on stdin, one per line, and write out the
                    test data each of them stands for.

Options:
  --seed <value>    Master seed for test generation: a decimal number, a 0x-prefixed
                    hexadecimal number, or `random` for an unpredictable one.
                    Ignored by --serve, which takes each test's seed from the stub.
  --jobs <count>    How many solutions run at once. The default is the number of
                    CPU cores, but at most 4. The tests do not depend on it.
  --fail-fast       Stop running a partial solution on a subtask it is meant to
                    fail at its first failed test there.
  --no-cache        Run every solution again rather than reuse its earlier
                    outcomes on the same tests, kept in the build folder.
  --json            Print what the run found as one JSON object on stdout.
  -h, --help        Print this text.";

const fn invalid(details: String) -> Error {
    Error::InvalidArguments { details }
}

fn parse_seed(value: &str) -> Result<u64> {
    if value == "random" {
        return Ok(Rng::from_entropy().next_u64());
    }
    let parsed = value.strip_prefix("0x").map_or_else(|| value.parse().ok(), |hex| u64::from_str_radix(hex, 16).ok());
    parsed.ok_or_else(|| invalid(format!("\"{value}\" is not a seed; give a number, a 0x-prefixed hexadecimal number, or `random`")))
}

fn parse_jobs(value: &str) -> Result<usize> {
    value
        .parse()
        .ok()
        .filter(|&jobs| jobs > 0)
        .ok_or_else(|| invalid(format!("\"{value}\" is not a number of jobs; give a positive number")))
}

impl CliOptions {
    /// Without the program name.
    pub fn parse<I: IntoIterator<Item = S>, S: AsRef<str>>(arguments: I) -> Result<Self> {
        let mut options = Self::default();
        let mut mode_argument: Option<String> = None;
        let mut arguments = arguments.into_iter();

        while let Some(argument) = arguments.next() {
            let argument = argument.as_ref();
            match argument {
                "--seeds" | "--serve" | "--files" => {
                    if let Some(first) = mode_argument.replace(argument.to_owned())
                        && first != argument
                    {
                        return Err(invalid(format!("{first} and {argument} cannot both be given")));
                    }
                    options.run.mode = match argument {
                        "--seeds" => Mode::Seeds,
                        "--serve" => Mode::Serve,
                        _ => Mode::Files,
                    };
                }
                "--seed" => options.run.seed = Some(parse_seed(arguments.next().ok_or_else(|| invalid("--seed needs a value".to_owned()))?.as_ref())?),
                "--jobs" => options.run.jobs = Some(parse_jobs(arguments.next().ok_or_else(|| invalid("--jobs needs a value".to_owned()))?.as_ref())?),
                "--fail-fast" => options.run.fail_fast = true,
                "--no-cache" => options.run.cache = false,
                "--json" => options.json = true,
                "-h" | "--help" => options.help = true,
                _ => {
                    if let Some(value) = argument.strip_prefix("--seed=") {
                        options.run.seed = Some(parse_seed(value)?);
                    } else if let Some(value) = argument.strip_prefix("--jobs=") {
                        options.run.jobs = Some(parse_jobs(value)?);
                    } else {
                        return Err(invalid(format!("unknown argument \"{argument}\"")));
                    }
                }
            }
        }

        Ok(options)
    }

    pub fn from_env() -> Result<Self> {
        // Lossy: a non-UTF-8 argument is never valid, and gets the "unknown argument" error.
        let arguments = std::env::args_os().skip(1).map(|argument| argument.to_string_lossy().into_owned()).collect::<Vec<_>>();
        Self::parse(arguments)
    }
}
