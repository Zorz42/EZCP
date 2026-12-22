use crate::report::Verdict;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use thiserror::Error;

/// Subtasks, generators and partial solutions are indices from zero, as everywhere in the API; the
/// messages count them from one, as the logs do.
#[derive(Error)]
#[non_exhaustive]
pub enum Error {
    #[error("I/O error with {}: {source}", path.display())]
    Io { source: std::io::Error, path: PathBuf },

    #[error("Could not write the archive: {details}")]
    Archive { details: String },

    /// The path has tests or an archive, but no `results.txt` from the run that would have made them.
    #[error("{} is not from an earlier run of EZCP, so it is not overwritten. Move or delete it, or give the task another path", path.display())]
    NotFromEarlierRun { path: PathBuf },

    #[error("Two test files are named {name}")]
    DuplicateFileName { name: String },

    #[error(
        "C++ compiler is not found. Make sure to install it first. If it is already installed, \
         specify the path to the compiler with the {} environment variable.",
        cpprunner::COMPILER_ENV_VAR
    )]
    CompilerNotFound,

    #[error("Compiling failed: {stderr}\n{stdout}")]
    CompileFailed { stderr: String, stdout: String },

    /// A fault of the harness, not of the program.
    #[error("Could not run a program: {details}")]
    RunFailed { details: String },

    /// The checker crashed, timed out or exited with a code other than 0, 1 or 2.
    #[error("The checker failed: {details}")]
    CheckerFailed { details: String },

    /// `WrongAnswer` means the checker rejected the official solution's own output.
    #[error("The official solution got {} on the test of generator {} of subtask {} with seed {seed:#018x}", verdict.code(), generator + 1, subtask + 1)]
    OfficialSolutionFailed { subtask: usize, generator: usize, seed: u64, verdict: Verdict },

    #[error("The task has no official solution")]
    MissingSolution,

    #[error("Invalid arguments: {details}")]
    InvalidArguments { details: String },

    #[error("Invalid test stub: {details}")]
    InvalidStub { details: String },

    #[error("This test is not the one the stub was written for: {details}")]
    StubMismatch { details: String },

    #[error(
        "Generator {} of subtask {} is not reproducible: running it again with seed {seed:#018x} produced a different test on attempt \
         {attempt} of {attempts} ({details}). A generator has to take all of its randomness from the Rng it is given - anything else (rand::rng(), \
         the clock, a value captured while the task was being described, iterating a HashMap) makes a test that cannot be rebuilt from its seed.",
        generator + 1,
        subtask + 1
    )]
    GeneratorNotReproducible {
        subtask: usize,
        generator: usize,
        seed: u64,
        attempt: usize,
        attempts: usize,
        details: String,
    },

    #[error("Generator {} of subtask {} panicked on seed {seed:#018x}: {message}", generator + 1, subtask + 1)]
    GeneratorPanicked { subtask: usize, generator: usize, seed: u64, message: String },

    #[error("The validator of subtask {} rejected the test of generator {} on seed {seed:#018x}: {message}", subtask + 1, generator + 1)]
    ValidatorRejected { subtask: usize, generator: usize, seed: u64, message: String },

    /// Partial solutions did other than declared; [`Report::mismatches`](crate::Report::mismatches)
    /// lists each, and no tests were written.
    #[error("{count} declarations of partial solutions do not match what they do; the log and the report list them")]
    DeclarationsMismatch { count: usize },

    #[error(
        "Partial solution {} ({solution_name}) is declared to pass subtask index {subtask}, but the task only has {num_subtasks} subtasks (subtask indices are 0-based).",
        solution + 1
    )]
    InvalidSubtaskIndex {
        solution: usize,
        solution_name: String,
        subtask: usize,
        num_subtasks: usize,
    },
}

/// The message, since that is what `main` prints of an error it returns.
impl std::fmt::Debug for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, f)
    }
}

impl Error {
    /// The variant's name, for machine-readable reports.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Io { .. } => "Io",
            Self::Archive { .. } => "Archive",
            Self::NotFromEarlierRun { .. } => "NotFromEarlierRun",
            Self::DuplicateFileName { .. } => "DuplicateFileName",
            Self::CompilerNotFound => "CompilerNotFound",
            Self::CompileFailed { .. } => "CompileFailed",
            Self::RunFailed { .. } => "RunFailed",
            Self::CheckerFailed { .. } => "CheckerFailed",
            Self::OfficialSolutionFailed { .. } => "OfficialSolutionFailed",
            Self::MissingSolution => "MissingSolution",
            Self::InvalidArguments { .. } => "InvalidArguments",
            Self::InvalidStub { .. } => "InvalidStub",
            Self::StubMismatch { .. } => "StubMismatch",
            Self::GeneratorNotReproducible { .. } => "GeneratorNotReproducible",
            Self::GeneratorPanicked { .. } => "GeneratorPanicked",
            Self::ValidatorRejected { .. } => "ValidatorRejected",
            Self::DeclarationsMismatch { .. } => "DeclarationsMismatch",
            Self::InvalidSubtaskIndex { .. } => "InvalidSubtaskIndex",
        }
    }

    pub(crate) fn io(path: &std::path::Path) -> impl FnOnce(std::io::Error) -> Self + '_ {
        |source| Self::Io { source, path: path.to_owned() }
    }

    /// Not a `From` impl, which would make cpprunner part of the public API.
    pub(crate) fn from_runner(err: cpprunner::Error) -> Self {
        match err {
            cpprunner::Error::Io { source, path } => Self::Io { source, path },
            cpprunner::Error::CompilerNotFound => Self::CompilerNotFound,
            cpprunner::Error::CompilerError { stderr, stdout } => Self::CompileFailed { stderr, stdout },
            cpprunner::Error::RunFailed { details } => Self::RunFailed { details },
            cpprunner::Error::CheckerFailed { details } => Self::CheckerFailed { details },
            other => Self::RunFailed { details: other.to_string() },
        }
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// What `f` returns, or the message it panicked with.
pub fn catch_panic<T, F: FnOnce() -> T>(f: F) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(f)).map_err(|payload| match payload.downcast::<String>() {
        Ok(message) => *message,
        Err(payload) => payload.downcast_ref().map_or("a panic without a message", |message: &&str| *message).to_owned(),
    })
}
