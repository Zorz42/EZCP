use indicatif::{MultiProgress, ProgressBar};
use std::ops::Deref;
use std::sync::LazyLock;

/// One for the process, as is the log it keeps clear of the bars.
pub static TERMINAL: LazyLock<MultiProgress> = LazyLock::new(MultiProgress::new);

/// Removed when dropped, also on an early `?` return.
pub struct ScopedProgressBar(ProgressBar);

impl ScopedProgressBar {
    pub fn new(len: usize) -> Self {
        Self(TERMINAL.add(ProgressBar::new(len as u64)))
    }
}

impl Deref for ScopedProgressBar {
    type Target = ProgressBar;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Drop for ScopedProgressBar {
    fn drop(&mut self) {
        TERMINAL.remove(&self.0);
    }
}
