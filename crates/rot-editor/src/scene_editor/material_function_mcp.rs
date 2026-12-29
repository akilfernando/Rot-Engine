//! The AI tools for Material Function files: list and read files, create
//! one, and replace one's content with the scene materials that place it,
//! in shared Undo.
use super::{function_file_name, project_directory, ComponentWorkspace};
use rot_scene::{MaterialFunction, MATERIAL_FUNCTION_EXTENSION};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub(in crate::scene_editor) const INSPECT: &str = "project_material_function_inspect";
pub(in crate::scene_editor) const CREATE: &str = "project_material_function_create";
pub(in crate::scene_editor) const EDIT: &str = "project_material_function_edit";

pub(in crate::scene_editor) fn supported(op: &str) -> bool {
    matches!(op, INSPECT | CREATE | EDIT)
}

type Failure = (String, String);

fn fail(code: &str, message: impl Into<String>) -> Failure {
    (code.to_owned(), message.into())
}

fn invalid() -> Failure {
    fail("invalid_arguments", "Check the Material Function fields.")
}

fn not_found() -> Failure {
    fail(
        "function_not_found",
        "No Material Function file has that ID.",
    )
}

/// The wire content: inputs, nodes and output, checked as a whole. Each
/// Function node it holds takes its file from `library`; `own` is the file
/// being edited, which it may not reach.
fn function_argument(
    value: &Value,
    library: &rot_scene::MaterialFunctionLibrary,
    own: Option<&str>,
) -> Result<MaterialFunction, Failure> {
    let mut function: MaterialFunction = serde_json::from_value(value.clone())
        .map_err(|error| fail("invalid_arguments", error.to_string()))?;
    function
        .link(library, own)
        .and_then(|()| function.validate())
        .map_err(|error| fail("invalid_function", error.to_string()))?;
    Ok(function)
}

fn new_id(source: &str) -> String {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let digest = format!("{:x}", Sha256::digest(format!("{stamp}/{source}")));
    format!("matfn-{}", &digest[..32])
}

impl ComponentWorkspace {
    pub(in crate::scene_editor) fn material_function_command(
        &mut self,
        token: &str,
        op: &str,
        args: &Value,
    ) -> Result<Value, Failure> {
        let map = args.as_object().ok_or_else(invalid)?;
        if op == INSPECT {
            return self.inspect_material_functions(token, map.get("function_id"));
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
            return Err(fail(
                "play_active",
                "Stop Play before editing a Material Function file.",
            ));
        }
        if op == CREATE {
            return self.create_material_function(args);
        }
        let id = args["function_id"].as_str().ok_or_else(invalid)?;
        let file = self.material_function_files.get(id).ok_or_else(not_found)?;
        if args["expected_digest"].as_str() != Some(file.hash.as_str()) {
            return Err(fail(
                "stale_function",
                "The Material Function file changed. Inspect it again.",
            ));
        }
        let before = file.bytes.clone();
        let body = function_argument(&args["function"], &self.material_functions, Some(id))?;
        let written = self
            .write_material_function(id, &before, body, None)
            .map_err(|error| fail("invalid_function", error))?;
        let file = &self.material_function_files[id];
        Ok(json!({
            "function_id": id,
            "path": file.source,
            "digest": written.digest,
            "revision": self.session.revision().to_string(),
        }))
    }

    fn inspect_material_functions(
        &self,
        token: &str,
        id: Option<&Value>,
    ) -> Result<Value, Failure> {
        let guards = json!({
            "session_token": token,
            "revision": self.session.revision().to_string(),
        });
        let Some(id) = id else {
            let files: Vec<Value> = self
                .material_function_files
                .values()
                .map(|file| {
                    let loaded = self.material_functions.get(&file.id);
                    json!({
                        "function_id": file.id,
                        "name": function_file_name(&file.source),
                        "path": file.source,
                        "digest": file.hash,
                        "readable": loaded.is_some(),
                        "inputs": loaded.map(|loaded| &loaded.body.inputs),
                        "output_type": loaded.map(|loaded| loaded.body.output.value_type),
                    })
                })
                .collect();
            return Ok(json!({"guards": guards, "functions": files}));
        };
        let id = id.as_str().ok_or_else(invalid)?;
        let file = self.material_function_files.get(id).ok_or_else(not_found)?;
        let function = MaterialFunction::read_json(&file.bytes)
            .map_err(|error| fail("function_unreadable", error.to_string()))?;
        let users: Vec<&str> = self
            .session
            .scene()
            .materials
            .iter()
            .filter(|(_, material)| super::places(material, id))
            .map(|(material_id, _)| material_id.as_str())
            .collect();
        Ok(json!({
            "guards": guards,
            "function_id": file.id,
            "path": file.source,
            "digest": file.hash,
            "scene_materials": users,
            "function": function,
        }))
    }

    /// Write a new Material Function file and its sidecar ID. Like Create →
    /// Material Function in Assets, a new file is not an Undo step.
    fn create_material_function(&mut self, args: &Value) -> Result<Value, Failure> {
        let name = args["name"].as_str().ok_or_else(invalid)?.trim();
        let name = name
            .strip_suffix(MATERIAL_FUNCTION_EXTENSION)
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
        let function = match args.get("function") {
            Some(value) => function_argument(value, &self.material_functions, None)?,
            None => MaterialFunction::default(),
        };
        let source = format!("{folder}/{name}{MATERIAL_FUNCTION_EXTENSION}");
        let root = project_directory(&self.path).to_path_buf();
        if root.join(&source).exists()
            || root.join(format!("{source}.rotmeta")).exists()
            || self
                .material_function_files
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
        let bytes: Arc<[u8]> = function.to_json().into_bytes().into();
        rot_assets::publish_project_material_function(&root, &source, &id, None, Some(&bytes))
            .map_err(|error| fail("write_failed", error.to_string()))?;
        self.accept_material_function_bytes(id.clone(), source.clone(), bytes);
        Ok(json!({
            "function_id": id,
            "path": source,
            "digest": self.material_function_files[&id].hash,
        }))
    }
}
