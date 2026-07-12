//! Detecting a running Steam process and driving a graceful
//! shutdown/restart around it, so we never write `shortcuts.vdf` while
//! Steam might overwrite it. See Ticket 6 on the map.
//!
//! Deliberately **not** unit-tested against the real OS: this module
//! can shut down and relaunch an actual Steam client, so exercising it
//! automatically would risk killing a developer's or CI runner's real
//! Steam session if one happened to be running. The pure decision logic
//! (process-name matching, wait-with-timeout) is unit-tested in
//! isolation with injected fakes; end-to-end behavior is Ticket 7's
//! manual/integration verification, run deliberately, not on every
//! `cargo test`.

use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use sysinfo::{ProcessesToUpdate, System};

use crate::error::AppError;

const DEFAULT_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(30);
const POLL_INTERVAL: Duration = Duration::from_millis(250);

#[cfg(target_os = "windows")]
const PROCESS_NAME: &str = "steam.exe";
#[cfg(not(target_os = "windows"))]
const PROCESS_NAME: &str = "steam";

/// Seam for [`crate::commands`] to depend on process control through,
/// so integration tests can substitute a fake that never touches a real
/// OS process (see the module-level doc comment for why that matters).
pub trait SteamProcessControl {
    fn is_running(&self) -> bool;
    fn shutdown(&self, steam_path: &Path) -> Result<(), AppError>;
    fn restart(&self, steam_path: &Path) -> Result<(), AppError>;
}

pub struct RealProcessControl;

/// Always reports Steam as not running, and never actually spawns
/// anything. Exists solely so black-box binary tests (`tests/cli.rs`)
/// can't ever trip real shutdown/restart logic — this was **not**
/// theoretical: development on this map was done on a machine with a
/// real Steam client actually running (confirmed via `tasklist`), so
/// `RealProcessControl` in an automated test would have hit the "Steam
/// is running" gate, and a test that added `--restart` to get past it
/// would have genuinely shut down and relaunched the developer's Steam
/// session. `main.rs` swaps this in only when the test-only
/// `COAL_TEST_FAKE_STEAM_NOT_RUNNING` env var is set.
pub struct FakeSteamNotRunning;

impl SteamProcessControl for FakeSteamNotRunning {
    fn is_running(&self) -> bool {
        false
    }

    fn shutdown(&self, _steam_path: &Path) -> Result<(), AppError> {
        Ok(())
    }

    fn restart(&self, _steam_path: &Path) -> Result<(), AppError> {
        Ok(())
    }
}

impl SteamProcessControl for RealProcessControl {
    fn is_running(&self) -> bool {
        is_steam_running()
    }

    fn shutdown(&self, steam_path: &Path) -> Result<(), AppError> {
        shutdown(steam_path)
    }

    fn restart(&self, steam_path: &Path) -> Result<(), AppError> {
        restart(steam_path)
    }
}

pub fn is_steam_running() -> bool {
    let mut sys = System::new();
    sys.refresh_processes(ProcessesToUpdate::All, true);
    sys.processes()
        .values()
        .any(|p| process_name_matches(&p.name().to_string_lossy()))
}

fn process_name_matches(name: &str) -> bool {
    name.eq_ignore_ascii_case(PROCESS_NAME)
}

/// Gracefully shut Steam down (`steam -shutdown`) and wait for the
/// process to exit, up to [`DEFAULT_SHUTDOWN_TIMEOUT`]. A no-op if
/// Steam isn't running. Does **not** force-kill on timeout — that's an
/// explicit non-goal from the ticket ("keep it strict for safe
/// execution"); a stuck Steam process fails the operation instead.
pub fn shutdown(steam_path: &Path) -> Result<(), AppError> {
    if !is_steam_running() {
        return Ok(());
    }

    spawn_steam(steam_path, &["-shutdown"])?;

    let exited = wait_until(
        is_steam_running_negated,
        DEFAULT_SHUTDOWN_TIMEOUT,
        POLL_INTERVAL,
    );
    if exited {
        Ok(())
    } else {
        Err(AppError::SteamRunning)
    }
}

fn is_steam_running_negated() -> bool {
    !is_steam_running()
}

/// Relaunch Steam.
pub fn restart(steam_path: &Path) -> Result<(), AppError> {
    spawn_steam(steam_path, &[])
}

/// Poll `condition` until it returns `true` or `timeout` elapses.
/// Returns whether `condition` became true in time. Pulled out as its
/// own function so the wait/timeout logic is testable without touching
/// real processes.
fn wait_until(
    mut condition: impl FnMut() -> bool,
    timeout: Duration,
    poll_interval: Duration,
) -> bool {
    let start = Instant::now();
    loop {
        if condition() {
            return true;
        }
        if start.elapsed() >= timeout {
            return false;
        }
        std::thread::sleep(poll_interval);
    }
}

#[cfg(target_os = "windows")]
fn spawn_steam(steam_path: &Path, args: &[&str]) -> Result<(), AppError> {
    Command::new(steam_path.join("steam.exe"))
        .args(args)
        .spawn()
        .map(|_| ())
        .map_err(|e| AppError::Unexpected(format!("failed to launch steam: {e}")))
}

#[cfg(not(target_os = "windows"))]
fn spawn_steam(_steam_path: &Path, args: &[&str]) -> Result<(), AppError> {
    Command::new("steam")
        .args(args)
        .spawn()
        .map(|_| ())
        .map_err(|e| AppError::Unexpected(format!("failed to launch steam: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_name_match_is_case_insensitive() {
        assert!(process_name_matches(PROCESS_NAME));
        assert!(process_name_matches(&PROCESS_NAME.to_uppercase()));
        assert!(!process_name_matches("notsteam"));
    }

    #[test]
    fn wait_until_returns_true_as_soon_as_condition_is_met() {
        let mut calls = 0;
        let met = wait_until(
            || {
                calls += 1;
                calls >= 3
            },
            Duration::from_secs(5),
            Duration::from_millis(1),
        );

        assert!(met);
        assert_eq!(calls, 3);
    }

    #[test]
    fn wait_until_gives_up_after_timeout() {
        let met = wait_until(
            || false,
            Duration::from_millis(20),
            Duration::from_millis(5),
        );
        assert!(!met);
    }
}
