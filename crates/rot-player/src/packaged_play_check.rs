use super::{select_creation, Options};
use rot_app::{
    creation::{component_play_check, CreationManifest},
    ResourceRoot,
};
use rot_assets::{resource_identity, MeshNormalPolicy, TextureRole};
use rot_behavior::play_check::{self, PlayCheck, Report, Status, MAX_CASE_BYTES, PACKAGED_PATH};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

pub(super) fn execute(options: &Options) -> bool {
    let result = run(options).and_then(|report| {
        serde_json::to_string(&report)
            .map(|json| (report.status, json))
            .map_err(|error| error.to_string())
    });
    match result {
        Ok((status, json)) => {
            println!("{json}");
            status == Status::Passed
        }
        Err(diagnostic) => {
            println!(
                "{}",
                serde_json::json!({"status": Status::InvalidCase, "diagnostic": diagnostic})
            );
            false
        }
    }
}

fn run(options: &Options) -> Result<Report, String> {
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    let descriptor = select_creation(options, &executable)?;
    let parent = descriptor
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let root = ResourceRoot::new(parent)?;
    let case_bytes = root
        .read_optional(PACKAGED_PATH, MAX_CASE_BYTES)
        .map_err(|error| format!("Cannot read packaged Play Check: {error}. Rebuild the Development Build."))?
        .ok_or_else(|| format!(
            "No packaged Play Check at {PACKAGED_PATH}. Save or re-pin a startup-scene Play Check and use a Development Build."
        ))?;
    let stamp = root
        .read_optional(
            component_play_check::STAMP_PATH,
            component_play_check::MAX_STAMP_BYTES,
        )
        .map_err(|error| {
            format!(
                "Cannot read packaged Play Check stamp: {error}. Rebuild the Development Build."
            )
        })?;
    let invalid_case =
        |error| format!("Invalid packaged Play Check: {error}. Fix the saved case and rebuild.");
    refuse_typed_commands(&root, &case_bytes)?;
    let cancel = Arc::new(AtomicBool::new(false));
    if let Some(stamp) = stamp {
        return component_play_check::run(&root, &case_bytes, &stamp, cancel).map_err(invalid_case);
    }

    let case = PlayCheck::decode(&case_bytes).map_err(invalid_case)?;
    let manifest = CreationManifest::load(&root).map_err(|error| {
        format!("Cannot load the application descriptor: {error}. Rebuild the package.")
    })?;
    if manifest.uses_cooked_scene() {
        return Err(format!(
            "The packaged Play Check is missing its component stamp at {}. Rebuild the Development Build.",
            component_play_check::STAMP_PATH
        ));
    }
    run_legacy(&root, &manifest, &case, cancel).map_err(|error| {
        format!("Cannot run the packaged Play Check: {error} Rebuild the package.")
    })
}

/// A build that is not a Development Build runs no typed commands, so a
/// recording that carries them cannot be checked there: the check fails
/// with this message rather than passing or failing for another reason.
pub(super) const TYPED_COMMANDS_NEED_DEVELOPMENT: &str = "The packaged Play Check's recording has typed commands; they run only in a Development Build. Rebuild as a Development Build or record the check without commands.";

fn refuse_typed_commands(root: &ResourceRoot, case_bytes: &[u8]) -> Result<(), String> {
    // A case that does not decode is reported by the run as before.
    let Ok(case) = PlayCheck::decode(case_bytes) else {
        return Ok(());
    };
    if !case.has_typed_commands() {
        return Ok(());
    }
    let development = CreationManifest::load(root)
        .map(|manifest| manifest.development)
        .unwrap_or(false);
    if development {
        Ok(())
    } else {
        Err(TYPED_COMMANDS_NEED_DEVELOPMENT.into())
    }
}

fn run_legacy(
    root: &ResourceRoot,
    manifest: &CreationManifest,
    case: &PlayCheck,
    cancel: Arc<AtomicBool>,
) -> Result<Report, String> {
    let session = manifest.load_session(root)?;
    let mut pins = BTreeMap::new();
    for (id, path) in &manifest.meshes {
        let policy = manifest
            .mesh_normal_policies
            .get(id)
            .copied()
            .unwrap_or(MeshNormalPolicy::Flat);
        pins.insert(id.clone(), root.mesh_pin(path, policy)?);
    }
    for (id, path) in &manifest.textures {
        let role = manifest
            .texture_roles
            .as_ref()
            .and_then(|roles| roles.get(id))
            .copied()
            .unwrap_or(TextureRole::BaseColor);
        pins.insert(id.clone(), root.texture_pin(path, role)?);
    }
    if let Some(sounds) = &manifest.sounds {
        for (id, path) in sounds {
            pins.insert(id.clone(), manifest.sound_pin(root, id, path)?);
        }
    }
    let loaded = manifest.load_clips(root, &Default::default())?;
    for (id, pin) in loaded.pins() {
        pins.insert(id.clone(), pin);
    }
    let tick_nanos =
        u64::try_from(manifest.tick_duration().as_nanos()).map_err(|error| error.to_string())?;
    Ok(play_check::run(
        &session,
        case,
        &resource_identity(&pins),
        tick_nanos,
        &loaded.clips(),
        cancel,
    ))
}
