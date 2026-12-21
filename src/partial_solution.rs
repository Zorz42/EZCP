use std::collections::{HashMap, HashSet};

/// A solution meant to pass some subtasks and fail the rest, for
/// [`Task::partial_solution`](crate::Task::partial_solution).
#[derive(Debug, Clone)]
pub struct PartialSolution {
    pub(crate) name: String,
    pub(crate) source: String,
    pub(crate) passes_subtasks: HashSet<usize>,
    pub(crate) min_failures: HashMap<usize, usize>,
}

impl PartialSolution {
    /// Until [`passes`](Self::passes) says otherwise, it has to fail every subtask.
    #[must_use]
    pub fn new<N: Into<String>, S: Into<String>>(name: N, source: S) -> Self {
        Self {
            name: name.into(),
            source: source.into(),
            passes_subtasks: HashSet::new(),
            min_failures: HashMap::new(),
        }
    }

    /// Subtasks (counted from zero) it has to pass.
    #[must_use]
    pub fn passes(mut self, subtasks: &[usize]) -> Self {
        self.passes_subtasks.extend(subtasks);
        self
    }

    /// How many tests of `subtask` (counted from zero) it has to fail, overriding
    /// [`Task::min_failures`](crate::Task::min_failures) there. One is enough where failing is certain, as for a solution
    /// too slow for the subtask, and saves the time limit on each test the hunt would run it on.
    #[must_use]
    pub fn min_failures(mut self, subtask: usize, n: usize) -> Self {
        self.min_failures.insert(subtask, n);
        self
    }

    pub(crate) fn should_fail(&self, subtask: usize) -> bool {
        !self.passes_subtasks.contains(&subtask)
    }
}
