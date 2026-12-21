use crate::logger_format::logger_format;
use crate::options::{CliOptions, Mode, RunOptions, USAGE};
use crate::partial_solution::PartialSolution;
use crate::report::Report;
use crate::subtask::Subtask;
use crate::to_output::ToOutput;
use crate::{Error, Result};
use cpprunner::{Check, Limits, Runner};
use indicatif::MultiProgress;
use indicatif_log_bridge::LogWrapper;
use log::info;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Once;

pub const DEFAULT_SEED: u64 = 0x455A_4350_5345_4544;

static LOGGER_INIT: Once = Once::new();

/// The names of a test's input and output file.
type FileNamer = Box<dyn Fn(TestId) -> (String, String)>;

/// Where a test stands, for naming its files. Everything counts from zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TestId {
    /// Over all subtasks.
    pub index: usize,
    pub subtask: usize,
    pub index_in_subtask: usize,
}

pub struct Task<T: ToOutput> {
    pub(crate) name: String,
    pub(crate) path: PathBuf,
    pub(crate) solution_source: String,
    pub(crate) partial_solutions: Vec<PartialSolution>,
    pub(crate) checker: Check,
    pub(crate) subtasks: Vec<Subtask<T>>,
    pub(crate) limits: Limits,
    pub(crate) seed: u64,
    pub(crate) min_failures: usize,
    pub(crate) max_tries: usize,
    pub(crate) trim_whitespace: bool,
    pub(crate) file_names: FileNamer,
    /// Set when a run starts.
    pub(crate) options: RunOptions,
    pub(crate) logger: MultiProgress,
}

impl<T: ToOutput> Task<T> {
    /// The tests, the archive, the results and the build folder go under `path`.
    #[must_use]
    pub fn new<P: Into<PathBuf>>(name: &str, path: P) -> Self {
        Self {
            name: name.to_owned(),
            path: path.into(),
            solution_source: String::new(),
            partial_solutions: Vec::new(),
            checker: Check::Tokens,
            subtasks: Vec::new(),
            limits: Limits::new().with_time_ms(5000),
            seed: DEFAULT_SEED,
            min_failures: 5,
            max_tries: 100,
            trim_whitespace: true,
            file_names: Box::new(|id| {
                let name = format!("test.{:02}.{:03}", id.subtask + 1, id.index + 1);
                (format!("{name}.in"), format!("{name}.out"))
            }),
            options: RunOptions::default(),
            logger: MultiProgress::new(),
        }
    }

    /// The source of the official C++ solution.
    #[must_use]
    pub fn solution<S: Into<String>>(mut self, source: S) -> Self {
        assert_eq!(self.solution_source, "", "the official solution was set twice");
        self.solution_source = source.into();
        self
    }

    /// The source of a C++ checker, run as `checker input output official_output` on three files. It
    /// accepts by exiting with 0 and rejects with 1 or 2, as testlib checkers do; any other ending is
    /// an error. Without one, whitespace-separated tokens are compared.
    #[must_use]
    pub fn checker<S: Into<String>>(mut self, source: S) -> Self {
        self.checker = Check::Program(source.into());
        self
    }

    #[must_use]
    pub fn subtask(mut self, subtask: Subtask<T>) -> Self {
        self.subtasks.push(subtask);
        self
    }

    /// On by default: each run of whitespace in inputs and official outputs becomes one newline if it
    /// holds one and one space otherwise, and the text ends in a newline. Stubs are served with the
    /// setting they were written with.
    #[must_use]
    pub const fn normalised_whitespace(mut self, normalise: bool) -> Self {
        self.trim_whitespace = normalise;
        self
    }

    /// A solution that has to pass exactly the subtasks it declares and fail the others.
    #[must_use]
    pub fn partial_solution(mut self, solution: PartialSolution) -> Self {
        self.partial_solutions.push(solution);
        self
    }

    /// How many tests of a subtask each partial solution meant to fail it has to fail (5). Zero turns
    /// the hunt off.
    #[must_use]
    pub const fn min_failures(mut self, n: usize) -> Self {
        self.min_failures = n;
        self
    }

    /// How many candidates in a row may break nothing before the hunt gives up (100).
    #[must_use]
    pub const fn max_tries(mut self, n: usize) -> Self {
        self.max_tries = n;
        self
    }

    /// Milliseconds of CPU time (5000).
    #[must_use]
    pub const fn time_limit(mut self, ms: u64) -> Self {
        self.limits.time_ms = ms;
        self
    }

    /// Megabytes of peak memory: resident on Linux and macOS, committed on Windows. None by default.
    #[must_use]
    pub const fn memory_limit(mut self, mb: u64) -> Self {
        self.limits = self.limits.with_memory_mb(mb);
        self
    }

    /// Names each test's input and output file. The names have to be distinct.
    #[must_use]
    pub fn file_names<F: Fn(TestId) -> (String, String) + 'static>(mut self, names: F) -> Self {
        self.file_names = Box::new(names);
        self
    }

    /// The master seed, which [`RunOptions::seed`] and `--seed` override.
    #[must_use]
    pub const fn seed(mut self, seed: u64) -> Self {
        self.seed = seed;
        self
    }

    pub(crate) fn tests_dir(&self) -> PathBuf {
        self.path.join("tests")
    }

    pub(crate) fn archive_file(&self) -> PathBuf {
        self.path.join("tests.zip")
    }

    pub(crate) fn results_file(&self) -> PathBuf {
        self.path.join("results.txt")
    }

    pub(crate) fn runner(&self) -> Result<Runner> {
        let runner = Runner::new(&self.path.join("build")).map_err(Error::from_runner)?;
        runner.set_workers(self.options.workers());
        runner.set_result_cache(self.options.cache);
        runner.set_timing_retries(self.options.timing_retries);
        Ok(runner)
    }

    /// Runs with the options the command line gives (`--help` lists them).
    pub fn run(self) -> Result<()> {
        // The error itself is the caller's to print, as `main` does with the one it returns.
        let options = CliOptions::from_env().inspect_err(|_| eprintln!("{USAGE}\n"))?;
        if options.help {
            println!("{USAGE}");
            return Ok(());
        }
        let report = self.run_report(options.run);
        if options.json {
            println!("{}", report.to_json());
        }
        report.into_result()
    }

    /// Ignores the command line and returns what the run found, its error included;
    /// [`Report::into_result`] gives the error alone.
    #[must_use]
    pub fn run_report(mut self, options: RunOptions) -> Report {
        assert_ne!(options.jobs, Some(0), "at least one solution has to run at a time");
        self.options = options;
        self.init_logger();

        let mut report = Report::default();
        let result = if self.options.mode == Mode::Serve {
            self.serve()
        } else {
            self.create_tests(self.options.seed.unwrap_or(self.seed), &mut report)
        };
        report.error = result.err();
        report
    }

    fn init_logger(&self) {
        LOGGER_INIT.call_once(|| {
            let logger = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).format(logger_format).build();
            let level = logger.filter();
            LogWrapper::new(self.logger.clone(), logger).try_init().ok();
            log::set_max_level(level);
        });
    }

    /// Logs `text` and appends it to the results file.
    pub(crate) fn log_result(&self, text: &str) -> Result<()> {
        let path = self.results_file();
        let mut file = OpenOptions::new().append(true).create(true).open(&path).map_err(Error::io(&path))?;
        writeln!(file, "{}", console::strip_ansi_codes(text)).map_err(Error::io(&path))?;
        info!("{text}");
        Ok(())
    }
}
