//! Wires Tickets 2-6 into the actual `add`/`remove` execution pipelines.
//! See Ticket 7 on the map for the ordering this was scoped against.
//!
//! `SteamProcessControl` and `sgdb::Client` are both passed in rather
//! than constructed here, so tests can substitute a fake process
//! control (never touches a real OS process — see
//! `process_control`'s module doc) and a `sgdb::Client` pointed at a
//! local mock server instead of the real SteamGridDB API.

use crate::appid::{self, ArtworkKind};
use crate::backup;
use crate::cli::{AddArgs, RemoveArgs};
use crate::error::AppError;
use crate::output::Output;
use crate::process_control::SteamProcessControl;
use crate::sgdb::{self, Asset};
use crate::shortcuts::ShortcutsFile;
use crate::steam::SteamInstall;

/// One piece of artwork this run would fetch/has fetched: the filename
/// it maps to under `grid/` (already encodes which artwork kind it is)
/// and the SteamGridDB asset it came from.
struct PlannedArtwork {
    filename: String,
    asset: Asset,
}

pub async fn add(
    args: &AddArgs,
    dry_run: bool,
    install: &SteamInstall,
    process: &dyn SteamProcessControl,
    sgdb: &sgdb::Client,
) -> Result<Output, AppError> {
    if !args.exe.is_file() {
        return Err(AppError::TargetNotFound(format!(
            "exe not found: {}",
            args.exe.display()
        )));
    }

    let name = args
        .name
        .clone()
        .or_else(|| {
            args.exe
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
        })
        .ok_or_else(|| AppError::Unexpected("could not determine shortcut name".into()))?;

    if process.is_running() && !args.restart {
        return Err(AppError::SteamRunning);
    }

    let game_id = match args.sgdb_id {
        Some(id) => id,
        None => resolve_game_id(sgdb, &name).await?,
    };

    let exe_quoted = appid::quote_exe(&args.exe);
    let appid_32 = appid::appid_32(&exe_quoted, &name);
    let appid_64 = appid::appid_64(appid_32);

    let planned_artwork = select_artwork(sgdb, game_id, appid_64).await?;

    if dry_run {
        let shortcuts_written: Vec<String> = install
            .user_ids
            .iter()
            .map(|id| {
                install
                    .user_config_dir(id)
                    .join("shortcuts.vdf")
                    .display()
                    .to_string()
            })
            .collect();
        return Ok(Output {
            action: "add",
            status: "dry-run",
            name: Some(name),
            appid: Some(appid_32),
            dry_run: true,
            steam_users: install.user_ids.clone(),
            shortcuts_written,
            artwork_written: planned_artwork.iter().map(|p| p.filename.clone()).collect(),
            backups_written: Vec::new(),
            warnings: Vec::new(),
        });
    }

    let did_shutdown = process.is_running();
    if did_shutdown {
        process.shutdown(&install.path)?;
    }

    let (fetched_artwork, mut warnings) = download_all(sgdb, planned_artwork).await;

    let mut shortcuts_written = Vec::new();
    let mut artwork_written = Vec::new();
    let mut backups_written = Vec::new();
    for user_id in &install.user_ids {
        let config_dir = install.user_config_dir(user_id);
        let shortcuts_path = config_dir.join("shortcuts.vdf");
        let mut file = load_shortcuts(&shortcuts_path)?;
        file.upsert(
            appid_32,
            &exe_quoted,
            &name,
            args.launch_options.as_deref(),
            &args.tags,
        );
        let backup_path = match backup::backup_vdf_file(&shortcuts_path) {
            Ok(Some(p)) => Some(p),
            Ok(None) => None,
            Err(e) => {
                // Best-effort: a backup failure must not block a
                // legitimate mutation, but the user should still see
                // it -- same shape as the artwork-download warnings.
                warnings.push(format!("backup failed for {}: {e}", shortcuts_path.display()));
                None
            }
        };
        write_file(&shortcuts_path, &file.to_bytes())?;
        shortcuts_written.push(shortcuts_path.display().to_string());
        if let Some(p) = backup_path {
            backups_written.push(p.display().to_string());
        }

        let grid_dir = config_dir.join("grid");
        for (filename, bytes) in &fetched_artwork {
            sgdb::save_to_grid_dir(&grid_dir, filename, bytes)?;
            artwork_written.push(grid_dir.join(filename).display().to_string());
        }
    }

    if did_shutdown {
        process.restart(&install.path)?;
    }

    Ok(Output {
        action: "add",
        status: "success",
        name: Some(name),
        appid: Some(appid_32),
        dry_run: false,
        steam_users: install.user_ids.clone(),
        shortcuts_written,
        artwork_written,
        backups_written,
        warnings,
    })
}

pub async fn remove(
    args: &RemoveArgs,
    dry_run: bool,
    install: &SteamInstall,
    process: &dyn SteamProcessControl,
) -> Result<Output, AppError> {
    if process.is_running() && !args.restart {
        return Err(AppError::SteamRunning);
    }

    if dry_run {
        let mut affected = Vec::new();
        for user_id in &install.user_ids {
            let path = install.user_config_dir(user_id).join("shortcuts.vdf");
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            let Ok(file) = ShortcutsFile::parse(&bytes) else {
                continue;
            };
            if target_matches(&file, args) {
                affected.push(user_id.clone());
            }
        }
        return Ok(Output {
            action: "remove",
            status: "dry-run",
            name: args.name.clone(),
            appid: args.appid,
            dry_run: true,
            steam_users: affected,
            shortcuts_written: Vec::new(),
            artwork_written: Vec::new(),
            backups_written: Vec::new(),
            warnings: Vec::new(),
        });
    }

    let did_shutdown = process.is_running();
    if did_shutdown {
        process.shutdown(&install.path)?;
    }

    let mut removed_from = Vec::new();
    let mut backups_written = Vec::new();
    let mut warnings = Vec::new();
    for user_id in &install.user_ids {
        let path = install.user_config_dir(user_id).join("shortcuts.vdf");
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let mut file = ShortcutsFile::parse(&bytes)?;

        let target_appid = args.appid.or_else(|| {
            args.name
                .as_deref()
                .and_then(|n| file.find_appid_by_name(n))
        });

        let removed = match (&args.name, args.appid) {
            (_, Some(id)) => file.remove_by_appid(id),
            (Some(name), None) => file.remove_by_name(name),
            (None, None) => false,
        };

        if removed {
            let backup_path = match backup::backup_vdf_file(&path) {
                Ok(Some(p)) => Some(p),
                Ok(None) => None,
                Err(e) => {
                    warnings.push(format!("backup failed for {}: {e}", path.display()));
                    None
                }
            };
            write_file(&path, &file.to_bytes())?;
            if let Some(p) = backup_path {
                backups_written.push(p.display().to_string());
            }
            if let Some(id) = target_appid {
                remove_artwork(
                    &install.user_config_dir(user_id).join("grid"),
                    appid::appid_64(id),
                );
            }
            removed_from.push(user_id.clone());
        }
    }

    if did_shutdown {
        process.restart(&install.path)?;
    }

    if removed_from.is_empty() {
        return Err(AppError::TargetNotFound(
            "no shortcut matched the given name/appid".into(),
        ));
    }

    Ok(Output {
        action: "remove",
        status: "success",
        name: args.name.clone(),
        appid: args.appid,
        dry_run: false,
        steam_users: removed_from,
        shortcuts_written: Vec::new(),
        artwork_written: Vec::new(),
        backups_written,
        warnings,
    })
}

fn target_matches(file: &ShortcutsFile, args: &RemoveArgs) -> bool {
    match (&args.name, args.appid) {
        (_, Some(id)) => file.find_appids().contains(&id),
        (Some(name), None) => file.find_appid_by_name(name).is_some(),
        (None, None) => false,
    }
}

async fn resolve_game_id(sgdb: &sgdb::Client, name: &str) -> Result<u64, AppError> {
    let candidates = sgdb.search(name).await?;
    match candidates.len() {
        0 => Err(AppError::TargetNotFound(format!(
            "no SteamGridDB match for {name:?}"
        ))),
        1 => Ok(candidates[0].id),
        _ => Err(AppError::AmbiguousTarget(candidates)),
    }
}

/// Best asset per kind. Grid-portrait is intentionally not attempted:
/// SteamGridDB's `grids` endpoint returns both orientations together,
/// distinguished by width/height, but `sgdb::Asset` doesn't carry
/// dimensions yet (Ticket 5 didn't need them) — see the map's "Not yet
/// specified" for this gap rather than guessing at a wrong pick.
async fn select_artwork(
    sgdb: &sgdb::Client,
    game_id: u64,
    appid_64: u64,
) -> Result<Vec<PlannedArtwork>, AppError> {
    let mut planned = Vec::new();
    let kinds: [(ArtworkKind, Vec<Asset>); 4] = [
        (ArtworkKind::Grid, sgdb.grids(game_id).await?),
        (ArtworkKind::Hero, sgdb.heroes(game_id).await?),
        (ArtworkKind::Logo, sgdb.logos(game_id).await?),
        (ArtworkKind::Icon, sgdb.icons(game_id).await?),
    ];

    for (kind, assets) in kinds {
        if let Some(best) = sgdb::pick_best(&assets) {
            let ext = sgdb::mime_to_ext(&best.mime);
            planned.push(PlannedArtwork {
                filename: appid::artwork_filename(appid_64, kind, ext),
                asset: best.clone(),
            });
        }
    }

    Ok(planned)
}

/// Download every planned asset, in order. A single failed download
/// doesn't abort the whole `add` — the artwork step is best-effort
/// relative to the shortcut itself actually existing — but the failure
/// is recorded as a warning rather than silently dropped, so a caller
/// scripting off exit code + `--json` still sees that something didn't
/// fully complete.
async fn download_all(
    sgdb: &sgdb::Client,
    planned: Vec<PlannedArtwork>,
) -> (Vec<(String, Vec<u8>)>, Vec<String>) {
    let mut fetched = Vec::new();
    let mut warnings = Vec::new();
    for p in planned {
        match sgdb.download(&p.asset).await {
            Ok(bytes) => fetched.push((p.filename, bytes)),
            Err(e) => warnings.push(format!("failed to download {}: {e}", p.filename)),
        }
    }
    (fetched, warnings)
}

fn load_shortcuts(path: &std::path::Path) -> Result<ShortcutsFile, AppError> {
    match std::fs::read(path) {
        Ok(bytes) => ShortcutsFile::parse(&bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(ShortcutsFile::empty()),
        Err(e) => Err(AppError::Unexpected(format!(
            "failed to read {}: {e}",
            path.display()
        ))),
    }
}

fn write_file(path: &std::path::Path, bytes: &[u8]) -> Result<(), AppError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            AppError::Unexpected(format!("failed to create {}: {e}", parent.display()))
        })?;
    }
    std::fs::write(path, bytes)
        .map_err(|e| AppError::Unexpected(format!("failed to write {}: {e}", path.display())))
}

/// Best-effort delete of every filename convention an appid could have
/// been saved under (we don't know which extension was actually used).
fn remove_artwork(grid_dir: &std::path::Path, appid_64: u64) {
    let kinds = [
        ArtworkKind::Grid,
        ArtworkKind::GridPortrait,
        ArtworkKind::Hero,
        ArtworkKind::Logo,
        ArtworkKind::Icon,
    ];
    for kind in kinds {
        for ext in ["png", "jpg", "webp"] {
            let _ =
                std::fs::remove_file(grid_dir.join(appid::artwork_filename(appid_64, kind, ext)));
        }
    }
    let _ = std::fs::remove_file(grid_dir.join(appid::icon_ico_filename(appid_64)));
}
