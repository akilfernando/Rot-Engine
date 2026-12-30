//! Cook each scene and hand off the finished game.
use super::*;

const GAME_NOTICES: [(&str, &[u8]); 3] = [
    ("LICENSE-MIT", include_bytes!("../../../../../LICENSE-MIT")),
    (
        "LICENSE-APACHE",
        include_bytes!("../../../../../LICENSE-APACHE"),
    ),
    (
        "THIRD_PARTY_NOTICES.txt",
        include_bytes!("../../../../../packaging/GAME-NOTICES.txt"),
    ),
];

impl BuildRequest {
    pub(super) fn publish_output(
        self,
        destination: &Path,
        player: &Path,
        cancel: &AtomicBool,
        format: OutputFormat,
        mut report: impl FnMut(BuildStage),
    ) -> Result<BuildArtifact, PublishError> {
        let cancelled = || {
            if cancel.load(Ordering::Relaxed) {
                Err(PublishError::Cancelled)
            } else {
                Ok(())
            }
        };
        cancelled()?;
        report(BuildStage::Preparing);
        let name = destination
            .file_name()
            .filter(|_| destination.is_absolute())
            .ok_or_else(|| {
                BuildFailureKind::InvalidDestination
                    .detail(format!("Invalid build path: {}", destination.display()))
            })?;
        #[cfg(windows)]
        let _ = format;
        #[cfg(target_os = "linux")]
        let archive_root = if format.is_archive() {
            Some(build_archive::game_name(name).ok_or_else(|| {
                BuildFailureKind::InvalidDestination
                    .detail("Choose an absolute path ending in .tar.gz.")
            })?)
        } else {
            None
        };
        let parent = destination
            .parent()
            .expect("an absolute path with a filename has a parent");
        let submitted = parent;
        let parent = submitted.canonicalize().map_err(|error| {
            BuildFailureKind::ParentUnavailable.detail(format!("{}: {error}", submitted.display()))
        })?;
        let destination = parent.join(name);
        project_request::refuse_destination_in_assets(&self.project_root, &destination)?;
        match destination.symlink_metadata() {
            Ok(_) => {
                return Err(BuildFailureKind::DestinationOccupied
                    .detail(format!("Existing path: {}", destination.display()))
                    .into())
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(BuildFailureKind::ParentUnavailable
                    .detail(format!("{}: {error}", destination.display()))
                    .into())
            }
        }
        let mut player_file = host_build::open_player(player).map_err(|error| {
            BuildFailureKind::PlayerUnavailable.detail(format!("{}: {error}", player.display()))
        })?;
        let mut files = host_build::Staging::new(&parent, submitted).map_err(|error| {
            BuildFailureKind::ParentUnavailable.detail(format!("{}: {error}", parent.display()))
        })?;
        let result = (|| {
            let prefab_pins = placed_prefabs::pins(&self)?;
            let prefab_root = self.project_root.clone();
            let prefab_owner = self.project_owner.clone();
            let verify_prefabs = || -> Result<(), BuildFailure> {
                if !prefab_pins.is_empty() {
                    prefab_owner
                        .verify()
                        .map_err(|error| BuildFailureKind::AssetUnavailable.detail(error))?;
                    placed_prefabs::verify(&prefab_root, &prefab_pins)?;
                }
                Ok(())
            };
            let check_warning = self.cook(&mut files, cancel, &mut report, cancelled)?;
            report(BuildStage::CopyingPlayer);
            files
                .copy_player(player, &mut player_file)
                .map_err(|error| error.to_string())?;
            for (name, bytes) in GAME_NOTICES {
                cancelled()?;
                files
                    .write(files.path().join(name), bytes)
                    .map_err(|error| {
                        BuildFailureKind::BuildFailed.detail(format!("Staging {name}: {error}"))
                    })?;
            }
            #[cfg(windows)]
            let inventory = match files.inventory(cancel) {
                Ok(ready) => ready,
                Err(error) => {
                    cancelled()?;
                    return Err(error.to_string().into());
                }
            };
            let publish_error = |error: io::Error| {
                let kind = match error.kind() {
                    io::ErrorKind::AlreadyExists | io::ErrorKind::DirectoryNotEmpty => {
                        BuildFailureKind::DestinationOccupied
                    }
                    // Windows can report access denied when a competing folder exists.
                    io::ErrorKind::PermissionDenied if destination.symlink_metadata().is_ok() => {
                        BuildFailureKind::DestinationOccupied
                    }
                    io::ErrorKind::NotFound
                    | io::ErrorKind::NotADirectory
                    | io::ErrorKind::PermissionDenied
                    | io::ErrorKind::ReadOnlyFilesystem => BuildFailureKind::ParentUnavailable,
                    _ => BuildFailureKind::BuildFailed,
                };
                kind.detail(format!("Publishing {}: {error}", destination.display()))
            };
            let verify_identity = || {
                if !files.parent_matches() {
                    return Err(BuildFailureKind::ParentUnavailable
                        .detail("The build destination parent changed while building."));
                }
                if !files.stage_matches() {
                    return Err(BuildFailureKind::BuildFailed
                        .detail("The staged build folder changed while building."));
                }
                Ok(())
            };
            cancelled()?;
            verify_identity()?;
            #[cfg(target_os = "linux")]
            if let Some(top) = archive_root {
                use rustix::fs::{linkat, AtFlags, CWD};
                use std::os::fd::AsRawFd;
                let mut archive = tempfile::Builder::new()
                    .prefix(".rot-archive-")
                    .tempfile_in(format!("/proc/self/fd/{}", files.parent.as_raw_fd()))
                    .map_err(|error| BuildFailureKind::ParentUnavailable.detail(error))?;
                report(BuildStage::CompressingArchive);
                let bytes = build_archive::write(archive.as_file_mut(), files.path(), top, cancel);
                cancelled()?;
                let bytes = bytes.map_err(|error| BuildFailureKind::BuildFailed.detail(error))?;
                verify_identity()?;
                cancelled()?;
                report(BuildStage::Finishing);
                verify_prefabs()?;
                cancelled()?;
                // Publish the verified open file by its held descriptor, without
                // replacing an output that appeared during compression.
                linkat(
                    CWD,
                    format!("/proc/self/fd/{}", archive.as_file().as_raw_fd()),
                    &files.parent,
                    name,
                    AtFlags::SYMLINK_FOLLOW,
                )
                .map_err(io::Error::from)
                .map_err(publish_error)?;
                return Ok(BuildArtifact::Archive(ArchiveArtifact {
                    path: destination,
                    bytes,
                    report: None,
                    check_warning,
                }));
            }
            cancelled()?;
            report(BuildStage::Finishing);
            verify_prefabs()?;
            cancelled()?;
            verify_identity()?;
            #[cfg(target_os = "linux")]
            let directory = files.publish(&destination).map_err(publish_error)?;
            #[cfg(windows)]
            let directory = match files.publish_ready(&destination, inventory, cancel) {
                Err(error)
                    if error.kind() == io::ErrorKind::Interrupted
                        && cancel.load(Ordering::Relaxed) =>
                {
                    return Err(PublishError::Cancelled)
                }
                result => result.map_err(publish_error)?,
            };
            Ok(BuildArtifact::Folder(FolderArtifact {
                path: destination,
                directory,
                check_warning,
            }))
        })();
        #[cfg(windows)]
        if result.is_err() {
            if let Err(cleanup) = files.discard() {
                let mut failure = match result {
                    Err(PublishError::Failed(failure)) => failure,
                    _ => BuildFailureKind::BuildFailed.detail("Build cancelled."),
                };
                failure.diagnostic.push_str(&format!(" {cleanup}"));
                return Err(failure.into());
            }
        }
        result
    }

    pub(super) fn cook(
        mut self,
        files: &mut host_build::Staging,
        cancel: &AtomicBool,
        report: &mut impl FnMut(BuildStage),
        cancelled: impl Fn() -> Result<(), PublishError> + Copy,
    ) -> Result<Option<String>, PublishError> {
        let root = files.path().to_owned();
        let stage = root.as_path();
        let icon = if self.player.icon.is_some() {
            self.player.validate_project()?;
            self.player
                .read_icon(&rot_app::ResourceRoot::new(&self.project_root)?)?
                .map(|(bytes, _)| bytes)
        } else {
            None
        };
        let icon = icon.as_deref();
        let fonts = pack_fonts(&mut self.player, &self.project_root)?;
        let profile = self.player.clone();
        let transition = self.transition.take();
        let catalog = self.catalog.take();
        let game_name = self.game_name.take();
        let strings = self.strings.clone();
        let language_file = self.language_file.clone();
        report(BuildStage::CookingScenes);
        let check_warning =
            self.stage_scene(files, stage, game_name.as_deref(), icon, cancel, cancelled)?;
        if let Some((route, mut target)) = transition {
            cancelled()?;
            let child = stage.join(STARTUP_TARGET_DIRECTORY);
            files.mkdir(&child).map_err(|error| error.to_string())?;
            target.player.clone_from(&profile);
            let _ = target
                .stage_scene(files, &child, game_name.as_deref(), icon, cancel, cancelled)
                .map_err(|error| match error {
                    PublishError::Failed(failure) => {
                        failure.at_transition_target(&route.target_scene_id).into()
                    }
                    PublishError::Cancelled => PublishError::Cancelled,
                })?;
            let descriptor =
                serde_json::to_vec_pretty(&route).map_err(|error| error.to_string())?;
            files
                .write(stage.join(STARTUP_TRANSITION_NAME), descriptor)
                .map_err(|error| error.to_string())?;
        }
        if let Some((catalog, scenes)) = catalog {
            for (directory, mut request) in scenes {
                cancelled()?;
                let child = stage.join(directory);
                files.mkdir_all(&child).map_err(|error| error.to_string())?;
                request.player.clone_from(&profile);
                let _ = request.stage_scene(
                    files,
                    &child,
                    game_name.as_deref(),
                    icon,
                    cancel,
                    cancelled,
                )?;
            }
            files
                .write(
                    stage.join(SCENE_CATALOG_NAME),
                    serde_json::to_vec_pretty(&catalog).map_err(|error| error.to_string())?,
                )
                .map_err(|error| error.to_string())?;
        }
        if let Some((bytes, _)) = &strings {
            files
                .write(stage.join(rot_scene::localization::STRINGS_FILE), bytes)
                .map_err(|error| error.to_string())?;
        }
        if let Some((bytes, _)) = &language_file {
            files
                .write(
                    stage.join(rot_scene::localization::assets::ASSETS_FILE),
                    bytes,
                )
                .map_err(|error| error.to_string())?;
        }
        if !fonts.is_empty() {
            files
                .mkdir(&stage.join(PACKED_FONTS))
                .map_err(|error| error.to_string())?;
            for (name, bytes) in &fonts {
                files
                    .write(stage.join(name), bytes)
                    .map_err(|error| error.to_string())?;
            }
        }
        cancelled()?;
        Ok(check_warning)
    }

    fn stage_scene(
        self,
        files: &mut host_build::Staging,
        stage: &Path,
        game_name: Option<&str>,
        icon: Option<&[u8]>,
        cancel: &AtomicBool,
        cancelled: impl Fn() -> Result<(), PublishError>,
    ) -> Result<Option<String>, PublishError> {
        self.source
            .with_verified_saved(|| ())
            .map_err(|error| BuildFailureKind::SceneUnavailable.detail(error))?;
        if let Some(source) = &self.scene.scene().screen_color {
            rot_render::validate_screen_color(source).map_err(|error| {
                BuildFailureKind::BuildFailed.detail(format!("{}: {error}", self.scene.scene().id))
            })?;
        }
        let shader_values = rot_scene::shader_values::ShaderValues::new(&self.shader_values);
        for (id, material) in &self.scene.scene().materials {
            if let Some(source) =
                rot_render::resolve_material_shader(material, Some(&shader_values))
            {
                rot_render::validate_surface_shader(&source).map_err(|error| {
                    BuildFailureKind::BuildFailed.detail(format!("material {id}: {error}"))
                })?;
            }
        }
        fn asset_error(error: impl ToString) -> BuildFailure {
            BuildFailureKind::AssetUnavailable.detail(error)
        }
        let cache = CookCache(&self.project_root);
        let mut cook_dependencies = SceneDependencies::default();
        let mut sound = self.scene.sound_asset_references();
        let DrawDependencies {
            meshes: mesh_ids,
            texture_roles: mut roles,
            ..
        } = self.dependencies;
        let atlases = self.atlases;
        roles.retain(|id, _| !atlases.stands_in_for(id));
        let language_assets: BTreeSet<String> = self.language_assets.ids().cloned().collect();
        roles.extend(self.language_assets.textures);
        sound.assets.extend(self.language_assets.sounds);
        let animated = !self
            .scene
            .active_animation_clip_ids()
            .map_err(|error| error.to_string())?
            .is_empty();
        let mut manifest = CreationManifest {
            format: FORMAT.into(),
            version: if animated {
                VERSION
            } else if sound.uses_sound {
                NO_ANIMATION_VERSION
            } else {
                NO_AUDIO_VERSION
            },
            // Unkeyed manifests also use the root title for legacy saves.
            title: match (game_name, &self.player.title) {
                (Some(_), Some(title)) => title.clone(),
                _ => self.scene.scene().id.clone(),
            },
            game_name: game_name.map(str::to_owned),
            player: self.player,
            input: self.input,
            audio: self.audio,
            physics: self.physics,
            game_variables: self.game_variables,
            shader_values: self.shader_values,
            scene: COOKED_SCENE_NAME.into(),
            meshes: BTreeMap::new(),
            mesh_normal_policies: BTreeMap::new(),
            textures: BTreeMap::new(),
            texture_roles: Some(roles.clone()),
            sounds: sound.uses_sound.then(BTreeMap::new),
            streamed_sounds: BTreeSet::new(),
            cooked_sounds: BTreeMap::new(),
            animations: animated.then(BTreeMap::new),
            tick_millis: None,
            tick_nanos: Some(rot_behavior::DEFAULT_FIXED_TICK.as_nanos() as u64),
            initial_camera: None,
            development: self.development,
            texture_settings: BTreeMap::new(),
            language_assets,
            sound_beats: BTreeMap::new(),
            atlas_pages: BTreeMap::new(),
        };
        if let Some(bytes) = icon {
            let name = rot_app::creation::PACKAGED_PLAYER_ICON;
            files
                .write(stage.join(name), bytes)
                .map_err(|error| error.to_string())?;
            manifest.player.icon = Some(name.into());
        }
        let mut lua_sources = BTreeMap::new();
        let resource_dir = stage.join("assets");
        if let Some(assets) = self.assets {
            files
                .mkdir(&resource_dir)
                .map_err(|error| error.to_string())?;
            if !manifest.language_assets.is_empty() {
                files
                    .mkdir(&stage.join(LANGUAGE_ASSETS_DIRECTORY))
                    .map_err(|error| error.to_string())?;
            }
            let copied = assets.read_verified_build_payloads(&cache, |id, payload| {
                if cancel.load(Ordering::Relaxed) {
                    return Err(rot_assets::AssetError("Cancelled".into()));
                }
                if let Some(path) = assets.script_path(id) {
                    let rot_assets::ExportPayload::Bytes(bytes) = payload else {
                        return Err(rot_assets::AssetError(format!(
                            "Lua source {path} is a streamed sound."
                        )));
                    };
                    cook_dependencies.source("lua", id, path, &bytes);
                    let text = rot_assets::visual_script::script_text(path, &bytes).map_err(
                        |failure| rot_assets::AssetError(format!("Script {path}: {failure}")),
                    )?;
                    lua_sources.insert(
                        id.to_owned(),
                        super::super::script_assets::source(id, path, text),
                    );
                    return Ok(());
                }
                if atlases.holds(id) && !roles.contains_key(id) {
                    // Verified and known to the cook, but only a page ships.
                    if let rot_assets::ExportPayload::Bytes(bytes) = &payload {
                        cook_dependencies.source("asset", id, "atlas", bytes);
                    }
                    return Ok(());
                }
                let (extension, map) = if mesh_ids.contains(id) {
                    let policy = assets.mesh_normal_policy(id).ok_or_else(|| {
                        rot_assets::AssetError(format!("Mesh {id} needs a valid import."))
                    })?;
                    manifest.mesh_normal_policies.insert(id.into(), policy);
                    (rot_assets::PACKAGED_MESH_EXTENSION, &mut manifest.meshes)
                } else if let Some(role) = roles.get(id) {
                    if assets.texture_role(id) != Some(*role) {
                        return Err(rot_assets::AssetError(format!(
                            "Texture {id} has the wrong import role."
                        )));
                    }
                    if let Some(settings) = assets
                        .texture_settings(id)
                        .map(rot_assets::TextureImportSettings::for_player)
                        .filter(|settings| !settings.is_default())
                    {
                        manifest.texture_settings.insert(id.into(), settings);
                    }
                    let extension = if payload.is_cooked_texture() {
                        rot_assets::cooked_texture::EXTENSION
                    } else {
                        assets.texture_package_extension(id).ok_or_else(|| {
                            rot_assets::AssetError(format!(
                                "Texture {id} needs a supported extension."
                            ))
                        })?
                    };
                    (extension, &mut manifest.textures)
                } else if sound.assets.contains(id) && assets.kind(id) == Some(AssetKind::Sound) {
                    if let Some(beat) = assets.sound_beat(id) {
                        manifest.sound_beats.insert(id.into(), beat);
                    }
                    (
                        if matches!(payload, rot_assets::ExportPayload::CookedSound { .. }) {
                            rot_assets::audio_cook::EXTENSION
                        } else {
                            assets.sound_package_extension(id).ok_or_else(|| {
                                rot_assets::AssetError(format!(
                                    "Sound {id} needs a supported extension."
                                ))
                            })?
                        },
                        manifest.sounds.as_mut().expect("sound map"),
                    )
                } else {
                    return Err(rot_assets::AssetError(format!(
                        "Resource {id} has the wrong type."
                    )));
                };
                let folder = if manifest.language_assets.contains(id) {
                    LANGUAGE_ASSETS_DIRECTORY
                } else {
                    "assets"
                };
                let path = format!("{folder}/{id}.{extension}");
                match &payload {
                    rot_assets::ExportPayload::Bytes(bytes) => {
                        let interpretation = if let Some(role) = roles.get(id) {
                            format!("{extension}:{role:?}")
                        } else {
                            extension.to_owned()
                        };
                        cook_dependencies.source("asset", id, &interpretation, bytes);
                    }
                    rot_assets::ExportPayload::CookedSound { pin, streaming, .. } => {
                        if *streaming {
                            manifest.streamed_sounds.insert(id.into());
                        }
                        manifest.cooked_sounds.insert(id.into(), *pin);
                        let interpretation =
                            format!("{:?}:{}:{:?}", pin.encoding, streaming, pin.source_sha256);
                        cook_dependencies.pin(
                            "cooked sound",
                            id,
                            &interpretation,
                            pin.encoded_sha256,
                        );
                    }
                    rot_assets::ExportPayload::StreamedSound { pin, .. } => {
                        manifest.streamed_sounds.insert(id.into());
                        cook_dependencies.pin("streamed sound", id, extension, pin.source_sha256());
                    }
                }
                files.payload(&stage.join(&path), payload)?;
                map.insert(id.into(), path);
                Ok(())
            });
            cancelled()?;
            copied.map_err(|error| BuildFailureKind::AssetUnavailable.detail(error))?;
            for page in atlases.pack().map_err(asset_error)? {
                cancelled()?;
                let (extension, bytes) = page.encode(&cache).map_err(asset_error)?;
                let path = format!("assets/{}.{extension}", page.id);
                files
                    .write(stage.join(&path), bytes)
                    .map_err(|error| error.to_string())?;
                manifest.atlas_pages.insert(
                    page.id,
                    rot_app::creation::AtlasPage {
                        path,
                        filter: page.texture.sampling.filter,
                        padding: page.padding,
                        sprites: page.sprites,
                    },
                );
            }
            for (id, bytes) in assets.clips() {
                cancelled()?;
                let path = format!("assets/{id}.json");
                cook_dependencies.source("animation", id, "", bytes);
                files
                    .write(stage.join(&path), bytes.as_slice())
                    .map_err(|error| error.to_string())?;
                manifest
                    .animations
                    .as_mut()
                    .ok_or_else(|| "Unexpected animation resource.".to_owned())?
                    .insert(id.clone(), path);
            }
        }
        self.script_prefabs
            .verify()
            .map_err(|error| BuildFailureKind::AssetUnavailable.detail(error))?;
        for (id, hash) in self.script_prefabs.identities() {
            cook_dependencies.source("prefab", id, "", hash.as_bytes());
        }
        for (file, hash) in self.script_prefabs.scene_identities() {
            cook_dependencies.source("scene part", file, "", hash.as_bytes());
        }
        for file in self.placed_prefabs.files() {
            cook_dependencies.source("linked prefab", &file.id, "", file.hash.as_bytes());
        }
        cook_dependencies.source(
            "input actions",
            "project",
            "",
            &serde_json::to_vec(&rot_scene::input::action_map_identity_wire(&self.actions))
                .map_err(|error| error.to_string())?,
        );
        let identity = cook_dependencies.identity(self.source.digest(), &manifest)?;
        let bytes = cook::scene(&cache, identity, || {
            if !self.bake_scripts {
                return rot_scene::cooked_scene::encode(self.scene.scene(), identity)
                    .map_err(PublishError::from);
            }
            let mut authored = self.placed_prefabs.materialize(&self.source)?;
            authored.actions.clone_from(&self.actions);
            let mut engine = rot_behavior::Engine::new(rot_behavior::Limits::default())
                .map_err(|error| error.to_string())?;
            for (id, source) in &lua_sources {
                cancelled()?;
                engine.check_script_file(id, source).map_err(|error| {
                    BuildFailureKind::AssetUnavailable
                        .detail(format!("Lua source {}: {error}", source.path))
                })?;
            }
            self.script_prefabs
                .bake(&mut authored, &lua_sources)
                .map_err(|error| BuildFailureKind::AssetUnavailable.detail(error))?;
            super::super::script_assets::bake_verified_files(&mut authored, lua_sources)
                .map_err(|error| error.to_string())?;
            rot_scene::cooked_scene::encode(&authored, identity).map_err(PublishError::from)
        })?;
        cancelled()?;
        files
            .write(stage.join(&manifest.scene), bytes)
            .map_err(|error| error.to_string())?;
        manifest.validate()?;
        let resources = rot_app::ResourceRoot::new(stage)?;
        let scene = manifest.load_runtime_scene(&resources)?;
        let meshes = manifest.load_meshes(&resources).map_err(asset_error)?;
        let textures = manifest.load_textures(&resources).map_err(asset_error)?;
        let atlases = manifest
            .load_atlases(&resources, &textures)
            .map_err(asset_error)?;
        manifest.load_sounds(&resources).map_err(asset_error)?;
        let clips = manifest
            .load_clips(&resources, &Default::default())
            .map_err(asset_error)?
            .clips();
        let mut engine = rot_behavior::Engine::new(rot_behavior::Limits::default())
            .map_err(|error| asset_error(error.to_string()))?;
        engine.set_clips(clips);
        engine.set_collision_meshes(std::sync::Arc::new(meshes.clone()));
        let frame = if self.run_lifecycle {
            let mut session = rot_behavior::SceneSession::new(Vec::new(), scene.scene().id.clone())
                .with_audio_settings(manifest.audio.clone())
                .with_physics_settings(manifest.physics.clone())
                .with_shader_values(&manifest.shader_values)
                .with_gamepad_labels(manifest.input.gamepad_labels);
            if let Some((_, table)) = &self.strings {
                session = session.with_string_table(table.clone()).with_localization(
                    &manifest.player.localization,
                    &table.languages,
                    std::sync::Arc::default(),
                );
            }
            engine
                .reset_component_with_session(scene.scene(), 0, false, session)
                .map_err(|diagnostic| asset_error(diagnostic.message))?
                .draw_frame()
                .clone()
        } else {
            for (id, source) in scene.scene().script_sources_snapshot() {
                engine
                    .check_source(&id, &source)
                    .map_err(|diagnostic| asset_error(diagnostic.message))?;
            }
            rot_scene::ComponentDrawPlan::build_initial_frame(
                scene.scene(),
                0,
                manifest.physics.sorting_layers(),
            )
            .map_err(|error| asset_error(error.to_string()))?
        };
        rot_app::Content::from_packed_frame(frame, meshes, textures, atlases)
            .map_err(asset_error)?;
        let descriptor = serde_json::to_vec_pretty(&manifest).map_err(|error| error.to_string())?;
        if descriptor.len() > rot_app::creation::MAX_DESCRIPTOR_BYTES {
            return Err(BuildFailureKind::BuildFailed
                .detail("Build asset mappings exceed the player descriptor size limit.")
                .into());
        }
        files
            .write(stage.join(DESCRIPTOR_NAME), descriptor)
            .map_err(|error| error.to_string())?;
        match self.play_check {
            Some(check) => check.stage(files, stage, &self.source, &manifest, cancel),
            None => Ok(None),
        }
    }
}
