use super::*;
use crate::workspace::Action;
use rot_scene::{
    component_scene::{Component, ComponentScene, ComponentSession},
    OpaqueMaterial, Scene, Session,
};
use serde_json::json;
use std::fs;
use std::time::{Duration, Instant};

const LIMIT: Duration = Duration::from_secs(12);
const DEST: &str = "Assets/Matériaux été";

fn wait(mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + LIMIT;
    while !ready() {
        assert!(Instant::now() < deadline, "material worker did not reply");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn project(with_folder: bool) -> (tempfile::TempDir, ComponentWorkspace, egui::Context) {
    let root = tempfile::tempdir().unwrap();
    if with_folder {
        fs::create_dir_all(root.path().join(DEST)).unwrap();
    }
    let path = root.path().join("studio.scene.json");
    let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    let Component::MeshRenderer { material, .. } = &mut scene.objects[0].components[0].kind else {
        unreachable!()
    };
    *material = Some("local".into());
    scene.materials.insert(
        "local".into(),
        OpaqueMaterial {
            name: Some("Clay".into()),
            tint: [0.8, 0.45, 0.1],
            ..Default::default()
        },
    );
    scene.save_new(&path).unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    let ctx = egui::Context::default();
    wait(|| {
        editor.poll_assets(&ctx);
        assert_eq!(editor.asset_error, None);
        editor.assets.is_some()
    });
    (root, editor, ctx)
}

fn binding(editor: &ComponentWorkspace) -> &str {
    let Component::MeshRenderer { material, .. } =
        &editor.session.scene().objects[0].components[0].kind
    else {
        unreachable!()
    };
    material.as_deref().unwrap()
}

fn finish(editor: &mut ComponentWorkspace, ctx: &egui::Context) -> Option<String> {
    let mut error = None;
    wait(|| {
        error = editor.poll_material_create(ctx);
        !editor.material_create_publishing()
    });
    error
}

fn promote(editor: &mut ComponentWorkspace) {
    let rev = editor.session.revision();
    let value = editor.session.scene().materials["local"].clone();
    editor
        .promote_material_to_asset(rev, "local", value)
        .unwrap();
    assert!(editor.asset_publish_pending());
    assert!(!editor.manual_material_create_publishing());
    assert!(editor.ai_transition_pending());
    assert_eq!(binding(editor), "local");
    assert_eq!(editor.session.revision(), rev);
}

#[test]
fn material_create_promotes_only_after_confirmation_and_undo_keeps_the_file() {
    let (project, mut editor, ctx) = project(false);
    let path = project.path().join("Assets/Clay.material.json");
    assert!(!path.exists());
    promote(&mut editor);
    assert_eq!(finish(&mut editor, &ctx), None);
    let id = binding(&editor).to_owned();
    assert_ne!(id, "local");
    assert_eq!(
        editor.material_files[&id].source,
        "Assets/Clay.material.json"
    );
    assert_eq!(
        editor.session.scene().materials[&id],
        editor.session.scene().materials["local"]
    );
    assert!(editor.session.is_dirty());
    let bytes = fs::read(&path).unwrap();
    editor.command(Action::Undo);
    assert_eq!(binding(&editor), "local");
    assert_eq!(fs::read(&path).unwrap(), bytes);
    editor.command(Action::Redo);
    assert_eq!(binding(&editor), id);
    editor.command(Action::Undo);
    promote(&mut editor);
    assert_eq!(finish(&mut editor, &ctx), None);
    assert_eq!(
        editor.material_files[binding(&editor)].source,
        "Assets/Clay 2.material.json"
    );
    assert_eq!(fs::read(path).unwrap(), bytes);
}

#[test]
fn material_create_stale_scene_rolls_back_only_the_unbound_promotion() {
    let (project, mut editor, ctx) = project(true);
    let other = project.path().join("Assets/Keep.txt");
    fs::write(&other, b"foreign").unwrap();
    promote(&mut editor);
    // Simulate a scene refresh between the worker's confirmation and adoption.
    let pending = editor.material_create.as_mut().unwrap();
    let receipt = pending.reply.recv_timeout(LIMIT).unwrap().unwrap();
    let saved = project.path().join(&receipt.file.source);
    let sidecar = saved.with_file_name("Clay.material.json.rotmeta");
    assert!(saved.is_file() && sidecar.is_file());
    assert!(fs::write(&saved, b"foreign write must fail").is_err());
    let (tx, rx) = std::sync::mpsc::channel();
    pending.reply = rx;
    tx.send(Ok(receipt)).unwrap();
    editor.document_epoch += 1;
    assert!(finish(&mut editor, &ctx).unwrap().contains("scene changed"));
    assert_eq!(binding(&editor), "local");
    assert!(!editor.session.is_dirty());
    assert!(!saved.exists() && !sidecar.exists());
    assert_eq!(fs::read(&other).unwrap(), b"foreign");
    wait(|| {
        editor.poll_assets(&ctx);
        editor.material_files.is_empty()
    });
}

fn new_base(editor: &mut ComponentWorkspace, ctx: &egui::Context) -> String {
    let catalog = editor.assets.as_ref().unwrap().state_identity();
    let target = editor
        .manual_material_target(Path::new(DEST), None)
        .unwrap();
    editor
        .submit_new_material(&catalog, target, DEST.into(), "Clay".into())
        .unwrap();
    assert!(editor.manual_material_create_publishing());
    assert_eq!(finish(editor, ctx), None);
    editor.asset_browser.selected.clone().unwrap()
}

fn args(editor: &ComponentWorkspace, base: &str) -> Value {
    json!({
        "expected_session_token":"scene",
        "expected_revision":editor.session.revision().to_string(),
        "expected_asset_revision":editor.material_asset_revision().to_string(),
        "material_id":"moss",
        "parent":base,
        "overrides":{"name":"Clay","tint":[0.2,0.45,0.1],"roughness":0.88}
    })
}

fn approved(editor: &mut ComponentWorkspace, ctx: &egui::Context, args: Value) -> Value {
    let (lease, mut reply, _authority) =
        crate::bridge::owned_test_lease_from_app(Instant::now() + LIMIT, Some("codex"));
    editor.dispatch_material_create("scene", &args, lease);
    if editor.material_create_publishing() {
        assert!(!editor.manual_material_create_publishing());
        assert!(editor.asset_publish_pending());
        assert!(reply().is_none());
        assert_eq!(finish(editor, ctx), None);
    }
    reply().expect("operation must complete its request")
}

#[test]
fn material_create_approved_override_can_be_assigned_and_reopened_without_writing_the_parent() {
    let (root, mut editor, ctx) = project(true);
    let base = new_base(&mut editor, &ctx);
    let parent = root.path().join(&editor.material_files[&base].source);
    let saved = fs::read(&parent).unwrap();
    let before = editor.session.history_position();
    let input = args(&editor, &base);
    let response = approved(&mut editor, &ctx, input);
    assert_eq!(response["ok"], true, "{response}");
    let result = &response["result"];
    assert_eq!(result["material_id"], "moss");
    assert_eq!(result["parent"], base);
    assert_eq!(result["changed"], false);
    assert_eq!(result["dirty"], false);
    assert_eq!(
        result["asset_source"],
        format!("{DEST}/Clay 2.material.json")
    );
    assert_eq!(editor.asset_browser.selected.as_ref(), Some(&base));
    assert_eq!(editor.session.history_position(), before);
    assert_eq!(
        editor.material_resolved["moss"].material.tint,
        [0.2, 0.45, 0.1]
    );
    let object = &editor.session.scene().objects[0];
    let assign = json!({
        "expected_session_token":"scene",
        "expected_revision":result["revision"],
        "expected_asset_revision":result["asset_revision"],
        "object_id":object.id,
        "component_id":object.components[0].id,
        "material_id":"moss"
    });
    let assigned = editor.ai_command("scene", "scene_material_assign", &assign);
    assert_eq!(assigned["ok"], true, "{assigned}");
    assert_eq!(binding(&editor), "moss");
    editor.command(Action::Save);
    assert!(!editor.session.is_dirty());
    let reopened = ComponentSession::open(&editor.path).unwrap();
    assert_eq!(reopened.scene().materials["moss"].tint, [0.2, 0.45, 0.1]);
    assert_eq!(fs::read(&parent).unwrap(), saved);
}

#[test]
fn material_create_approved_requires_current_guards_authority_and_parent_before_publication() {
    let (root, mut editor, ctx) = project(true);
    let base = new_base(&mut editor, &ctx);
    let input = args(&editor, &base);
    for (field, value, code) in [
        (
            "expected_asset_revision",
            json!("5000"),
            "stale_asset_revision",
        ),
        ("expected_revision", json!("5000"), "stale_revision"),
        ("expected_session_token", json!("another"), "stale_session"),
        ("extra", json!(true), "invalid_arguments"),
    ] {
        let mut stale = input.clone();
        stale[field] = value;
        let response = approved(&mut editor, &ctx, stale);
        assert_eq!(response["error"]["code"], code, "{response}");
    }
    let (lease, _reply, authority) =
        crate::bridge::owned_test_lease_from_app(Instant::now() + LIMIT, Some("codex"));
    authority.revoke();
    editor.dispatch_material_create("scene", &input, lease);
    assert!(!editor.material_create_publishing());
    let parent = root.path().join(&editor.material_files[&base].source);
    fs::write(&parent, b"external edit").unwrap();
    let response = approved(&mut editor, &ctx, input);
    assert_eq!(response["ok"], false, "{response}");
    assert_eq!(fs::read(parent).unwrap(), b"external edit");
    assert_eq!(fs::read_dir(root.path().join(DEST)).unwrap().count(), 2);
    assert!(!editor.session.is_dirty());
}

#[test]
fn material_create_replaced_folder_cancels_pending_close_and_preserves_selection() {
    let (project, mut editor, ctx) = project(true);
    editor.command(Action::CreateCube);
    let folder = project.path().join(DEST);
    let old = project.path().join("previous");
    let target = editor
        .manual_material_target(Path::new(DEST), None)
        .unwrap();
    let catalog = editor.assets.as_ref().unwrap().state_identity();
    fs::rename(&folder, &old).unwrap();
    fs::create_dir(&folder).unwrap();
    editor
        .submit_new_material(&catalog, target, DEST.into(), "Clay".into())
        .unwrap();
    editor.close_pending = true;
    editor.close_prompt_focused = true;
    assert!(finish(&mut editor, &ctx).is_some());
    assert!(!editor.close_pending && !editor.close_prompt_focused);
    assert!(editor.session.is_dirty());
    assert!(editor.asset_browser.selected.is_none());
    for dir in [&old, &folder] {
        assert_eq!(fs::read_dir(dir).unwrap().count(), 0);
    }
    wait(|| {
        editor.poll_assets(&ctx);
        editor
            .asset_browser
            .folder_ids
            .get(Path::new(DEST))
            .is_some_and(|id| {
                *id == crate::platform::file_identity::Identity::from_file(
                    &crate::platform::file_identity::open_directory(&folder).unwrap(),
                )
                .unwrap()
                .volume_and_file_id()
            })
    });
    let _ = new_base(&mut editor, &ctx);
}

#[test]
fn material_create_stale_approval_rolls_back_before_reply_and_allows_retry() {
    let (root, mut editor, ctx) = project(true);
    let base = new_base(&mut editor, &ctx);
    let request = args(&editor, &base);
    let (lease, mut reply, _authority) =
        crate::bridge::owned_test_lease_from_app(Instant::now() + LIMIT, Some("codex"));
    editor.dispatch_material_create("scene", &request, lease);
    let pending = editor.material_create.as_mut().unwrap();
    let receipt = pending.reply.recv_timeout(LIMIT).unwrap().unwrap();
    let source = root.path().join(&receipt.file.source);
    let metadata = source.with_extension("json.rotmeta");
    assert!(source.is_file() && metadata.is_file());
    // A scanner may still have both published files open for reading when
    // the editor rejects them. Retry must get the same names, without waiting.
    let readers = [
        fs::File::open(&source).unwrap(),
        fs::File::open(&metadata).unwrap(),
    ];
    let (tx, rx) = std::sync::mpsc::channel();
    pending.reply = rx;
    tx.send(Ok(receipt)).unwrap();
    editor.document_epoch += 1;
    assert_eq!(finish(&mut editor, &ctx), None);
    let error = reply().unwrap();
    assert_eq!(error["error"]["code"], "stale_revision", "{error}");
    assert!(!source.exists() && !metadata.exists());
    assert!(editor.material_resolved.contains_key(&base));
    assert_eq!(editor.asset_browser.selected.as_ref(), Some(&base));
    wait(|| {
        editor.poll_assets(&ctx);
        !editor.material_files.contains_key("moss")
    });
    let retry = args(&editor, &base);
    let response = approved(&mut editor, &ctx, retry);
    assert_eq!(response["ok"], true, "{response}");
    drop(readers);
    assert!(source.is_file() && metadata.is_file());
    assert_eq!(
        root.path().join(&editor.material_files["moss"].source),
        source
    );
}
