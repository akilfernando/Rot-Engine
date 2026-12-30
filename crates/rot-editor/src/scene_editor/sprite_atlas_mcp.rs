//! The AI tools for Sprite Atlas files: list files, read how one packed,
//! create one, and replace one's values in shared Undo.
use super::{atlas_name, project_directory, reason_text, ComponentWorkspace, Report};
use rot_assets::{SpriteAtlas, SPRITE_ATLAS_EXTENSION};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub(in crate::scene_editor) const INSPECT: &str = "project_sprite_atlas_inspect";
pub(in crate::scene_editor) const CREATE: &str = "project_sprite_atlas_create";
pub(in crate::scene_editor) const EDIT: &str = "project_sprite_atlas_edit";

pub(in crate::scene_editor) fn supported(op: &str) -> bool {
    matches!(op, INSPECT | CREATE | EDIT)
}

type Failure = (String, String);

fn fail(code: &str, message: impl Into<String>) -> Failure {
    (code.to_owned(), message.into())
}

fn invalid() -> Failure {
    fail("invalid_arguments", "Check the Sprite Atlas fields.")
}

fn not_found() -> Failure {
    fail(
        "sprite_atlas_not_found",
        "No Sprite Atlas file has that ID.",
    )
}

fn atlas_argument(value: &Value) -> Result<SpriteAtlas, Failure> {
    let atlas: SpriteAtlas = serde_json::from_value(value.clone())
        .map_err(|error| fail("invalid_arguments", error.to_string()))?;
    atlas
        .validate()
        .map_err(|error| fail("invalid_arguments", error.to_string()))?;
    Ok(atlas)
}

fn new_id(source: &str) -> String {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let digest = format!("{:x}", Sha256::digest(format!("{stamp}/{source}")));
    format!("atlas-{}", &digest[..32])
}

fn report_json(report: &Report) -> Value {
    let pages: Vec<Value> = (report.pages.iter())
        .map(|page| {
            json!({
                "width": page.texture.width,
                "height": page.texture.height,
                "fill": page.fill(),
                "textures": page.sprites.keys().collect::<Vec<_>>(),
            })
        })
        .collect();
    let left_out: serde_json::Map<_, _> = (report.left_out.iter())
        .map(|(id, reason)| (id.clone(), json!(reason_text(reason))))
        .collect();
    json!({"pages": pages, "left_out": left_out, "error": report.error})
}

impl ComponentWorkspace {
    pub(in crate::scene_editor) fn sprite_atlas_command(
        &mut self,
        token: &str,
        op: &str,
        args: &Value,
    ) -> Result<Value, Failure> {
        let map = args.as_object().ok_or_else(invalid)?;
        if op == INSPECT {
            return self.inspect_sprite_atlases(token, map.get("atlas_id"));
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
        if op == CREATE {
            return self.create_sprite_atlas(args);
        }
        let id = args["atlas_id"].as_str().ok_or_else(invalid)?;
        let file = self.sprite_atlases.files.get(id).ok_or_else(not_found)?;
        if args["expected_digest"].as_str() != Some(file.hash.as_str()) {
            return Err(fail(
                "stale_sprite_atlas",
                "The Sprite Atlas file changed. Inspect it again.",
            ));
        }
        let atlas = atlas_argument(&args["atlas"])?;
        self.write_sprite_atlas(id, &atlas)
            .map_err(|error| fail("write_failed", error))?;
        let file = &self.sprite_atlases.files[id];
        Ok(json!({
            "atlas_id": id,
            "path": file.source,
            "digest": file.hash,
            "revision": self.session.revision().to_string(),
        }))
    }

    fn inspect_sprite_atlases(&self, token: &str, id: Option<&Value>) -> Result<Value, Failure> {
        let guards = json!({
            "session_token": token,
            "revision": self.session.revision().to_string(),
        });
        let atlases = &self.sprite_atlases;
        let Some(id) = id else {
            let files: Vec<Value> = (atlases.files.values())
                .map(|file| {
                    let atlas = SpriteAtlas::read_json(&file.bytes).ok();
                    json!({
                        "atlas_id": file.id,
                        "name": atlas_name(&file.source),
                        "path": file.source,
                        "digest": file.hash,
                        "readable": atlas.is_some(),
                        "atlas": atlas,
                        "pages": atlases.report(&file.source).map(|report| report.pages.len()),
                    })
                })
                .collect();
            return Ok(json!({"guards": guards, "packing": atlases.busy(), "atlases": files}));
        };
        let id = id.as_str().ok_or_else(invalid)?;
        let file = atlases.files.get(id).ok_or_else(not_found)?;
        let atlas = SpriteAtlas::read_json(&file.bytes)
            .map_err(|error| fail("sprite_atlas_unreadable", error.to_string()))?;
        Ok(json!({
            "guards": guards,
            "atlas_id": file.id,
            "path": file.source,
            "digest": file.hash,
            "atlas": atlas,
            "packing": atlases.busy(),
            "packed": atlases.report(&file.source).map(report_json),
        }))
    }

    /// Write a new Sprite Atlas file and its sidecar ID. Like Create →
    /// Sprite Atlas in Assets, a new file is not an Undo step.
    fn create_sprite_atlas(&mut self, args: &Value) -> Result<Value, Failure> {
        let name = args["name"].as_str().ok_or_else(invalid)?.trim();
        let name = name.strip_suffix(SPRITE_ATLAS_EXTENSION).unwrap_or(name);
        if name.is_empty()
            || name.len() > 120
            || name.starts_with('.')
            || name.contains(['/', '\\'])
            || name.chars().any(char::is_control)
        {
            return Err(fail(
                "invalid_arguments",
                "Use a file name up to 120 bytes without slashes.",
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
        let atlas = match args.get("atlas") {
            Some(value) => atlas_argument(value)?,
            None => SpriteAtlas::default(),
        };
        let source = format!("{folder}/{name}{SPRITE_ATLAS_EXTENSION}");
        let root = project_directory(&self.path).to_path_buf();
        if root.join(&source).exists()
            || root.join(format!("{source}.rotmeta")).exists()
            || self
                .sprite_atlases
                .files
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
        let id = new_id(&source);
        let bytes: Arc<[u8]> = atlas.to_json().into_bytes().into();
        rot_assets::publish_project_sprite_atlas(&root, &source, &id, None, Some(&bytes))
            .map_err(|error| fail("write_failed", error.to_string()))?;
        self.accept_sprite_atlas_bytes(id.clone(), source.clone(), bytes);
        Ok(json!({
            "atlas_id": id,
            "path": source,
            "digest": self.sprite_atlases
                .files[&id].hash,
        }))
    }
}
