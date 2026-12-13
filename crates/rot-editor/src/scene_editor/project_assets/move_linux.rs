//! Linux move of a source and its import settings. Read through the opened
//! folders. No directory lookup by path replaces a held source at validation.
use super::*;
use crate::scene_editor::{
    component_workspace::project_uses_scan, project_startup::ProjectDirectory,
};

fn open(folder: &OwnedFd, name: &str, limit: usize) -> Result<(fs::File, at::Stat), String> {
    let file = fs::File::from(
        at::openat(
            folder,
            name,
            at::OFlags::RDONLY | at::OFlags::NOFOLLOW | at::OFlags::NONBLOCK | at::OFlags::CLOEXEC,
            at::Mode::empty(),
        )
        .map_err(|e| format!("Could not open {name}. {e}"))?,
    );
    let original = at::fstat(&file).map_err(|e| e.to_string())?;
    if at::FileType::from_raw_mode(original.st_mode) != at::FileType::RegularFile {
        return Err(format!("Expected a regular source file at {name}."));
    }
    if original.st_size as u64 > limit as u64 {
        return Err(format!("{name} is too large to move."));
    }
    Ok((file, original))
}

fn folder_current(root: &fs::File, path: &Path, held: &OwnedFd) -> Result<(), String> {
    let current = open_folder(root, path).map_err(|e| e.to_string())?;
    let identify = |dir: &OwnedFd| {
        at::fstat(dir)
            .map(|s| (s.st_dev, s.st_ino))
            .map_err(|e| e.to_string())
    };
    if identify(&current)? != identify(held)? {
        return Err("An asset folder changed. Choose the destination again.".into());
    }
    Ok(())
}

pub(super) fn move_to_folder(
    store: &AssetStore,
    held_root: &fs::File,
    id: &str,
    source: &Path,
    folder: &Path,
    active: impl Fn() -> bool,
) -> Result<PathBuf, String> {
    let expected = movable_identity(store, id, source)?;
    if !folder.starts_with("Assets") || source.parent() == Some(folder)
        || folder.components().any(|part| !matches!(part, std::path::Component::Normal(name) if !name.to_string_lossy().starts_with('.')))
    {
        return Err("Choose a different existing folder inside Assets.".into());
    }
    let (origin, leaf) = open_source_folder(held_root, source)?;
    let destination = folder.join(leaf);
    let target = open_folder(held_root, folder)
        .map_err(|e| format!("Destination must be an existing folder without symlinks: {e}"))?;
    let relative = source.to_str().ok_or("The source path is not Unicode.")?;
    let to = destination
        .to_str()
        .ok_or("The destination is not Unicode.")?;
    let limit = AssetStore::project_source_limit(to).map_err(|e| e.to_string())?;
    let sidecar = format!("{leaf}.rotmeta");
    free_pair(&target, leaf, &sidecar)?;
    check_move_destination(store, to)?;
    let project = ProjectDirectory::capture(store.root())?;
    let cancelled = || !active();
    let check = project_uses_scan::check_move(&project, store, relative, to, &cancelled)?;
    let (input, original) = open(&origin, leaf, limit)?;
    let (settings, original_meta) =
        read_source_input(&origin, &sidecar, rot_assets::MAX_PROJECT_SIDECAR_BYTES)?;
    store
        .verify_move_sidecar(id, relative, &settings)
        .map_err(|e| e.to_string())?;
    verify_move_contents(
        input,
        relative,
        original.st_size as u64,
        expected.as_deref(),
        store.model(id).is_some(),
    )?;
    // Settings lock first. Both locks are nonblocking. Keep parsing and
    // model conversion out of this section.
    project.with_move_lock(|| {
        store
            .with_current_catalog(|| {
                let fail = rot_assets::AssetError;
                check.verify(&cancelled).map_err(fail)?;
                folder_current(held_root, source.parent().unwrap(), &origin).map_err(fail)?;
                folder_current(held_root, folder, &target).map_err(fail)?;
                move_asset_pair(
                    &origin,
                    leaf,
                    &target,
                    leaf,
                    Some((&original, &original_meta, &settings)),
                    &active,
                )
                .map_err(|error| fail(format!("Move from {relative} to {to} failed. {error}")))
            })
            .map_err(|e| e.to_string())
    })?;
    Ok(destination)
}

fn free_pair(target: &OwnedFd, new: &str, sidecar: &str) -> Result<(), String> {
    for name in [new, sidecar] {
        match at::statat(target, name, at::AtFlags::SYMLINK_NOFOLLOW) {
            Ok(_) => return Err(format!("Destination already contains {name}.")),
            Err(Errno::NOENT) => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(())
}

fn held_entry(parent: &OwnedFd, name: &str) -> Result<(OwnedFd, at::Stat), String> {
    let file = at::openat(
        parent,
        name,
        at::OFlags::PATH | at::OFlags::NOFOLLOW | at::OFlags::CLOEXEC,
        at::Mode::empty(),
    )
    .map_err(|e| format!("{name}: {e}"))?;
    let stat = at::fstat(&file).map_err(|e| e.to_string())?;
    if at::FileType::from_raw_mode(stat.st_mode) != at::FileType::RegularFile {
        return Err("Expected a regular source file and its import sidecar.".into());
    }
    Ok((file, stat))
}

pub(super) fn move_asset_pair(
    origin: &OwnedFd,
    old: &str,
    target: &OwnedFd,
    new: &str,
    expected: Option<(&at::Stat, &at::Stat, &[u8])>,
    active: impl Fn() -> bool,
) -> Result<(), String> {
    let old_meta = format!("{old}.rotmeta");
    let new_meta = format!("{new}.rotmeta");
    if !active() {
        return Err("Project closed before the asset was moved.".into());
    }
    // A live descriptor prevents the inode from being reused during recovery.
    let (_source, original) = held_entry(origin, old)?;
    let (_settings, meta) = held_entry(origin, &old_meta)?;
    if expected.is_some_and(|(file, sidecar, _)| {
        !same_source_input(file, &original) || !same_source_input(sidecar, &meta)
    }) {
        return Err("The source or its import settings changed. Try moving it again.".into());
    }
    free_pair(target, new, &new_meta)?;
    // Keep settings hidden until we own the destination source as well.
    // If another writer claims both names during rollback, the stable ID
    // must never be attached to that writer's unrelated source.
    let mut nonce = [0; 16];
    rot_support::platform::ipc::unpredictable_bytes(&mut nonce).map_err(|e| e.to_string())?;
    let stage = rot_assets::project_move_recovery_name(u128::from_le_bytes(nonce));
    let no_replace = at::RenameFlags::NOREPLACE;
    let here =
        |folder: &OwnedFd, name: &str| at::statat(folder, name, at::AtFlags::SYMLINK_NOFOLLOW);
    let same_settings = || here(target, &stage).is_ok_and(|s| after_rename(&meta, &s));
    let same_destination = || here(target, new).is_ok_and(|s| after_rename(&original, &s));
    at::renameat_with(
        origin,
        old_meta.as_str(),
        target,
        stage.as_str(),
        no_replace,
    )
    .map_err(|e| e.to_string())?;

    let mut original_at_origin = original;
    let failure = if !active() {
        "Project closed during the asset move.".to_owned()
    } else if !same_settings()
        || !here(origin, old).is_ok_and(|current| same_source_input(&original, &current))
    {
        "The source or its settings changed during the asset move.".to_owned()
    } else if let Err(error) = at::renameat_with(origin, old, target, new, no_replace) {
        error.to_string()
    } else {
        let reason = if !active() || !same_settings() || !same_destination() {
            "The project, source or settings changed during the move.".to_owned()
        } else {
            match at::renameat_with(
                target,
                stage.as_str(),
                target,
                new_meta.as_str(),
                no_replace,
            ) {
                Ok(()) => return Ok(()),
                Err(error) => format!("Could not publish {new_meta}. {error}"),
            }
        };
        // Never restore an unrecognized source or attach its original
        // settings to a late occupant of either location.
        if !same_destination() || at::renameat_with(target, new, origin, old, no_replace).is_err() {
            return Err(format!("{reason} Could not return {new} to {old}. Check both folders and {stage} in the destination."));
        }
        original_at_origin = here(origin, old)
            .map_err(|error| format!("{reason} Check {old} and {stage}. {error}"))?;
        if !after_rename(&original, &original_at_origin) {
            return Err(format!(
                "{reason} {old} changed. Check {stage} in the destination."
            ));
        }
        reason
    };

    if here(origin, old).is_ok_and(|current| same_source_input(&original_at_origin, &current)) {
        if same_settings()
            && at::renameat_with(
                target,
                stage.as_str(),
                origin,
                old_meta.as_str(),
                no_replace,
            )
            .is_ok()
        {
            return Err(failure);
        }
        // Only write beside the unchanged original, and never over a
        // competitor. A normal refresh assigns IDs to unknown prefabs.
        if let Some((_, _, bytes)) = expected {
            if restore_verified(origin, old, &original_at_origin, &old_meta, bytes).is_ok() {
                return Err(format!("{failure} Restored {old_meta} beside the original source. Check {new_meta} and {stage} before trying again."));
            }
        }
    }
    Err(format!("{failure} Could not restore {old_meta}. Check {new_meta} and {stage} in the destination before retrying."))
}

// Rename changes ctime. The source and settings descriptors stay open so
// their device/inode pairs cannot be reused while we check the new names.
fn after_rename(previous: &at::Stat, current: &at::Stat) -> bool {
    previous.st_dev == current.st_dev
        && previous.st_ino == current.st_ino
        && previous.st_size == current.st_size
        && previous.st_mtime == current.st_mtime
        && previous.st_mtime_nsec == current.st_mtime_nsec
}

fn restore_verified(
    origin: &OwnedFd,
    leaf: &str,
    source: &at::Stat,
    sidecar: &str,
    bytes: &[u8],
) -> io::Result<()> {
    let directory = PathBuf::from(format!("/proc/self/fd/{}", origin.as_raw_fd()));
    let mut staged = tempfile::NamedTempFile::new_in(&directory)?;
    staged.write_all(bytes)?;
    staged.as_file().sync_all()?;
    let current = at::statat(origin, leaf, at::AtFlags::SYMLINK_NOFOLLOW)?;
    if !same_source_input(source, &current) {
        return Err(io::Error::other("The original source changed."));
    }
    staged
        .persist_noclobber(directory.join(sidecar))
        .map_err(|e| e.error)?;
    Ok(())
}
