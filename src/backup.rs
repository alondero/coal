//! Rolling backup of a Steam VDF file before it gets mutated.
//!
//! `backup_vdf_file` is called before every write to `shortcuts.vdf` in
//! the `add`/`remove` pipelines. It copies the file's bytes to a sibling
//! `.bak` next to it, overwriting any prior backup; this gives a
//! one-shot restore point without unbounded growth.
//!
//! Returns `Ok(None)` when the source doesn't exist (fresh install —
//! nothing to back up) so we don't pollute a brand-new `config/` with
//! an empty `.bak` that a future restore would mistake for real state.

use std::path::{Path, PathBuf};

use crate::error::AppError;

/// Copy `path` to `<path>.bak` next to it. Returns the backup path on
/// success, `None` if `path` did not exist (so the caller doesn't have
/// to check beforehand), or an `AppError` for any IO failure.
pub fn backup_vdf_file(path: &Path) -> Result<Option<PathBuf>, AppError> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(AppError::Unexpected(format!(
                "failed to read {}: {e}",
                path.display()
            )))
        }
    };

    let backup_path = backup_path_for(path);
    if let Some(parent) = backup_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            AppError::Unexpected(format!("failed to create {}: {e}", parent.display()))
        })?;
    }
    std::fs::write(&backup_path, &bytes).map_err(|e| {
        AppError::Unexpected(format!(
            "failed to write {}: {e}",
            backup_path.display()
        ))
    })?;

    Ok(Some(backup_path))
}

/// `<path>.bak` next to the original. Kept private — callers don't need
/// to construct this themselves; exposed only so tests can assert on it.
fn backup_path_for(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(".bak");
    PathBuf::from(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_copies_pre_mutation_bytes_verbatim() {
        let tmp = tempfile::tempdir().unwrap();
        let vdf = tmp.path().join("shortcuts.vdf");
        std::fs::write(&vdf, b"\x00shortcuts\x00\x08\x00trailing").unwrap();

        let result = backup_vdf_file(&vdf).unwrap();

        assert_eq!(
            result,
            Some(tmp.path().join("shortcuts.vdf.bak")),
            "backup path is the sibling .bak"
        );
        let backup_bytes = std::fs::read(result.unwrap()).unwrap();
        assert_eq!(
            backup_bytes, b"\x00shortcuts\x00\x08\x00trailing",
            "backup must be byte-identical to the source before we mutate it"
        );
    }

    #[test]
    fn backup_is_noop_when_source_does_not_exist() {
        let tmp = tempfile::tempdir().unwrap();
        let vdf = tmp.path().join("shortcuts.vdf");

        let result = backup_vdf_file(&vdf).unwrap();

        assert_eq!(
            result, None,
            "missing source -> Ok(None), no stray empty .bak file"
        );
        assert!(
            !tmp.path().join("shortcuts.vdf.bak").exists(),
            "no .bak is created on a fresh install where shortcuts.vdf doesn't exist"
        );
    }

    #[test]
    fn backup_overwrites_a_prior_backup_rolling_behaviour() {
        let tmp = tempfile::tempdir().unwrap();
        let vdf = tmp.path().join("shortcuts.vdf");

        // Pre-existing .bak from a previous mutation, with old content.
        std::fs::write(&vdf, b"second-state").unwrap();
        std::fs::write(tmp.path().join("shortcuts.vdf.bak"), b"first-state").unwrap();

        backup_vdf_file(&vdf).unwrap();

        assert_eq!(
            std::fs::read(tmp.path().join("shortcuts.vdf.bak")).unwrap(),
            b"second-state",
            "the new backup must replace the old one, not coexist"
        );
    }
}
