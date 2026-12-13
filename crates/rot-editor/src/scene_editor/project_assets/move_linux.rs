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
    for name in [leaf, sidecar.as_str()] {
        match at::statat(&target, name, at::AtFlags::SYMLINK_NOFOLLOW) {
            Ok(_) => return Err(format!("Destination already contains {name}.")),
            Err(Errno::NOENT) => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    check_move_destination(store, to)?;
    let project = ProjectDirectory::capture(store.root())?;
    let cancelled = || !active();
    let check = project_uses_scan::check_move(&project, relative, to, &cancelled)?;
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
                let named = |name: &str| {
                    at::statat(&origin, name, at::AtFlags::SYMLINK_NOFOLLOW)
                        .map_err(|e| fail(e.to_string()))
                };
                if !same_source_input(&original, &named(leaf)?)
                    || !same_source_input(&original_meta, &named(&sidecar)?)
                {
                    return Err(fail(
                        "The source or its import settings changed. Try moving it again.".into(),
                    ));
                }
                move_asset_pair(&origin, leaf, &target, leaf, &active).map_err(fail)
            })
            .map_err(|e| e.to_string())
    })?;
    Ok(destination)
}
