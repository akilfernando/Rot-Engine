//! Animation clips decoded for editor Play, kept between Play runs.
use std::collections::BTreeMap;
use std::sync::Arc;

/// Each clip's accepted payload and what it decoded to. A clip is decoded
/// again only when its payload changes.
#[derive(Default)]
pub(super) struct ClipCache {
    entries: BTreeMap<String, (Arc<Vec<u8>>, Arc<rot_scene::Clip>)>,
}

impl ClipCache {
    /// The catalog's clips, decoding only new or changed ones. A failure
    /// keeps the clips decoded before it.
    pub(super) fn decoded(
        &mut self,
        store: &rot_assets::AssetStore,
    ) -> Result<Arc<rot_behavior::Clips>, String> {
        let mut entries = BTreeMap::new();
        let mut clips = rot_behavior::Clips::new();
        for (id, payload) in store.clip_snapshots() {
            let clip = match self.entries.get(&id) {
                Some((kept, clip)) if Arc::ptr_eq(kept, &payload) || kept == &payload => {
                    clip.clone()
                }
                _ => Arc::new(
                    rot_scene::Clip::decode(&payload)
                        .map_err(|error| format!("animation clip {id}: {error}"))?,
                ),
            };
            clips.insert(id.clone(), clip.clone());
            entries.insert(id, (payload, clip));
        }
        self.entries = entries;
        Ok(Arc::new(clips))
    }
}

#[cfg(test)]
mod tests {
    use super::super::{RuntimeSource, RuntimeUi};
    use eframe::egui;
    use rot_assets::fixtures::{animated_glb, AnimatedFixture};
    use rot_scene::component_scene::{
        Component, ComponentInstance, ComponentScene, ComponentSession, ObjectNode,
    };
    use rot_scene::{AnimationBinding, Scene, Session, Transform};

    fn rig(end_x: f32) -> Vec<u8> {
        animated_glb(AnimatedFixture {
            clip_name: "Run",
            second_clip_name: Some("Wave"),
            end_x,
            ..Default::default()
        })
    }

    fn animated_scene(clip: &str) -> ComponentSession {
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("clips")).unwrap()).unwrap();
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "runner".into(),
            name: "Runner".into(),
            enabled: true,
            parent: None,
            transform: Transform::default(),
            components: vec![ComponentInstance {
                id: "runner-animator".into(),
                enabled: true,
                kind: Component::Animator {
                    binding: AnimationBinding {
                        clip: clip.to_owned(),
                        looping: true,
                        targets: [("Rig/Arm".to_owned(), "arm".to_owned())].into(),
                    },
                    start_playback: Default::default(),
                    playback_speed: 1.0,
                    state_machine: None,
                    root_motion: None,
                },
            }],
        });
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "arm".into(),
            name: "Arm".into(),
            enabled: true,
            parent: Some("runner".into()),
            transform: Transform::default(),
            components: Vec::new(),
        });
        ComponentSession::new(scene).unwrap()
    }

    /// Decodes on this thread while `reset` runs.
    fn decodes(reset: impl FnOnce()) -> u64 {
        let before = rot_scene::Clip::decodes_on_this_thread();
        reset();
        rot_scene::Clip::decodes_on_this_thread() - before
    }

    #[test]
    fn play_decodes_each_clip_once_and_again_only_when_its_asset_changes() {
        let temporary = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
        std::fs::create_dir_all(&temporary).unwrap();
        let project = tempfile::Builder::new()
            .prefix("play-clip-cache-")
            .tempdir_in(temporary.canonicalize().unwrap())
            .unwrap();
        std::fs::write(project.path().join("Rig.glb"), rig(2.0)).unwrap();
        std::fs::write(project.path().join("Prop.glb"), rig(3.0)).unwrap();
        let mut assets = rot_assets::AssetStore::open(project.path()).unwrap();
        assets.import_glb_at(0, "rig", "Rig.glb").unwrap();
        assets.import_glb_at(1, "prop", "Prop.glb").unwrap();
        let clips = assets.clip_snapshots();
        assert_eq!(clips.len(), 4);
        let session = animated_scene(clips.keys().next().unwrap());

        let ctx = egui::Context::default();
        let mut runtime = RuntimeUi::default();
        let play = |runtime: &mut RuntimeUi, assets: &rot_assets::AssetStore, run: u64| {
            decodes(|| {
                runtime
                    .reset_source(
                        &ctx,
                        RuntimeSource::Components(&session, None, &Default::default()),
                        run,
                        Some(assets),
                    )
                    .unwrap();
            })
        };
        assert_eq!(play(&mut runtime, &assets, 1), 4, "the first Play");
        assert_eq!(play(&mut runtime, &assets, 2), 0, "Play again");
        assert_eq!(play(&mut runtime, &assets, 3), 0, "and again");

        // Refresh the same file: the clips are equal, nothing is decoded.
        assets.refresh_glb_at(assets.revision(), "rig").unwrap();
        assert_eq!(play(&mut runtime, &assets, 4), 0, "same bytes");

        // Change the rig's translation key, which both its clips use: only
        // the rig's two clips are decoded again, not the prop's.
        std::fs::write(project.path().join("Rig.glb"), rig(5.0)).unwrap();
        assets.refresh_glb_at(assets.revision(), "rig").unwrap();
        assert_eq!(play(&mut runtime, &assets, 5), 2, "the changed clips");
        assert_eq!(play(&mut runtime, &assets, 6), 0);
    }
}
