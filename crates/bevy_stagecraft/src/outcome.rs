//! How a check or step ends, below both the checks and the runners that report it.

pub type CheckResult = Result<(), String>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Pass,
    Fail(String),
    /// A skipped check does not fail the scenario; a skipped step does.
    Skipped,
}

impl Outcome {
    #[must_use]
    pub const fn is_pass(&self) -> bool {
        matches!(self, Self::Pass)
    }
}
