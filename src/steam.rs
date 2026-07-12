//! Cross-platform discovery of the Steam installation and its user
//! profiles. See Ticket 2 on the map for the platform-specific paths
//! this was scoped against.

use std::path::{Path, PathBuf};

use crate::error::AppError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SteamInstall {
    pub path: PathBuf,
    /// Steam3 user ids found under `userdata/`, sorted for stable output.
    pub user_ids: Vec<String>,
}

impl SteamInstall {
    /// Path to a given user's `config` directory, where `shortcuts.vdf` lives.
    pub fn user_config_dir(&self, user_id: &str) -> PathBuf {
        self.path.join("userdata").join(user_id).join("config")
    }
}

/// Resolve the Steam install path and enumerate its user profiles.
///
/// `steam_dir_override` takes precedence over platform auto-detection
/// (the CLI's `--steam-dir` flag).
pub fn resolve(steam_dir_override: Option<&Path>) -> Result<SteamInstall, AppError> {
    let path = match steam_dir_override {
        Some(p) => p.to_path_buf(),
        None => detect_install_path().ok_or(AppError::SteamDirNotFound)?,
    };

    if !path.is_dir() {
        return Err(AppError::SteamDirNotFound);
    }

    Ok(SteamInstall {
        user_ids: find_user_ids(&path),
        path,
    })
}

/// Scan `<steam_path>/userdata` for numeric user-id directories.
///
/// Returns an empty list (not an error) when `userdata` is absent — an
/// otherwise-valid Steam install with no logged-in users is still a
/// valid install; callers decide whether zero users is fatal for them.
fn find_user_ids(steam_path: &Path) -> Vec<String> {
    let userdata = steam_path.join("userdata");
    let Ok(entries) = std::fs::read_dir(&userdata) else {
        return Vec::new();
    };

    let mut ids: Vec<String> = entries
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| !name.is_empty() && name.chars().all(|c| c.is_ascii_digit()))
        .collect();

    ids.sort();
    ids
}

#[cfg(target_os = "windows")]
fn detect_install_path() -> Option<PathBuf> {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

    if let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey("SOFTWARE\\Valve\\Steam")
        && let Ok(path) = key.get_value::<String, _>("SteamPath")
    {
        return Some(PathBuf::from(path));
    }

    if let Ok(key) =
        RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey("SOFTWARE\\WOW6432Node\\Valve\\Steam")
        && let Ok(path) = key.get_value::<String, _>("InstallPath")
    {
        return Some(PathBuf::from(path));
    }

    None
}

#[cfg(target_os = "linux")]
fn detect_install_path() -> Option<PathBuf> {
    let home = std::env::var("HOME").ok()?;
    let home = PathBuf::from(home);

    [
        home.join(".local/share/Steam"),
        home.join(".steam/steam"),
        home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
    ]
    .into_iter()
    .find(|p| p.is_dir())
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn detect_install_path() -> Option<PathBuf> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_override_path_and_lists_numeric_users() {
        let tmp = tempfile::tempdir().unwrap();
        let userdata = tmp.path().join("userdata");
        std::fs::create_dir_all(userdata.join("123").join("config")).unwrap();
        std::fs::create_dir_all(userdata.join("456").join("config")).unwrap();
        // non-numeric entries (e.g. stray files) must be ignored.
        std::fs::write(userdata.join("readme.txt"), b"hi").unwrap();

        let install = resolve(Some(tmp.path())).unwrap();

        assert_eq!(install.path, tmp.path());
        assert_eq!(install.user_ids, vec!["123", "456"]);
        assert_eq!(
            install.user_config_dir("123"),
            tmp.path().join("userdata/123/config")
        );
    }

    #[test]
    fn missing_userdata_dir_is_not_fatal() {
        let tmp = tempfile::tempdir().unwrap();

        let install = resolve(Some(tmp.path())).unwrap();

        assert!(install.user_ids.is_empty());
    }

    #[test]
    fn nonexistent_override_path_errors() {
        let err = resolve(Some(Path::new("/definitely/not/a/real/steam/path"))).unwrap_err();

        assert!(matches!(err, AppError::SteamDirNotFound));
    }
}
