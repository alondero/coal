//! Process exit codes shared across the CLI.
//!
//! These are part of coal's contract with scripts/agents driving it
//! non-interactively, so the numeric values must stay stable once released.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitCode {
    Success = 0,
    UnexpectedError = 1,
    TargetNotFound = 2,
    SteamDirNotFound = 3,
    SteamRunning = 4,
    NetworkError = 5,
}

impl ExitCode {
    pub fn code(self) -> i32 {
        self as i32
    }
}
