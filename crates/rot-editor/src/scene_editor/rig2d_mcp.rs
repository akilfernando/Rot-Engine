//! The AI tools for 2D rigs: read a sprite's rig, and make or change it with
//! its bones in shared Undo.
use super::draft::{Draft, Picture};
use super::{skin_of, sprite_of, ComponentWorkspace, Write};
use rot_assets::rig2d::{Rig2d, RigBone, RigSettings};
use rot_scene::sprite_rig::{self, RigBefore};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub(in crate::scene_editor) const INSPECT: &str = "sprite_rig_inspect";
pub(in crate::scene_editor) const EDIT: &str = "sprite_rig_edit";

pub(in crate::scene_editor) fn supported(op: &str) -> bool {
    matches!(op, INSPECT | EDIT)
}

type Failure = (String, String);

fn fail(code: &str, message: impl Into<String>) -> Failure {
    (code.to_owned(), message.into())
}

fn refused(message: impl Into<String>) -> Failure {
    fail("invalid_arguments", message)
}

struct Held {
    id: String,
    source: String,
    rig: Rig2d,
    bytes: Vec<u8>,
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

impl ComponentWorkspace {
    pub(in crate::scene_editor) fn sprite_rig_command(
        &mut self,
        token: &str,
        op: &str,
        args: &Value,
    ) -> Result<Value, Failure> {
        let owner = (args["object_id"].as_str())
            .ok_or_else(|| refused("Name the object_id of a Sprite Renderer."))?
            .to_owned();
        if op == INSPECT {
            return self.inspect_sprite_rig(token, &owner);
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
        self.edit_sprite_rig(&owner, args)
    }

    /// The rig of the sprite on `owner`, read from its file.
    fn held_rig(&self, owner: &str) -> Result<Option<Held>, Failure> {
        let object = self
            .rig_owner(owner)
            .map_err(|error| fail("object_not_found", error))?;
        let sprite =
            sprite_of(object).ok_or_else(|| refused("The object has no Sprite Renderer."))?;
        let Some(id) = sprite.rig.as_deref() else {
            return Ok(None);
        };
        let assets = self.assets.as_ref();
        let info = (assets.and_then(|assets| assets.asset_info(id)))
            .ok_or_else(|| fail("rig_unavailable", format!("Rig {id} is not loaded.")))?;
        let root = super::project_directory(&self.path);
        let (rig, bytes) = rot_assets::read_project_rig2d(root, &info.source)
            .map_err(|error| fail("rig_unreadable", error.to_string()))?;
        Ok(Some(Held {
            id: id.to_owned(),
            source: info.source.clone(),
            rig,
            bytes,
        }))
    }

    fn picture_of(&self, owner: &str) -> Result<Picture, Failure> {
        let sprite = self.rig_owner(owner).ok().and_then(sprite_of);
        let texture = sprite.and_then(|sprite| {
            let texture = self.assets.as_ref()?.texture(sprite.texture.as_deref()?)?;
            Some((sprite, texture))
        });
        let (sprite, texture) = texture.ok_or_else(|| {
            fail(
                "texture_unavailable",
                "The sprite needs a Texture that has loaded.",
            )
        })?;
        Picture::of(sprite, texture).map_err(|error| fail("texture_unavailable", error))
    }

    fn inspect_sprite_rig(&self, token: &str, owner: &str) -> Result<Value, Failure> {
        let held = self.held_rig(owner)?;
        let object = self.rig_owner(owner).expect("found above");
        let sprite = sprite_of(object).expect("found above");
        let skin = skin_of(object);
        let picture = self.picture_of(owner).ok();
        Ok(json!({
            "guards": {
                "session_token": token,
                "revision": self.session.revision().to_string(),
            },
            "object_id": owner,
            "frame_size": picture.map(|picture| picture.size()),
            "rig": held.as_ref().map(|held| json!({
                "asset_id": held.id,
                "path": held.source,
                "digest": digest(&held.bytes),
                "size": [held.rig.rect[2], held.rig.rect[3]],
                "settings": held.rig.settings,
                "bones": held.rig.bones,
                "points": held.rig.points.len(),
                "triangles": held.rig.triangles.len(),
            })),
            "bone_objects": skin.map(|(joints, _)| joints),
            "bones_fit": held.as_ref().zip(skin).map(|(held, (_, binds))| {
                sprite_rig::matches_rig(sprite, &held.rig, binds)
            }),
        }))
    }

    /// Make the sprite's rig, or change it: `bones` replaces the bones,
    /// `settings` makes the mesh again. Weights are worked out from the
    /// bones unless neither changed.
    fn edit_sprite_rig(&mut self, owner: &str, args: &Value) -> Result<Value, Failure> {
        let held = self.held_rig(owner)?;
        match (&held, args.get("expected_digest").and_then(Value::as_str)) {
            (Some(held), found) if found != Some(digest(&held.bytes).as_str()) => {
                return Err(fail(
                    "stale_rig",
                    "Inspect the rig again: expected_digest is not its file's.",
                ));
            }
            _ => {}
        }
        let bones: Option<Vec<RigBone>> = (args.get("bones"))
            .map(|value| serde_json::from_value(value.clone()))
            .transpose()
            .map_err(|error| refused(format!("bones: {error}")))?;
        let settings: Option<RigSettings> = (args.get("settings"))
            .map(|value| serde_json::from_value(value.clone()))
            .transpose()
            .map_err(|error| refused(format!("settings: {error}")))?;
        let create_bones = args["create_bones"].as_bool().unwrap_or(true);
        let mut rig = match &held {
            Some(held) => held.rig.clone(),
            None => {
                let picture = self.picture_of(owner)?;
                let draft = Draft::open(picture, None).map_err(refused)?;
                draft.rig().clone()
            }
        };
        if let Some(settings) = settings {
            let picture = self.picture_of(owner)?;
            let mut draft = Draft::open(picture, Some(rig)).map_err(refused)?;
            draft.make_mesh(settings).map_err(refused)?;
            rig = draft.rig().clone();
        }
        let old = held.as_ref().map(|held| &held.rig);
        if let Some(bones) = bones {
            rig.bones = bones;
            // Checked before weights are worked out from them.
            rig.weights = match rig.bones.is_empty() {
                true => vec![Vec::new(); rig.points.len()],
                false => vec![vec![(0, 1.0)]; rig.points.len()],
            };
            rig.validate().map_err(|error| refused(error.to_string()))?;
            rig.set_weights();
        }
        // A bone keeps its object while it keeps its name.
        let was: Vec<Option<usize>> = (rig.bones.iter())
            .map(|bone| old.and_then(|old| old.bone_index(&bone.name)))
            .collect();
        let (asset, source) = match &held {
            Some(held) => (held.id.clone(), held.source.clone()),
            None => self
                .new_rig_file(owner)
                .map_err(|error| fail("write_failed", error))?,
        };
        let create_bones = create_bones && !rig.bones.is_empty();
        self.write_rig2d(Write {
            owner,
            asset: &asset,
            source: &source,
            before: held.as_ref().map(|held| Arc::from(held.bytes.as_slice())),
            was: old.map(|rig| RigBefore { rig, was: &was }),
            rig: &rig,
            create_bones,
        })
        .map_err(|error| fail("write_failed", error))?;
        let object = (self.rig_owner(owner)).map_err(|error| fail("write_failed", error))?;
        Ok(json!({
            "asset_id": asset,
            "path": source,
            "digest": digest(rig.to_json().as_bytes()),
            "points": rig.points.len(),
            "triangles": rig.triangles.len(),
            "bone_objects": skin_of(object).map(|(joints, _)| joints),
            "revision": self.session.revision().to_string(),
        }))
    }
}
