//! The AI tools for Physics Material files: list and read files, create
//! one, and replace one's values in shared Undo. An edit during Play
//! reaches the running session at once, as an Inspector edit does.
use super::{physics_material_name, project_directory, ComponentWorkspace};
use rot_scene::component_scene::Component;
use rot_scene::physics_material::{PhysicsMaterial, PHYSICS_MATERIAL_EXTENSION};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub(in crate::scene_editor) const INSPECT: &str = "project_physics_material_inspect";
pub(in crate::scene_editor) const CREATE: &str = "project_physics_material_create";
pub(in crate::scene_editor) const EDIT: &str = "project_physics_material_edit";

pub(in crate::scene_editor) fn supported(op: &str) -> bool {
    matches!(op, INSPECT | CREATE | EDIT)
}

type Failure = (String, String);

fn fail(code: &str, message: impl Into<String>) -> Failure {
    (code.to_owned(), message.into())
}

fn invalid() -> Failure {
    fail("invalid_arguments", "Check the Physics Material fields.")
}

fn not_found() -> Failure {
    fail(
        "physics_material_not_found",
        "No Physics Material file has that ID.",
    )
}

fn material_argument(value: &Value) -> Result<PhysicsMaterial, Failure> {
    let material: PhysicsMaterial = serde_json::from_value(value.clone())
        .map_err(|error| fail("invalid_arguments", error.to_string()))?;
    material
        .validate()
        .map_err(|error| fail("invalid_arguments", error.to_string()))?;
    Ok(material)
}

fn new_id(source: &str) -> String {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let digest = format!("{:x}", Sha256::digest(format!("{stamp}/{source}")));
    format!("physmat-{}", &digest[..32])
}

impl ComponentWorkspace {
    pub(in crate::scene_editor) fn physics_material_command(
        &mut self,
        token: &str,
        op: &str,
        args: &Value,
    ) -> Result<Value, Failure> {
        let map = args.as_object().ok_or_else(invalid)?;
        if op == INSPECT {
            return self.inspect_physics_materials(token, map.get("material_id"));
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
            return self.create_physics_material(args);
        }
        let id = args["material_id"].as_str().ok_or_else(invalid)?;
        let file = self.physics_material_files.get(id).ok_or_else(not_found)?;
        if args["expected_digest"].as_str() != Some(file.hash.as_str()) {
            return Err(fail(
                "stale_physics_material",
                "The Physics Material file changed. Inspect it again.",
            ));
        }
        let material = material_argument(&args["material"])?;
        let play_updated = self
            .write_physics_material(id, &material)
            .map_err(|error| fail("write_failed", error))?;
        let file = &self.physics_material_files[id];
        Ok(json!({
            "material_id": id,
            "path": file.source,
            "digest": file.hash,
            "revision": self.session.revision().to_string(),
            "play_updated": play_updated,
        }))
    }

    /// Colliders in the open scene that name `id`, as object IDs.
    fn physics_material_users(&self, id: &str) -> Vec<String> {
        self.session
            .scene()
            .objects
            .iter()
            .filter(|object| {
                object.components.iter().any(|component| {
                    matches!(&component.kind, Component::Collider { material: Some(m), .. } if m == id)
                })
            })
            .map(|object| object.id.clone())
            .collect()
    }

    fn inspect_physics_materials(&self, token: &str, id: Option<&Value>) -> Result<Value, Failure> {
        let guards = json!({
            "session_token": token,
            "revision": self.session.revision().to_string(),
        });
        let Some(id) = id else {
            let files: Vec<Value> = self
                .physics_material_files
                .values()
                .map(|file| {
                    let material = PhysicsMaterial::read_json(&file.bytes).ok();
                    json!({
                        "material_id": file.id,
                        "name": physics_material_name(&file.source),
                        "path": file.source,
                        "digest": file.hash,
                        "readable": material.is_some(),
                        "material": material,
                    })
                })
                .collect();
            return Ok(json!({"guards": guards, "physics_materials": files}));
        };
        let id = id.as_str().ok_or_else(invalid)?;
        let file = self.physics_material_files.get(id).ok_or_else(not_found)?;
        let material = PhysicsMaterial::read_json(&file.bytes)
            .map_err(|error| fail("physics_material_unreadable", error.to_string()))?;
        let surface = material.surface();
        Ok(json!({
            "guards": guards,
            "material_id": file.id,
            "path": file.source,
            "digest": file.hash,
            "material": material,
            "effective": {
                "friction_combine": surface.friction_combine.as_str(),
                "bounce_combine": surface.bounce_combine.as_str(),
            },
            "scene_objects": self.physics_material_users(id),
        }))
    }

    /// Write a new Physics Material file and its sidecar ID. Like Create →
    /// Physics Material in Assets, a new file is not an Undo step.
    fn create_physics_material(&mut self, args: &Value) -> Result<Value, Failure> {
        let name = args["name"].as_str().ok_or_else(invalid)?.trim();
        let name = name
            .strip_suffix(PHYSICS_MATERIAL_EXTENSION)
            .unwrap_or(name);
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
        let material = match args.get("material") {
            Some(value) => material_argument(value)?,
            None => PhysicsMaterial::default(),
        };
        let source = format!("{folder}/{name}{PHYSICS_MATERIAL_EXTENSION}");
        let root = project_directory(&self.path).to_path_buf();
        if root.join(&source).exists()
            || root.join(format!("{source}.rotmeta")).exists()
            || self
                .physics_material_files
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
        let bytes: Arc<[u8]> = material.to_json().into_bytes().into();
        rot_assets::publish_project_physics_material(&root, &source, &id, None, Some(&bytes))
            .map_err(|error| fail("write_failed", error.to_string()))?;
        self.accept_physics_material_bytes(id.clone(), source.clone(), bytes);
        Ok(json!({
            "material_id": id,
            "path": source,
            "digest": self.physics_material_files[&id].hash,
        }))
    }
}
