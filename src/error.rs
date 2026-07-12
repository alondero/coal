use std::fmt;

use crate::exit_code::ExitCode;
use crate::sgdb::SearchResult;

#[derive(Debug)]
pub enum AppError {
    TargetNotFound(String),
    /// Name search returned more than one SteamGridDB candidate. Carries
    /// the candidates so the caller can print them as JSON — the
    /// fail-safe non-interactive default from the map's Notes ("return
    /// JSON candidates on name ambiguity"). Same exit code as
    /// `TargetNotFound` (2): both mean "couldn't pin down a single target".
    AmbiguousTarget(Vec<SearchResult>),
    SteamDirNotFound,
    SteamRunning,
    Network(String),
    Unexpected(String),
}

impl AppError {
    pub fn exit_code(&self) -> ExitCode {
        match self {
            AppError::TargetNotFound(_) => ExitCode::TargetNotFound,
            AppError::AmbiguousTarget(_) => ExitCode::TargetNotFound,
            AppError::SteamDirNotFound => ExitCode::SteamDirNotFound,
            AppError::SteamRunning => ExitCode::SteamRunning,
            AppError::Network(_) => ExitCode::NetworkError,
            AppError::Unexpected(_) => ExitCode::UnexpectedError,
        }
    }
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AppError::TargetNotFound(msg) => write!(f, "target not found: {msg}"),
            AppError::AmbiguousTarget(candidates) => {
                write!(f, "ambiguous target, {} candidates found", candidates.len())
            }
            AppError::SteamDirNotFound => write!(f, "steam directory not found"),
            AppError::SteamRunning => {
                write!(f, "steam is running; pass --restart to proceed")
            }
            AppError::Network(msg) => write!(f, "network/API error: {msg}"),
            AppError::Unexpected(msg) => write!(f, "unexpected error: {msg}"),
        }
    }
}

impl std::error::Error for AppError {}
