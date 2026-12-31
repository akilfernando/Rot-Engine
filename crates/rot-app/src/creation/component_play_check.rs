//! Bind an authored Play Check to the exact startup content staged for a Development Build.
use super::{
    AddressedGame, AddressedList, CreationManifest, ADDRESSED_DOCUMENTS, ADDRESSED_LIST,
    DESCRIPTOR_NAME,
};
use crate::ResourceRoot;
use rot_behavior::part_assets::AssetFiles;
use rot_behavior::play_check::{
    self, CheckIdentity, ComponentResources, PlayCheck, Report, Status, MAX_CASE_BYTES,
    PACKAGED_PATH,
};
use rot_scene::cooked_scene;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    io::{self, Read},
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

pub const STAMP_PATH: &str = "resources/play-check-component.json";
pub const MAX_STAMP_BYTES: usize = 1024;
const FORMAT: &str = "rot-component-play-check";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stamp {
    format: String,
    case_sha256: String,
    manifest_sha256: String,
    scene_sha256: String,
    resources_sha256: String,
}

/// Hash the final staged scene and encoded resources without decoding them.
pub fn encode_stamp(
    root: &ResourceRoot,
    manifest: &CreationManifest,
    case_bytes: &[u8],
    cancel: &AtomicBool,
) -> Result<Vec<u8>, String> {
    manifest.validate()?;
    require_development_cook(manifest)?;
    if case_bytes.len() > MAX_CASE_BYTES {
        return Err(format!("Play Check exceeds {MAX_CASE_BYTES} bytes"));
    }
    let content = content_digests(root, manifest, cancel)?;
    let stamp = Stamp {
        format: FORMAT.into(),
        case_sha256: digest(case_bytes),
        manifest_sha256: manifest_digest(manifest)?,
        scene_sha256: content.scene,
        resources_sha256: content.resources,
    };
    serde_json::to_vec(&stamp).map_err(|error| error.to_string())
}

fn require_development_cook(manifest: &CreationManifest) -> Result<(), String> {
    if !manifest.development || !manifest.uses_cooked_scene() {
        return Err("A component Play Check requires a cooked Development Build.".into());
    }
    Ok(())
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn manifest_digest(manifest: &CreationManifest) -> Result<String, String> {
    let mut hash = Sha256::new();
    serde_json::to_writer(&mut hash, manifest)
        .map_err(|error| format!("Cannot normalize {DESCRIPTOR_NAME}: {error}"))?;
    Ok(format!("{:x}", hash.finalize()))
}

struct ContentDigests {
    scene: String,
    resources: String,
}

fn content_digests(
    root: &ResourceRoot,
    manifest: &CreationManifest,
    cancel: &AtomicBool,
) -> Result<ContentDigests, String> {
    let scene = file_digest(root, &manifest.scene, cooked_scene::MAX_BYTES, cancel)?;
    let mut resources = Sha256::new();
    resources.update(b"rot-component-play-check-resources\0");
    add_files(&mut resources, root, manifest, cancel)?;
    // Nothing for a build of a project without addresses.
    if let Some(list) = AddressedList::load(root)? {
        for path in [ADDRESSED_LIST, ADDRESSED_DOCUMENTS] {
            resources.update(file_digest(root, path, cooked_scene::MAX_BYTES, cancel)?);
        }
        add_files(&mut resources, root, &list.resources, cancel)?;
    }
    Ok(ContentDigests {
        scene: format!("{scene:x}"),
        resources: format!("{:x}", resources.finalize()),
    })
}

/// Add every file that `manifest` names beside its scene.
fn add_files(
    resources: &mut Sha256,
    root: &ResourceRoot,
    manifest: &CreationManifest,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let meshes = manifest.meshes.iter().map(|(id, path)| {
        let limit = if extension(path) == Some(rot_assets::PACKAGED_MESH_EXTENSION) {
            rot_assets::MAX_PACKAGED_MESH_BYTES
        } else {
            rot_assets::MAX_SOURCE_BYTES
        };
        (b'M', id, path, limit)
    });
    let pages = (manifest.atlas_pages.iter()).map(|(id, page)| (id, &page.path));
    let textures = manifest.textures.iter().chain(pages).map(|(id, path)| {
        use rot_assets::{cooked_texture, TextureSourceFormat};
        let limit = if extension(path) == Some(cooked_texture::EXTENSION) {
            cooked_texture::MAX_BYTES
        } else {
            TextureSourceFormat::from_path(Path::new(path))
                .unwrap_or(TextureSourceFormat::Png)
                .source_limit()
        };
        (b'T', id, path, limit)
    });
    let sounds = manifest
        .sounds
        .iter()
        .flatten()
        .map(|(id, path)| (b'S', id, path, rot_assets::MAX_SOUND_SOURCE_BYTES));
    let clips = manifest
        .animations
        .iter()
        .flatten()
        .map(|(id, path)| (b'A', id, path, rot_scene::MAX_CLIP_BYTES));
    for (kind, id, path, limit) in meshes.chain(textures).chain(sounds).chain(clips) {
        resources.update([kind]);
        for key in [id, path] {
            resources.update((key.len() as u64).to_le_bytes());
            resources.update(key.as_bytes());
        }
        resources.update(file_digest(root, path, limit, cancel)?);
    }
    Ok(())
}

fn extension(path: &str) -> Option<&str> {
    Path::new(path).extension().and_then(|ext| ext.to_str())
}

type FileDigest = sha2::digest::Output<Sha256>;

fn file_digest(
    root: &ResourceRoot,
    path: &str,
    limit: usize,
    cancel: &AtomicBool,
) -> Result<FileDigest, String> {
    let file = root.open_regular(path)?;
    let fail = |error: io::Error| format!("resource {path}: {error}");
    let initial = file.metadata().map_err(fail)?.len();
    let limit = limit as u64;
    let too_large = || format!("resource {path}: file exceeds {limit} byte limit");
    if initial > limit {
        return Err(too_large());
    }
    let mut source = file.take(limit + 1);
    let mut buffer = [0; 64 * 1024];
    let mut read = 0;
    let mut hash = Sha256::new();
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("Play Check fingerprinting was cancelled.".into());
        }
        let count = source.read(&mut buffer).map_err(fail)?;
        if count == 0 {
            break;
        }
        read += count as u64;
        if read > limit {
            return Err(too_large());
        }
        hash.update(&buffer[..count]);
    }
    if read != initial {
        return Err(format!("resource {path}: file changed while being read"));
    }
    Ok(hash.finalize())
}

type Failure = (Status, String);

fn invalid(reason: impl std::fmt::Display) -> Failure {
    (
        Status::InvalidCase,
        format!("{reason} Create or re-pin the startup-scene Play Check and rebuild."),
    )
}

fn stale(reason: impl std::fmt::Display) -> Failure {
    (
        Status::Stale,
        format!("{reason} Rebuild the Development Build from the saved project."),
    )
}

impl Stamp {
    fn decode(bytes: &[u8]) -> Result<Self, Failure> {
        if bytes.len() > MAX_STAMP_BYTES {
            return Err(invalid("Packaged Play Check stamp is too large."));
        }
        let stamp: Self = serde_json::from_slice(bytes)
            .map_err(|error| invalid(format!("Invalid packaged Play Check stamp: {error}.")))?;
        let digests = [
            &stamp.case_sha256,
            &stamp.manifest_sha256,
            &stamp.scene_sha256,
            &stamp.resources_sha256,
        ];
        if stamp.format != FORMAT
            || digests.iter().any(|value| {
                value.len() != 64
                    || !value
                        .bytes()
                        .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
            })
        {
            return Err(invalid(
                "Invalid packaged Play Check stamp format or checksum.",
            ));
        }
        Ok(stamp)
    }

    fn verify_manifest(&self, manifest: &CreationManifest) -> Result<(), Failure> {
        if manifest_digest(manifest).map_err(invalid)? != self.manifest_sha256 {
            return Err(stale("Changed packaged Play Check application settings."));
        }
        require_development_cook(manifest).map_err(invalid)
    }

    fn verify_content(
        &self,
        root: &ResourceRoot,
        manifest: &CreationManifest,
        cancel: &AtomicBool,
    ) -> Result<(), Failure> {
        let current = content_digests(root, manifest, cancel).map_err(|error| {
            if cancel.load(Ordering::Relaxed) {
                return (Status::Cancelled, "Play Check cancelled.".into());
            }
            stale(format!(
                "Could not verify packaged Play Check content: {error}."
            ))
        })?;
        if current.scene != self.scene_sha256 {
            return Err(stale("Changed packaged Play Check startup scene."));
        }
        if current.resources != self.resources_sha256 {
            return Err(stale("Changed packaged Play Check encoded resources."));
        }
        Ok(())
    }
}

/// Run a stamped case without construction of a game host or access to on-disk saves.
/// The package is trusted local content. The second verification catches replacements
/// that persist across the real load; these checks are not isolation from a writer
/// deliberately replacing a file and then restoring its original bytes.
pub fn run(
    root: &ResourceRoot,
    case_bytes: &[u8],
    stamp_bytes: &[u8],
    cancel: Arc<AtomicBool>,
) -> Result<Report, String> {
    let case = PlayCheck::decode(case_bytes)?;
    match run_verified(root, &case, case_bytes, stamp_bytes, cancel) {
        Ok(report) => Ok(report),
        Err((status, diagnostic)) => Ok(Report {
            status,
            name: case.name.clone(),
            identity: case.identity.clone(),
            case_sha256: digest(&case.encode()?),
            completed_tick: 0,
            results: Vec::new(),
            diagnostic: Some(diagnostic.chars().take(512).collect()),
            script: None,
            scene_load: None,
        }),
    }
}

fn run_verified(
    root: &ResourceRoot,
    case: &PlayCheck,
    case_bytes: &[u8],
    stamp_bytes: &[u8],
    cancel: Arc<AtomicBool>,
) -> Result<Report, Failure> {
    let stamp = Stamp::decode(stamp_bytes)?;
    if digest(case_bytes) != stamp.case_sha256 {
        return Err(stale("Changed packaged Play Check case bytes."));
    }
    if case.scene_load.is_some() {
        return Err(invalid("Packaged Play Checks run the startup scene only."));
    }
    let manifest = CreationManifest::load(root)
        .map_err(|error| stale(format!("Could not verify {DESCRIPTOR_NAME}: {error}.")))?;
    stamp.verify_manifest(&manifest)?;
    stamp.verify_content(root, &manifest, &cancel)?;

    let loaded = (|| -> Result<_, String> {
        let scene = manifest.load_runtime_scene(root)?;
        let meshes = Arc::new(manifest.load_meshes(root)?);
        let clips = manifest.load_clips(root, &Default::default())?.clips();
        let sounds = manifest.load_sounds(root)?;
        let addressed = AddressedGame::load(root)?;
        Ok((scene, clips, meshes, sounds, addressed))
    })();

    for (path, bytes, limit) in [
        (PACKAGED_PATH, case_bytes, MAX_CASE_BYTES),
        (STAMP_PATH, stamp_bytes, MAX_STAMP_BYTES),
    ] {
        if root.read(path, limit).map_err(stale)? != bytes {
            return Err(stale(format!("Changed packaged Play Check file {path}.")));
        }
    }
    let current = CreationManifest::load(root).map_err(stale)?;
    stamp.verify_manifest(&current)?;
    stamp.verify_content(root, &manifest, &cancel)?;

    let (scene, clips, meshes, sounds, addressed) = loaded.map_err(|error| {
        invalid(format!(
            "Could not load packaged Play Check content: {error}."
        ))
    })?;
    // The exporter verified the authored scene and resource identity before
    // binding it to the exact cooked bytes. Derive the replay inputs from
    // the loaded scene and actual manifest for the usual identity comparison.
    let scene = scene.scene();
    let identity = CheckIdentity::for_saved_scene(
        case.identity.scene_sha256.clone(),
        &scene.actions,
        case.identity.resources_sha256.clone(),
        manifest.tick_duration().as_nanos() as u64,
    )
    .map_err(invalid)?;
    let mut sound_durations = crate::audio::sound_durations(&sounds);
    let mut sound_beats = crate::audio::sound_beats(&sounds);
    if let Some((seconds, beats)) = addressed.as_ref().map(|game| game.heard()) {
        sound_durations.extend(seconds.clone());
        sound_beats.extend(beats.clone());
    }
    let own = AssetFiles {
        meshes: meshes.keys().cloned().collect(),
        textures: manifest.textures.keys().cloned().collect(),
        sounds: sounds.keys().cloned().collect(),
        clips: clips.keys().cloned().collect(),
    };
    Ok(play_check::run_component_with_resources(
        scene,
        case,
        identity,
        &clips,
        ComponentResources {
            meshes,
            sound_durations,
            sound_beats,
            addressed: addressed.map(|game| game.for_scene(own)),
            physics: Arc::new(manifest.physics),
            game_variables: manifest.game_variables.into(),
            shader_values: manifest.shader_values.into(),
        },
        cancel,
    ))
}
