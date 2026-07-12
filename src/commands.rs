use crate::cli::{AddArgs, RemoveArgs};
use crate::error::AppError;
use crate::output::Output;

/// Stub for the `add` flow.
///
/// Real Steam-path resolution, artwork lookup, and shortcuts.vdf writing
/// land in later tickets; for now this only validates the request shape
/// so the CLI skeleton is end-to-end testable.
pub fn add(args: &AddArgs, dry_run: bool) -> Result<Output, AppError> {
    let name = args
        .name
        .clone()
        .or_else(|| {
            args.exe
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
        })
        .ok_or_else(|| AppError::Unexpected("could not determine shortcut name".into()))?;

    Ok(Output {
        action: "add",
        status: "pending",
        name: Some(name),
        appid: None,
        dry_run: Some(dry_run),
    })
}

/// Stub for the `remove` flow. See [`add`] for why this doesn't mutate
/// shortcuts.vdf yet.
pub fn remove(args: &RemoveArgs, dry_run: bool) -> Result<Output, AppError> {
    Ok(Output {
        action: "remove",
        status: "pending",
        name: args.name.clone(),
        appid: args.appid,
        dry_run: Some(dry_run),
    })
}
