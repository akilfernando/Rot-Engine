//! Animation Clip files for AI apps: list and read clips, create one, and
//! replace one's keys as a shared Undo step.
use super::component_animation_player::clip_name;
use super::{project_directory, ComponentWorkspace};
use rot_scene::animation_clip::{AnimationClip, CLIP_EXTENSION};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

pub(in crate::scene_editor) const INSPECT: &str = "project_animation_clip_inspect";
pub(in crate::scene_editor) const CREATE: &str = "project_animation_clip_create";
pub(in crate::scene_editor) const EDIT: &str = "project_animation_clip_edit";

pub(in crate::scene_editor) fn supported(op: &str) -> bool {
    matches!(op, INSPECT | CREATE | EDIT)
}

type Failure = (String, String);

fn fail(code: &str, message: impl Into<String>) -> Failure {
    (code.into(), message.into())
}

fn invalid() -> Failure {
    fail("invalid_arguments", "Check the Animation Clip arguments.")
}

/// A clip read from JSON arguments, checked as a file would be.
fn clip_argument(value: &Value) -> Result<AnimationClip, Failure> {
    let bytes = serde_json::to_vec(value).map_err(|_| invalid())?;
    let clip = AnimationClip::read_json(&bytes)
        .map_err(|error| fail("invalid_arguments", error.to_string()))?;
    clip.validate()
        .map_err(|error| fail("invalid_arguments", error.to_string()))?;
    Ok(clip)
}

impl ComponentWorkspace {
    pub(in crate::scene_editor) fn animation_clip_command(
        &mut self,
        token: &str,
        op: &str,
        args: &Value,
    ) -> Result<Value, Failure> {
        let map = args.as_object().ok_or_else(invalid)?;
        if op == INSPECT {
            return self.inspect_animation_clips(token, map.get("clip_id"));
        }
        if args["expected_session_token"].as_str() != Some(token) {
            return Err(fail("stale_session", "Inspect the open document again."));
        }
        if args["expected_revision"].as_str() != Some(&self.session.revision().to_string()) {
            return Err(fail(
                "stale_revision",
                "Inspect the current revision again.",
            ));
        }
        if self.runtime.in_play_mode() {
            return Err(fail("play_active", "Stop Play before editing a clip."));
        }
        if op == CREATE {
            return self.create_animation_clip_file(args);
        }
        let id = args["clip_id"].as_str().ok_or_else(invalid)?;
        let file = self
            .animation_clip_files
            .get(id)
            .ok_or_else(|| fail("clip_not_found", "No readable Animation Clip has that ID."))?;
        if args["expected_digest"].as_str() != Some(file.hash.as_str()) {
            return Err(fail(
                "stale_clip",
                "The clip file changed. Inspect it again.",
            ));
        }
        let clip = clip_argument(&args["clip"])?;
        self.edit_animation_clip(id, &clip)
            .map_err(|error| fail("invalid_arguments", error.to_string()))?;
        let file = &self.animation_clip_files[id];
        Ok(json!({
            "clip_id": id,
            "path": file.source,
            "digest": file.hash,
            "revision": self.session.revision().to_string(),
        }))
    }

    fn inspect_animation_clips(
        &self,
        token: &str,
        clip_id: Option<&Value>,
    ) -> Result<Value, Failure> {
        let guards = json!({
            "session_token": token,
            "revision": self.session.revision().to_string(),
        });
        let Some(id) = clip_id else {
            let clips: Vec<Value> = self
                .animation_clip_files
                .values()
                .map(|file| {
                    let clip = AnimationClip::read_json(&file.bytes).unwrap_or_default();
                    json!({
                        "clip_id": file.id,
                        "name": clip_name(&file.source),
                        "path": file.source,
                        "digest": file.hash,
                        "duration": clip.duration,
                        "keys": clip.keys.len(),
                        "property_tracks": clip.property_tracks.len(),
                        "events": clip.events.len(),
                    })
                })
                .collect();
            return Ok(json!({"guards": guards, "clips": clips}));
        };
        let id = id.as_str().ok_or_else(invalid)?;
        let file = self
            .animation_clip_files
            .get(id)
            .ok_or_else(|| fail("clip_not_found", "No readable Animation Clip has that ID."))?;
        let clip: Value = serde_json::from_slice(&file.bytes).map_err(|_| invalid())?;
        Ok(json!({
            "guards": guards,
            "clip_id": file.id,
            "path": file.source,
            "digest": file.hash,
            "clip": clip,
        }))
    }

    /// Write a new clip file and its sidecar ID. Like Create → Animation
    /// Clip, a new file is not an Undo step.
    fn create_animation_clip_file(&mut self, args: &Value) -> Result<Value, Failure> {
        let name = args["name"].as_str().ok_or_else(invalid)?.trim();
        let name = name.strip_suffix(CLIP_EXTENSION).unwrap_or(name);
        if name.is_empty()
            || name.len() > 120
            || name.starts_with('.')
            || name.contains(['/', '\\'])
            || name.chars().any(char::is_control)
        {
            return Err(fail(
                "invalid_arguments",
                "Use a clip name up to 120 bytes without slashes.",
            ));
        }
        let folder = args["folder"].as_str().unwrap_or("Assets");
        if folder != "Assets" && !folder.starts_with("Assets/")
            || folder
                .split('/')
                .any(|part| part.is_empty() || part.starts_with('.'))
        {
            return Err(fail("invalid_arguments", "Choose a folder inside Assets."));
        }
        let clip = match args.get("clip") {
            Some(value) => clip_argument(value)?,
            None => AnimationClip::default(),
        };
        let source = format!("{folder}/{name}{CLIP_EXTENSION}");
        let root = project_directory(&self.path);
        if root.join(&source).exists()
            || self
                .animation_clip_files
                .values()
                .any(|file| file.source == source)
        {
            return Err(fail(
                "invalid_arguments",
                format!("{source} already exists."),
            ));
        }
        std::fs::create_dir_all(root.join(folder))
            .map_err(|error| fail("write_failed", error.to_string()))?;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let digest = format!("{:x}", Sha256::digest(format!("{stamp}/{source}")));
        let id = format!("clip-{}", &digest[..32]);
        let bytes = clip.to_json().into_bytes();
        rot_assets::publish_project_animation_clip(&root, &source, &id, None, Some(&bytes))
            .map_err(|error| fail("write_failed", error.to_string()))?;
        self.accept_animation_clip_bytes(id.clone(), source.clone(), bytes.into());
        #[cfg(any(target_os = "linux", windows))]
        if let Some(Err(error)) = self.asset_watcher.as_ref().map(|worker| worker.refresh()) {
            self.asset_import_error = Some(error);
        }
        Ok(json!({
            "clip_id": id,
            "path": source,
            "digest": self.animation_clip_files[&id].hash,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::super::ComponentWorkspace;
    use super::*;
    use rot_scene::component_scene::{Component, ComponentScene, ComponentSession};
    use rot_scene::{Scene, Session};

    fn call(editor: &mut ComponentWorkspace, op: &str, args: Value) -> Value {
        editor.ai_command("session", op, &args)
    }

    #[test]
    fn an_ai_app_creates_edits_and_inspects_a_clip_and_adds_a_player() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir(root.join("Assets")).unwrap();
        let path = root.join("scene.scene.json");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.objects.truncate(1);
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let object = editor.session.scene().objects[0].id.clone();

        let listed = call(&mut editor, INSPECT, json!({}));
        assert_eq!(listed["ok"], true, "{listed}");
        assert_eq!(listed["result"]["clips"], json!([]));
        let guards = listed["result"]["guards"].clone();
        let guarded = |mut args: Value, guards: &Value| {
            args["expected_session_token"] = guards["session_token"].clone();
            args["expected_revision"] = guards["revision"].clone();
            args
        };

        let bob = json!({"duration": 2.0, "keys": [
            {"time": 0.0}, {"time": 1.0, "translation": [0.0, 1.0, 0.0]}]});
        let created = call(
            &mut editor,
            CREATE,
            guarded(
                json!({"name": "Bob", "folder": "Assets/Motion", "clip": bob}),
                &guards,
            ),
        );
        assert_eq!(created["ok"], true, "{created}");
        let id = created["result"]["clip_id"].as_str().unwrap().to_owned();
        assert_eq!(created["result"]["path"], "Assets/Motion/Bob.anim.json");
        assert!(root.join("Assets/Motion/Bob.anim.json.rotmeta").is_file());
        let again = call(
            &mut editor,
            CREATE,
            guarded(json!({"name": "Bob", "folder": "Assets/Motion"}), &guards),
        );
        assert_eq!(again["ok"], false, "the name is taken");
        let bad = call(
            &mut editor,
            CREATE,
            guarded(
                json!({"name": "Bad", "clip": {"keys": [{"time": 0.0, "scale": [0, 0, 0]}]}}),
                &guards,
            ),
        );
        assert_eq!(bad["error"]["code"], "invalid_arguments", "{bad}");

        let read = call(&mut editor, INSPECT, json!({"clip_id": id}));
        assert_eq!(read["result"]["clip"]["keys"][1]["translation"][1], 1.0);
        let digest = read["result"]["digest"].clone();
        let mut higher = read["result"]["clip"].clone();
        higher["keys"][1]["translation"][1] = json!(2.5);
        let edited = call(
            &mut editor,
            EDIT,
            guarded(
                json!({"clip_id": id, "expected_digest": digest, "clip": higher}),
                &guards,
            ),
        );
        assert_eq!(edited["ok"], true, "{edited}");
        let on_disk = std::fs::read(root.join("Assets/Motion/Bob.anim.json")).unwrap();
        assert_eq!(
            AnimationClip::read_json(&on_disk).unwrap().keys[1].translation[1],
            2.5
        );
        // The old digest is stale now, and so is the old revision.
        let stale = call(
            &mut editor,
            EDIT,
            guarded(
                json!({"clip_id": id, "expected_digest": digest, "clip": higher}),
                &guards,
            ),
        );
        assert_eq!(stale["ok"], false);
        // Undo restores the file.
        assert_eq!(editor.session.history_position(), (1, 1));
        editor.command(crate::workspace::Action::Undo);
        let restored = std::fs::read(root.join("Assets/Motion/Bob.anim.json")).unwrap();
        assert_eq!(
            AnimationClip::read_json(&restored).unwrap().keys[1].translation[1],
            1.0
        );

        // The player goes on through the shared component command.
        let guards = call(&mut editor, INSPECT, json!({}))["result"]["guards"].clone();
        let added = call(
            &mut editor,
            "scene_components_edit",
            guarded(
                json!({"edits": [{"operation": "add", "object_id": object,
                    "component": {"id": "bob-player", "enabled": true,
                        "type": "animation_player", "clip": id, "speed": 2.0}}]}),
                &guards,
            ),
        );
        assert_eq!(added["ok"], true, "{added}");
        let player = editor.session.scene().objects[0]
            .components
            .iter()
            .find(|component| component.id == "bob-player")
            .unwrap();
        let Component::AnimationPlayer(player) = &player.kind else {
            panic!("an Animation Player");
        };
        assert_eq!((player.clip.as_str(), player.speed), (id.as_str(), 2.0));
        assert!(player.play_on_start && player.looping);
    }
}
