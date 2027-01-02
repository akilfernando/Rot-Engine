use rot_assets::AssetStore;
use rot_scene::component_scene::{ComponentScene, ScriptFile};
use std::collections::BTreeMap;

use super::script_prefab_assets::ScriptPrefabs;

const _: () = assert!(rot_assets::MAX_LUA_SOURCE_BYTES == rot_scene::MAX_SOURCE_BYTES);

pub(super) fn source(id: &str, path: &str, text: String) -> ScriptFile {
    ScriptFile {
        asset_id: id.to_owned(),
        path: path.to_owned(),
        text,
    }
}

/// An error's text with the project file in place of `source_id`, the name
/// its baked source has (`file-lua-1`).
pub(super) fn with_script_path(text: &str, source_id: &str, file: &ScriptFile) -> String {
    let path = format!("{}:", file.path);
    text.replace(&format!("rot/{source_id}:"), &path)
        .replace(&format!("{source_id}:"), &path)
}

pub(super) fn module_ids(store: &AssetStore) -> impl Iterator<Item = &str> {
    store
        .infos()
        .filter(|info| {
            info.kind == rot_assets::AssetKind::Script
                && info.source.starts_with("Assets/")
                && info.source.ends_with(".lua")
        })
        .map(|info| info.id.as_str())
}

pub(super) fn module_files(files: &BTreeMap<String, ScriptFile>) -> BTreeMap<String, ScriptFile> {
    files
        .values()
        .filter(|file| file.path.starts_with("Assets/") && file.path.ends_with(".lua"))
        .map(|file| (file.path.clone(), file.clone()))
        .collect()
}

pub(super) fn bake_verified_files(
    scene: &mut ComponentScene,
    mut files: BTreeMap<String, ScriptFile>,
) -> Result<(), rot_scene::SceneError> {
    scene.script_modules.extend(module_files(&files));
    let attached = scene.script_asset_ids();
    files.retain(|id, _| attached.contains(id.as_str()));
    scene.bake_script_assets(files)
}

pub(crate) fn reload_candidate(
    store: &AssetStore,
    asset_id: &str,
    observed_hash: &str,
) -> Option<(ProjectSource, ScriptFile)> {
    let (info, text) = store.ready_script(asset_id)?;
    let hash = info.hash.as_ref()?;
    (hash != observed_hash).then(|| {
        (
            ProjectSource {
                asset_id: asset_id.to_owned(),
                source: info.source.clone(),
                accepted_hash: hash.clone(),
            },
            source(asset_id, &info.source, text.to_string()),
        )
    })
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub(crate) struct ProjectSource {
    pub asset_id: String,
    pub source: String,
    pub accepted_hash: String,
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SourceStatus {
    Ready,
    Changed,
    Unavailable,
}

#[derive(serde::Serialize)]
pub(crate) struct SourceObservation<'a> {
    #[serde(flatten)]
    pub captured: &'a ProjectSource,
    pub current_source: Option<&'a str>,
    pub status: SourceStatus,
}

impl ProjectSource {
    pub(crate) fn observe<'a>(&'a self, assets: Option<&'a AssetStore>) -> SourceObservation<'a> {
        let info = assets
            .and_then(|store| store.asset_info(&self.asset_id))
            .filter(|info| info.kind == rot_assets::AssetKind::Script);
        let status = match info {
            Some(info) if info.status == rot_assets::AssetStatus::Ready => {
                if info.hash.as_deref() == Some(&self.accepted_hash) {
                    SourceStatus::Ready
                } else {
                    SourceStatus::Changed
                }
            }
            _ => SourceStatus::Unavailable,
        };
        SourceObservation {
            captured: self,
            current_source: info.map(|info| info.source.as_str()),
            status,
        }
    }
}

pub(crate) type ProjectSources = BTreeMap<String, ProjectSource>;

pub(super) fn resolved(
    scene: &ComponentScene,
    assets: Option<&AssetStore>,
    verify: bool,
    prefabs: &ScriptPrefabs,
) -> Result<Option<ComponentScene>, String> {
    resolve(scene, assets, verify, prefabs, None)
}

#[cfg(test)]
pub(crate) fn resolved_for_play(
    scene: &ComponentScene,
    assets: Option<&AssetStore>,
) -> Result<(Option<ComponentScene>, ProjectSources), String> {
    resolved_with_open_scenes(scene, &[], assets)
}

/// The same with the scenes open beside `scene`: the start of the run adds
/// each as it is in the editor, unsaved changes included.
pub(crate) fn resolved_with_open_scenes(
    scene: &ComponentScene,
    open: &[crate::behavior_ui::OpenPart],
    assets: Option<&AssetStore>,
) -> Result<(Option<ComponentScene>, ProjectSources), String> {
    let mut provenance = BTreeMap::new();
    let prefabs = ScriptPrefabs::capture_with_open_scenes(scene, open, assets)?;
    prefabs.verify()?;
    let scene = resolve(scene, assets, true, &prefabs, Some(&mut provenance))?;
    Ok((scene, provenance))
}

fn resolve(
    scene: &ComponentScene,
    assets: Option<&AssetStore>,
    verify: bool,
    prefabs: &ScriptPrefabs,
    mut provenance: Option<&mut ProjectSources>,
) -> Result<Option<ComponentScene>, String> {
    let ids = scene.script_asset_ids();
    let Some(store) = assets else {
        return if ids.is_empty() && !prefabs.is_empty() && prefabs.scripts().next().is_none() {
            let mut resolved = scene.clone();
            prefabs.bake(&mut resolved, &BTreeMap::new())?;
            Ok(Some(resolved))
        } else if ids.is_empty() && prefabs.is_empty() {
            Ok(None)
        } else {
            Err("Lua sources need a ready Assets catalog.".to_owned())
        };
    };
    let module_ids: Vec<_> = module_ids(store).collect();
    if ids.is_empty() && module_ids.is_empty() && prefabs.is_empty() {
        return Ok(None);
    }
    if verify {
        for object in &scene.objects {
            for component in &object.components {
                let properties = match &component.kind {
                    rot_scene::component_scene::Component::Script {
                        binding,
                        source_kind: Some(_),
                        ..
                    } if component.enabled => &binding.properties,
                    _ => continue,
                };
                for (name, value) in properties {
                    if let rot_scene::PropertyValue::SoundRef(cue) = value {
                        let Some(asset) = cue.asset_id.as_deref() else {
                            continue;
                        };
                        if store
                            .asset_info(asset)
                            .is_none_or(|info| info.status != rot_assets::AssetStatus::Ready)
                            || store.sound(asset).is_none()
                        {
                            return Err(format!(
                                "Sound cue {name:?} on {} needs a ready WAV ({asset}).",
                                object.name
                            ));
                        }
                    }
                }
            }
        }
    }
    let mut sources = BTreeMap::new();
    for id in ids {
        let (info, text) = if verify {
            store
                .verify_script(id)
                .map_err(|failure| failure.to_string())?
        } else {
            store.ready_script(id).ok_or_else(|| {
                format!(
                    "Lua source {} is unavailable; repair the file in Assets.",
                    store.asset_info(id).map_or(id, |info| info.source.as_str())
                )
            })?
        };
        sources.insert(id.to_owned(), source(id, &info.source, text.to_string()));
    }
    let mut resolved = scene.clone();
    let keys = resolved
        .bake_script_assets_with_keys(sources)
        .map_err(|failure| failure.to_string())?;
    for id in module_ids {
        let Some((info, text)) = store.ready_script(id) else {
            continue;
        };
        let text = if verify {
            store
                .verify_script(id)
                .map_err(|error| error.to_string())?
                .1
        } else {
            text
        };
        resolved.script_modules.insert(
            info.source.clone(),
            source(id, &info.source, text.to_string()),
        );
        if let Some(provenance) = provenance.as_deref_mut() {
            provenance.insert(
                info.source.clone(),
                ProjectSource {
                    asset_id: id.to_owned(),
                    source: info.source.clone(),
                    accepted_hash: info.hash.clone().expect("ready module hash"),
                },
            );
        }
    }
    let all_files = resolved
        .script_modules
        .values()
        .map(|file| (file.asset_id.clone(), file.clone()))
        .chain(
            resolved
                .script_files
                .values()
                .map(|file| (file.asset_id.clone(), file.clone())),
        )
        .collect();
    prefabs.bake(&mut resolved, &all_files)?;
    if let Some(provenance) = provenance {
        name_prefab_scripts(&resolved, store, provenance);
        for (asset_id, variants) in keys {
            let info = store.asset_info(&asset_id).expect("resolved Lua asset");
            let accepted_hash = info.hash.as_ref().expect("accepted Lua hash");
            for key in variants.into_values() {
                provenance.insert(
                    key,
                    ProjectSource {
                        asset_id: asset_id.clone(),
                        source: info.source.clone(),
                        accepted_hash: accepted_hash.clone(),
                    },
                );
            }
        }
    }
    Ok(Some(resolved))
}

/// A part's or prefab's Script runs under its runtime key; name it by the
/// file it was baked from, as a top-level Script is.
pub(super) fn name_prefab_scripts(
    scene: &ComponentScene,
    store: &AssetStore,
    provenance: &mut ProjectSources,
) {
    for prefab in scene.runtime_prefabs.values() {
        for (key, file) in &prefab.scene().script_files {
            let info = store.asset_info(&file.asset_id);
            let Some(hash) = info.and_then(|info| info.hash.clone()) else {
                continue;
            };
            provenance
                .entry(key.clone())
                .or_insert_with(|| ProjectSource {
                    asset_id: file.asset_id.clone(),
                    source: file.path.clone(),
                    accepted_hash: hash,
                });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_scene::component_scene::{Component, ComponentInstance, ScriptSourceKind};
    use rot_scene::{BehaviorBinding, BindingTarget, Scene, Session};

    #[test]
    fn play_bakes_the_clips_its_animation_players_name_and_skips_a_missing_one() {
        let dir = tempfile::tempdir().unwrap();
        let assets_dir = dir.path().join("Assets/Motion");
        std::fs::create_dir_all(&assets_dir).unwrap();
        let bob = r#"{"duration": 2.0, "keys": [{"time": 0.0}, {"time": 1.0, "translation": [0.0, 1.0, 0.0]}]}"#;
        std::fs::write(assets_dir.join("Bob.anim.json"), bob).unwrap();
        std::fs::write(assets_dir.join("Unused.anim.json"), "{}").unwrap();
        let store = AssetStore::open(dir.path()).unwrap();
        let (files, issues) = store.read_project_animation_clips();
        assert!(issues.is_empty(), "{issues:?}");
        let bob_id = files
            .iter()
            .find(|file| file.source.ends_with("Bob.anim.json"))
            .unwrap()
            .id
            .clone();

        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        for (object, clip) in scene.objects.iter_mut().zip([bob_id.as_str(), "clip-gone"]) {
            object.components.push(ComponentInstance {
                id: format!("{}-player", object.id),
                enabled: true,
                kind: Component::AnimationPlayer(rot_scene::animation_clip::AnimationPlayer {
                    clip: clip.into(),
                    ..Default::default()
                }),
            });
        }
        scene.validate().unwrap();
        // The saved scene names clips by ID and holds none.
        assert!(scene.animation_clips.is_empty());
        let (baked, _) = resolved_for_play(&scene, Some(&store)).unwrap();
        let baked = baked.expect("a scene with a clip is resolved for Play");
        assert_eq!(
            baked.animation_clips.keys().collect::<Vec<_>>(),
            [&bob_id],
            "only the clip a player names, and not the missing one"
        );
        assert_eq!(baked.animation_clips[&bob_id].keys.len(), 2);
        baked.validate().unwrap();
        // A changed clip file changes what Play gets.
        std::fs::write(
            assets_dir.join("Bob.anim.json"),
            r#"{"duration": 3.0, "keys": [{"time": 0.0}]}"#,
        )
        .unwrap();
        let (baked, _) = resolved_for_play(&scene, Some(&store)).unwrap();
        assert_eq!(baked.unwrap().animation_clips[&bob_id].duration, 3.0);
    }

    #[test]
    fn changing_a_timeline_file_changes_what_both_scenes_bake() {
        use rot_scene::timeline::Timeline;
        use rot_scene::timeline_sequence::resolve_timeline;
        let dir = tempfile::tempdir().unwrap();
        let assets_dir = dir.path().join("Assets");
        std::fs::create_dir_all(&assets_dir).unwrap();
        let lift = |height: f32| {
            format!(
                r#"{{"duration": 2.0, "tracks": [{{"target": "Platform", "keys": [{{"time": 0.0}}, {{"time": 2.0, "translation": [0.0, {height}, 0.0]}}]}}]}}"#
            )
        };
        std::fs::write(assets_dir.join("Lift.timeline.json"), lift(3.0)).unwrap();
        let store = AssetStore::open(dir.path()).unwrap();
        let (files, issues) = store.read_project_timeline_files();
        assert!(issues.is_empty(), "{issues:?}");
        let id = files[0].id.clone();

        // Two scenes bind the file's one slot to different objects.
        let scene_binding = |bound: usize| {
            let mut scene =
                ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
            let target = scene.objects[bound].id.clone();
            scene.objects[0].components.push(ComponentInstance {
                id: "director-timeline".into(),
                enabled: true,
                kind: Component::Timeline(Timeline {
                    sequence: id.clone(),
                    bindings: [("Platform".to_owned(), target.clone())].into(),
                    ..Timeline::default()
                }),
            });
            scene.validate().unwrap();
            assert!(
                scene.timeline_sequences.is_empty(),
                "a saved scene holds none"
            );
            (scene, target)
        };
        let scenes = [scene_binding(0), scene_binding(1)];
        assert_ne!(scenes[0].1, scenes[1].1);
        let baked_end = |scene: &ComponentScene| {
            let (baked, _) = resolved_for_play(scene, Some(&store)).unwrap();
            let baked = baked.expect("a scene with a Timeline file is resolved for Play");
            baked.validate().unwrap();
            let Component::Timeline(timeline) = &baked.objects[0].components.last().unwrap().kind
            else {
                unreachable!()
            };
            let resolved = resolve_timeline(
                timeline,
                &baked.timeline_sequences,
                &baked.objects,
                &baked.objects[0].id,
            );
            assert!(resolved.warnings.is_empty(), "{:?}", resolved.warnings);
            let track = &resolved.timeline.tracks[0];
            (track.target.clone(), track.keys[1].translation[1])
        };
        for (scene, target) in &scenes {
            assert_eq!(baked_end(scene), (target.clone(), 3.0));
        }
        std::fs::write(assets_dir.join("Lift.timeline.json"), lift(5.0)).unwrap();
        for (scene, target) in &scenes {
            assert_eq!(
                baked_end(scene),
                (target.clone(), 5.0),
                "the changed file reaches every scene that binds it"
            );
        }
    }

    #[test]
    fn file_script_cues_are_independent_and_bake_into_the_sound_closure() {
        use rot_scene::input::{ActionFrame, ActionValue, ButtonState};
        use rot_scene::{PropertyValue, SoundRef};

        let dir = tempfile::tempdir().unwrap();
        let assets_dir = dir.path().join("Assets");
        std::fs::create_dir(&assets_dir).unwrap();
        std::fs::write(
            assets_dir.join("shared.lua"),
            r#"
            return {update=function(transform, properties, dt, host)
                if host.button("fire").pressed then host.play_sound("confirm") end
                return transform
            end, on_update=function() math.abs(nil) end}
        "#,
        )
        .unwrap();
        let wav = b"RIFF\x26\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\x02\0\0\0\0\0";
        let mut store = AssetStore::open(dir.path()).unwrap();
        store.import("shared", "Assets/shared.lua").unwrap();
        for id in ["near", "far"] {
            std::fs::write(assets_dir.join(format!("{id}.wav")), wav).unwrap();
            store.import(id, &format!("Assets/{id}.wav")).unwrap();
        }

        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.actions = serde_json::from_value(serde_json::json!({
            "fire":{"kind":{"type":"button","keys":["space"]}}
        }))
        .unwrap();
        for (object, (asset, gain)) in scene
            .objects
            .iter_mut()
            .zip([("near", 0.25), ("far", 0.75)])
        {
            object.components.push(ComponentInstance {
                id: format!("cue-{asset}"),
                enabled: true,
                kind: Component::Script {
                    source_kind: Some(ScriptSourceKind::Asset),
                    movement: Default::default(),
                    binding: BehaviorBinding {
                        target: BindingTarget::Object(object.id.clone()),
                        source_id: "shared".into(),
                        enabled: true,
                        properties: BTreeMap::from([(
                            "confirm".into(),
                            PropertyValue::SoundRef(SoundRef {
                                asset_id: Some(asset.into()),
                                gain,
                                playback: Default::default(),
                            }),
                        )]),
                        state_defaults: Default::default(),
                        commands: Default::default(),
                    },
                },
            });
        }
        scene.validate().unwrap();
        let (baked, provenance) = resolved_for_play(&scene, Some(&store)).unwrap();
        let baked = baked.unwrap();
        assert!(baked.sources.is_empty());
        assert_eq!(baked.script_files.len(), 1);
        let track = &provenance[baked.script_files.keys().next().unwrap()];
        assert_eq!(track.asset_id, "shared");
        assert_eq!(track.source, "Assets/shared.lua");
        assert_eq!(
            track.accepted_hash,
            rot_behavior::source_hash(store.script("shared").unwrap())
        );
        assert!(track.observe(Some(&store)).status == SourceStatus::Ready);
        assert_eq!(
            baked.sound_asset_references().assets,
            ["far".into(), "near".into()].into()
        );
        let mut engine = rot_behavior::Engine::new(Default::default()).unwrap();
        let mut runtime = engine.reset_component(&baked, 0).unwrap();
        assert!(runtime.audio_batch().is_none());
        engine
            .step_with_input(
                &mut runtime,
                &ActionFrame(BTreeMap::from([(
                    "fire".into(),
                    ActionValue::Button(ButtonState {
                        held: true,
                        pressed: true,
                        released: false,
                    }),
                )])),
            )
            .unwrap();
        let cues = &runtime.audio_batch().unwrap().cues;
        assert_eq!(cues.len(), 2);
        assert!(cues
            .iter()
            .any(|cue| cue.binding_id == "cue-near" && cue.asset_id == "near" && cue.gain == 0.25));
        assert!(cues
            .iter()
            .any(|cue| cue.binding_id == "cue-far" && cue.asset_id == "far" && cue.gain == 0.75));
    }

    #[test]
    fn verified_file_uses_button_edges_and_signed_axis_in_play() {
        use rot_scene::component_scene::{Geometry, ObjectNode};
        use rot_scene::input::{ActionFrame, ActionValue, ButtonState};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Assets/move.lua");
        std::fs::create_dir(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            r#"
            return {
                update = function(object, properties, dt, host)
                    object.translation[1] = object.translation[1] + 6 * host.axis("move") * dt
                    if host.button("fire").pressed then
                        object.rotation[2] = object.rotation[2] + 0.5235987756
                    end
                    return object
                end
            }
        "#,
        )
        .unwrap();
        let mut assets = AssetStore::open(dir.path()).unwrap();
        assets.import("mover", "Assets/move.lua").unwrap();
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("keys")).unwrap()).unwrap();
        scene.actions = serde_json::from_value(serde_json::json!({
            "move":{"kind":{"type":"axis1d","negative":["a"],"positive":["d"]}},
            "fire":{"kind":{"type":"button","keys":["space"]}}
        }))
        .unwrap();
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "cube".into(),
            name: "Cube".into(),
            parent: None,
            enabled: true,
            transform: Default::default(),
            components: vec![
                ComponentInstance {
                    id: "mesh".into(),
                    enabled: true,
                    kind: Component::MeshRenderer {
                        geometry: Geometry::Cube,
                        tint: [1.; 4],
                        material: None,
                        lod_levels: Vec::new(),
                        cross_fade: false,
                        shapes: Default::default(),
                        cast_shadows: Default::default(),
                        is_static: false,
                    },
                },
                ComponentInstance {
                    id: "script".into(),
                    enabled: true,
                    kind: Component::Script {
                        binding: BehaviorBinding {
                            target: BindingTarget::Object("cube".into()),
                            source_id: "mover".into(),
                            enabled: true,
                            properties: BTreeMap::new(),
                            commands: BTreeMap::new(),
                            state_defaults: BTreeMap::new(),
                        },
                        source_kind: Some(ScriptSourceKind::Asset),
                        movement: Default::default(),
                    },
                },
            ],
        });
        let resolved = resolved(&scene, Some(&assets), true, &ScriptPrefabs::default())
            .unwrap()
            .unwrap();
        let mut engine = rot_behavior::Engine::new(rot_behavior::Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&resolved, 0).unwrap();
        for (value, pressed) in [(1, true), (-1, false), (1, false)] {
            let frame = ActionFrame(
                [
                    (
                        "move".into(),
                        ActionValue::Axis1d {
                            value: f64::from(value),
                        },
                    ),
                    (
                        "fire".into(),
                        ActionValue::Button(ButtonState {
                            held: true,
                            pressed,
                            released: false,
                        }),
                    ),
                ]
                .into(),
            );
            engine.step_with_input(&mut runtime, &frame).unwrap();
        }
        let pose = &runtime.component_transforms().unwrap()[0];
        assert!((pose.translation[0] - 0.1).abs() < 0.000001);
        assert!((pose.rotation[1] - std::f32::consts::FRAC_PI_6).abs() < 0.000001);
        assert!(scene.sources.is_empty());
    }

    #[test]
    fn separately_baked_movement_modes_share_stable_diagnostic_provenance() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir(root.join("Assets")).unwrap();
        std::fs::write(root.join("Assets/drive.lua"), "return {}").unwrap();
        let mut assets = AssetStore::open(root).unwrap();
        assets.import("drive", "Assets/drive.lua").unwrap();
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        for (index, object) in scene.objects.iter_mut().take(2).enumerate() {
            object.components.push(ComponentInstance {
                id: format!("drive-{index}"),
                enabled: true,
                kind: Component::Script {
                    source_kind: Some(ScriptSourceKind::Asset),
                    movement: if index == 0 {
                        Default::default()
                    } else {
                        rot_scene::component_scene::ScriptMovement::KinematicSphere
                    },
                    binding: BehaviorBinding {
                        target: BindingTarget::Object(object.id.clone()),
                        source_id: "drive".into(),
                        enabled: true,
                        properties: Default::default(),
                        commands: Default::default(),
                        state_defaults: Default::default(),
                    },
                },
            });
        }
        let (baked, provenance) = resolved_for_play(&scene, Some(&assets)).unwrap();
        let baked = baked.unwrap();
        assert_eq!(provenance.len(), 3);
        assert_eq!(provenance["Assets/drive.lua"].asset_id, "drive");
        assert_eq!(baked.script_modules["Assets/drive.lua"].text, "return {}");
        for (key, source) in baked.script_files {
            let original = &provenance[&key];
            assert_eq!(original.asset_id, "drive");
            assert_eq!(original.asset_id, source.asset_id);
            assert_eq!(original.source, source.path);
            assert_eq!(
                original.accepted_hash,
                rot_behavior::source_hash(&source.text)
            );
        }

        let diagnostic_source = provenance.values().next().unwrap();
        assets.rename("drive", "Assets/drive renamed.lua").unwrap();
        let renamed = diagnostic_source.observe(Some(&assets));
        assert_eq!(renamed.current_source, Some("Assets/drive renamed.lua"));
        assert!(renamed.status == SourceStatus::Ready);
        std::fs::write(
            root.join("Assets/drive renamed.lua"),
            "return { other = true }",
        )
        .unwrap();
        assets.refresh("drive").unwrap();
        assert!(diagnostic_source.observe(Some(&assets)).status == SourceStatus::Changed);
        assert!(diagnostic_source.observe(None).status == SourceStatus::Unavailable);
    }

    #[test]
    fn resolved_script_never_heals_an_unrelated_dangling_embedded_binding() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Assets/spin.lua");
        std::fs::create_dir(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "return {}").unwrap();
        let mut assets = AssetStore::open(dir.path()).unwrap();
        assets.import("spin", "Assets/spin.lua").unwrap();
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let object = &mut scene.objects[0];
        for (id, source_id, source_kind) in [
            ("embedded", "file-lua-1", None),
            ("file", "spin", Some(ScriptSourceKind::Asset)),
        ] {
            object.components.push(ComponentInstance {
                id: id.into(),
                enabled: true,
                kind: Component::Script {
                    binding: BehaviorBinding {
                        target: BindingTarget::Object(object.id.clone()),
                        source_id: source_id.into(),
                        enabled: true,
                        properties: BTreeMap::new(),
                        commands: BTreeMap::new(),
                        state_defaults: BTreeMap::new(),
                    },
                    source_kind,
                    movement: Default::default(),
                },
            });
        }
        let original = scene.clone();
        let baked = resolved(&scene, Some(&assets), true, &ScriptPrefabs::default())
            .unwrap()
            .unwrap();
        assert!(baked.sources.is_empty());
        assert!(!baked.script_files.contains_key("file-lua-1"));
        assert!(baked.script_files.contains_key("file-lua-2"));
        assert!(matches!(
            &baked.objects[0].components[1].kind,
            Component::Script { binding, source_kind: None, .. }
                if binding.source_id == "file-lua-1"));
        assert_eq!(scene, original);
    }
}
