//! Sprite Atlas files in the editor, on a copy of the Torch Cellar sample,
//! whose one atlas packs the seven pictures in its folder.
use super::*;
use crate::workspace::{Action, Workspace};
use rot_scene::component_scene::ComponentSession;
use serde_json::json;
use std::path::Path;
use std::time::{Duration, Instant};

const FILE: &str = "Assets/Cellar.atlas";
const ID: &str = "cellar-atlas";

fn scratch() -> tempfile::TempDir {
    let tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    tempfile::Builder::new()
        .prefix("sprite-atlas-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap()
}

/// Copy the sample into `root` and open it, with its pictures packed.
fn cellar(root: &Path) -> ComponentWorkspace {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/torch-cellar")
        .canonicalize()
        .unwrap();
    std::fs::create_dir(root.join("Assets")).unwrap();
    let scene = root.join("cellar.scene.json");
    std::fs::copy(sample.join("cellar.scene.json"), &scene).unwrap();
    for entry in std::fs::read_dir(sample.join("Assets")).unwrap() {
        let entry = entry.unwrap();
        std::fs::copy(entry.path(), root.join("Assets").join(entry.file_name())).unwrap();
    }
    let session = ComponentSession::open(&scene).unwrap();
    let mut editor = ComponentWorkspace::new(scene, session);
    editor.adopt_workspace(Workspace::at_for_test(root.join("editor.json")));
    wait(&mut editor, |editor| {
        !editor.sprite_atlases.files.is_empty()
    });
    editor.reconcile_opened();
    settle(&mut editor);
    editor
}

#[track_caller]
fn wait(editor: &mut ComponentWorkspace, done: impl Fn(&ComponentWorkspace) -> bool) {
    let ctx = egui::Context::default();
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done(editor) {
        assert!(
            Instant::now() < deadline,
            "the atlas was never packed: {:?} {:?}",
            editor.asset_error,
            editor.assets.as_ref().map(|assets| assets.infos().count())
        );
        editor.poll_assets(&ctx);
        editor.sprite_atlas_frame(&ctx);
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn settle(editor: &mut ComponentWorkspace) {
    wait(editor, |editor| !editor.sprite_atlases.busy());
}

fn pages(editor: &ComponentWorkspace) -> Vec<Arc<Page>> {
    editor.sprite_atlases.report(FILE).unwrap().pages.clone()
}

#[test]
fn one_edit_is_one_undo_step_and_packs_again() {
    let dir = scratch();
    let root = dir.path();
    let mut editor = cellar(root);
    let first = pages(&editor);
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].sprites.len(), 7);
    let map = editor.sprite_atlases.map().unwrap();
    for (id, texture) in &editor.textures {
        assert!(map.get(id, Some(texture)).is_some(), "{id}");
    }
    let original = std::fs::read(root.join(FILE)).unwrap();
    let scene = editor.session.scene().clone();
    let history = editor.session.history_position().0;
    let mut atlas = SpriteAtlas::read_json(&original).unwrap();
    atlas.padding = 8;
    editor.write_sprite_atlas(ID, &atlas).unwrap();
    assert!(editor.sprite_atlases.busy());
    settle(&mut editor);
    assert_eq!(
        std::fs::read(root.join(FILE)).unwrap(),
        atlas.to_json().as_bytes()
    );
    assert_eq!(pages(&editor)[0].padding, 8);
    assert_eq!(editor.session.history_position().0, history + 1, "one step");
    assert_eq!(
        editor.session.history_label(true),
        Some("Edit Sprite Atlas Cellar")
    );
    assert_eq!(editor.session.scene().objects, scene.objects);

    editor.command(Action::Undo);
    settle(&mut editor);
    assert_eq!(std::fs::read(root.join(FILE)).unwrap(), original);
    assert_eq!(pages(&editor)[0].id, first[0].id, "the same page again");
    editor.command(Action::Redo);
    settle(&mut editor);
    assert_eq!(pages(&editor)[0].padding, 8);
}

/// A picture that changes on disk shows from its own texture until its
/// page is packed again, and one that is deleted leaves the page.
#[test]
fn a_changed_or_deleted_picture_packs_again() {
    let dir = scratch();
    let root = dir.path();
    let mut editor = cellar(root);
    let first = pages(&editor)[0].id.clone();
    let stale = editor.sprite_atlases.map().unwrap();
    std::fs::copy(root.join("Assets/crate.png"), root.join("Assets/key.png")).unwrap();
    wait(&mut editor, |editor| {
        !editor.sprite_atlases.busy() && pages(editor)[0].id != first
    });
    assert!(stale
        .get("cellar-key", editor.textures.get("cellar-key"))
        .is_none());
    let map = editor.sprite_atlases.map().unwrap();
    assert!(map
        .get("cellar-key", editor.textures.get("cellar-key"))
        .is_some());
    for file in ["Assets/key.png", "Assets/key.png.rotmeta"] {
        std::fs::remove_file(root.join(file)).unwrap();
    }
    wait(&mut editor, |editor| {
        !editor.sprite_atlases.busy() && pages(editor)[0].sprites.len() == 6
    });
    assert!(!editor.sprite_atlases.map().unwrap().holds("cellar-key"));
}

#[test]
fn a_picture_that_a_material_uses_is_left_out_with_the_reason() {
    let dir = scratch();
    let mut editor = cellar(dir.path());
    let mut scene = editor.session.scene().clone();
    let material = rot_scene::OpaqueMaterial {
        base_color_texture: Some("cellar-crate".into()),
        ..Default::default()
    };
    scene.materials.insert("paint".into(), material);
    let inputs = Inputs::for_build(editor.assets.as_ref().unwrap(), &scene);
    let packed = inputs.pack(&[]).unwrap();
    assert_eq!(
        packed.reports[FILE].left_out,
        [("cellar-crate".to_owned(), LeftOut::UsedByMaterial)].into()
    );
    assert!(inputs.pack(&packed.packed).is_none(), "nothing changed");
    // A script's own component could be any, so nothing is taken from it
    // here; the build decides that.
    assert_eq!(packed.reports[FILE].pages[0].sprites.len(), 6);
    settle(&mut editor);
}

#[test]
fn ai_tools_read_create_and_edit_an_atlas() {
    let dir = scratch();
    let root = dir.path();
    let mut editor = cellar(root);
    let listed = editor.ai_command("scene", "project_sprite_atlas_inspect", &json!({}));
    let files = listed["result"]["atlases"].as_array().unwrap();
    assert_eq!(files.len(), 1, "{listed}");
    assert_eq!(files[0]["name"], "Cellar");
    let one = editor.ai_command(
        "scene",
        "project_sprite_atlas_inspect",
        &json!({"atlas_id": ID}),
    );
    let read = &one["result"];
    assert_eq!(read["packing"], false, "{one}");
    assert_eq!(
        read["packed"]["pages"][0]["textures"]
            .as_array()
            .unwrap()
            .len(),
        7
    );
    let guards = &read["guards"];
    let created = editor.ai_command(
        "scene",
        "project_sprite_atlas_create",
        &json!({
            "expected_session_token": guards["session_token"],
            "expected_revision": guards["revision"],
            "name": "Zed",
            "atlas": {"textures": ["cellar-key"]},
        }),
    );
    let id = created["result"]["atlas_id"].as_str().unwrap().to_owned();
    assert!(root.join("Assets/Zed.atlas.rotmeta").is_file(), "{created}");
    settle(&mut editor);
    let second = editor.ai_command(
        "scene",
        "project_sprite_atlas_inspect",
        &json!({"atlas_id": id}),
    );
    assert_eq!(
        second["result"]["packed"]["left_out"]["cellar-key"], "packed by Cellar",
        "{second}"
    );
    let edit = |digest: &serde_json::Value, revision: String| {
        json!({
            "expected_session_token": guards["session_token"],
            "expected_revision": revision,
            "atlas_id": ID,
            "expected_digest": digest,
            "atlas": {"textures": ["cellar-crate"], "max_size": 512},
        })
    };
    let revision = editor.session.revision().to_string();
    let stale = edit(&json!("0"), revision.clone());
    let refused = editor.ai_command("scene", "project_sprite_atlas_edit", &stale);
    assert!(refused["error"].is_object(), "{refused}");
    let good = edit(&read["digest"], revision);
    let edited = editor.ai_command("scene", "project_sprite_atlas_edit", &good);
    assert!(edited["result"]["digest"].is_string(), "{edited}");
    settle(&mut editor);
    assert_eq!(pages(&editor)[0].sprites.len(), 1);
}

#[test]
fn the_inspector_shows_pages_and_find_uses_names_the_atlas() {
    let dir = scratch();
    let root = dir.path();
    let mut editor = cellar(root);
    let mut atlas = SpriteAtlas::read_json(&std::fs::read(root.join(FILE)).unwrap()).unwrap();
    atlas.textures = vec!["cellar-key".into(), "gone".into()];
    atlas.folder = false;
    editor.write_sprite_atlas(ID, &atlas).unwrap();
    settle(&mut editor);
    editor.asset_browser.selected = Some(ID.into());
    let ctx = egui::Context::default();
    crate::editor_theme::configure(&ctx);
    let mut drawn = Vec::new();
    for _ in 0..2 {
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            editor.sprite_atlas_inspector(ui, false);
        });
        output.textures_delta.clear();
        drawn.clear();
        for clipped in &output.shapes {
            texts(&clipped.shape, &mut drawn);
        }
    }
    let shows = |text: &str| drawn.iter().any(|shown| shown.contains(text));
    assert!(shows("Page 1 · "), "{drawn:?}");
    assert!(shows("1 pictures · "), "{drawn:?}");
    assert!(shows("gone: no texture here"), "{drawn:?}");
    assert!(shows("key.png"), "{drawn:?}");

    let found = super::super::project_uses_scan::find(
        root,
        &super::super::project_uses_scan::Query {
            id: "cellar-key",
            source: "Assets/key.png",
        },
        &|| false,
    );
    let rows: Vec<_> = (found.uses.iter())
        .map(|row| (row.kind, row.file.as_str(), row.count))
        .collect();
    let atlas = super::super::project_uses_scan::FileKind::Atlas;
    assert!(rows.contains(&(atlas, FILE, 1)), "{rows:?}");
}

fn texts(shape: &egui::Shape, found: &mut Vec<String>) {
    match shape {
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| texts(shape, found)),
        egui::Shape::Text(text) => found.push(text.galley.job.text.clone()),
        _ => {}
    }
}
