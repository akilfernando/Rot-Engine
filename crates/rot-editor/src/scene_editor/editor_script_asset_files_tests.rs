//! P5B-213: `editor.copy_asset`, `move_asset`, `delete_asset` and
//! `create_material` through the Tools command path.
use super::super::ComponentWorkspace;
use super::tests::{choose, errors};
use super::write_tests::project;
use crate::console::Level;
use serde_json::json;
use std::fs;
use std::path::Path;

/// Two Script assets with ids in their sidecars, and the scene's first
/// object using `door.lua` through id `door-script`.
fn assets(root: &Path, editor: &mut ComponentWorkspace) {
    fs::create_dir_all(root.join("Assets/Kit")).unwrap();
    for (file, id) in [
        ("Kit/door.lua", "door-script"),
        ("Kit/lamp.lua", "lamp-script"),
    ] {
        fs::write(
            root.join("Assets").join(file),
            "return { on_update = function() end }\n",
        )
        .unwrap();
        fs::write(
            root.join("Assets").join(format!("{file}.rotmeta")),
            format!("{{\n  \"id\": \"{id}\"\n}}\n"),
        )
        .unwrap();
    }
    let (store, issues) = rot_assets::AssetStore::open_project(root).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    editor.assets = Some(store);
    let mut object = editor.session.scene().objects[0].clone();
    object.components.push(
        serde_json::from_value(json!({
            "id":"door","enabled":true,"type":"script","source_kind":"asset",
            "binding":{"object_id":object.id,"enabled":true,"source_id":"door-script","properties":{}}
        }))
        .unwrap(),
    );
    editor
        .session
        .put_object(editor.session.revision(), object)
        .unwrap();
    let path = editor.path.clone();
    editor.session.save(&path).unwrap();
}

/// The project's files, without the empty lock files a move's path check
/// leaves beside the project settings, as the Assets pane's Move does.
fn files(root: &Path) -> Vec<String> {
    let mut found = super::write_tests::tree(root);
    found.retain(|path| !path.ends_with(".rot-lock"));
    found
}

fn script(body: &str) -> String {
    format!("return {{ name = \"Files\", run = function(editor)\n{body}\nend }}")
}

const ALL_FOUR: &str = r#"
    editor.copy_asset("Kit/lamp.lua", "Kit/lamp copy.lua")
    editor.move_asset("Kit/door.lua", "Archive/door.lua")
    editor.delete_asset("Kit/lamp.lua")
    editor.create_material("Materials/Rust.material.json")
"#;

fn sidecar_id(path: &Path) -> String {
    let text = fs::read_to_string(path).unwrap();
    serde_json::from_str::<serde_json::Value>(&text).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn a_failed_run_leaves_every_file_in_place() {
    let failing = script(&format!("{ALL_FOUR}\nerror(\"stopped on purpose\")"));
    let (_folder, root, mut editor) = project(&[("files.lua", &failing)]);
    assets(&root, &mut editor);
    let before = files(&root);
    choose(&mut editor, "Files");
    assert!(
        errors(&editor)
            .iter()
            .any(|error| error.contains("stopped on purpose")),
        "{:?}",
        errors(&editor)
    );
    assert_eq!(files(&root), before);
}

#[test]
fn copy_move_delete_and_create_material_apply_when_the_run_succeeds() {
    let (_folder, root, mut editor) = project(&[("files.lua", &script(ALL_FOUR))]);
    assets(&root, &mut editor);
    choose(&mut editor, "Files");
    assert!(errors(&editor).is_empty(), "{:?}", errors(&editor));
    let assets = root.join("Assets");
    // The copy has its own ids; the original keeps its own until deleted.
    assert!(assets.join("Kit/lamp copy.lua").is_file());
    let copied = sidecar_id(&assets.join("Kit/lamp copy.lua.rotmeta"));
    assert_ne!(copied, "lamp-script");
    assert!(copied.starts_with("asset-"), "{copied}");
    // The move carried the sidecar and its id.
    assert!(!assets.join("Kit/door.lua").exists());
    assert!(!assets.join("Kit/door.lua.rotmeta").exists());
    assert_eq!(
        sidecar_id(&assets.join("Archive/door.lua.rotmeta")),
        "door-script"
    );
    // The delete moved the pair into the project's trash.
    assert!(!assets.join("Kit/lamp.lua").exists());
    let trashed: Vec<_> = fs::read_dir(root.join(".rot-trash"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(trashed.len(), 1);
    assert!(trashed[0].join("lamp.lua").is_file());
    assert_eq!(
        sidecar_id(&trashed[0].join("lamp.lua.rotmeta")),
        "lamp-script"
    );
    // The material reads as one.
    let material = fs::read(assets.join("Materials/Rust.material.json")).unwrap();
    rot_scene::MaterialSource::read_json(&material).unwrap();
    // The Console lists each kind of change, and that Undo leaves files.
    let lines: Vec<_> = editor
        .console
        .entries()
        .filter(|entry| entry.level == Level::Info && entry.source == "Editor Script")
        .map(|entry| entry.text.clone())
        .collect();
    for expected in [
        "Files created Assets/Materials/Rust.material.json.",
        "Files copied Assets/Kit/lamp.lua to Assets/Kit/lamp copy.lua.",
        "Files moved Assets/Kit/door.lua to Assets/Archive/door.lua.",
        "Files moved Assets/Kit/lamp.lua to the project's .rot-trash folder.",
    ] {
        assert!(
            lines
                .iter()
                .any(|line| line.starts_with(expected)
                    && line.ends_with("Undo does not change files.")),
            "{expected}: {lines:?}"
        );
    }
}

#[test]
fn a_moved_asset_keeps_its_id_and_the_scene_still_finds_it() {
    let (_folder, root, mut editor) = project(&[(
        "files.lua",
        &script(r#"editor.move_asset("Kit/door.lua", "Archive/Doors/door.lua")"#),
    )]);
    assets(&root, &mut editor);
    choose(&mut editor, "Files");
    assert!(errors(&editor).is_empty(), "{:?}", errors(&editor));
    // Reopen as the editor does after the watcher sees the move.
    let (store, issues) = rot_assets::AssetStore::open_project(&root).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    assert_eq!(
        store.asset_info("door-script").unwrap().source,
        "Assets/Archive/Doors/door.lua"
    );
    let session =
        rot_scene::component_scene::ComponentSession::open(root.join("scene.scene.json")).unwrap();
    let uses = session.scene().objects[0]
        .components
        .iter()
        .any(|component| match &component.kind {
            rot_scene::component_scene::Component::Script { binding, .. } => {
                binding.source_id == "door-script" && store.asset_info(&binding.source_id).is_some()
            }
            _ => false,
        });
    assert!(uses, "the saved scene's Script still resolves");
}

#[test]
fn paths_outside_the_project_and_unsaved_uses_are_refused() {
    for (call, expected) in [
        (
            r#"editor.move_asset("../scene.scene.json", "a.json")"#,
            "must not use . or ..",
        ),
        (r#"editor.delete_asset("/etc/hosts")"#, "must be relative"),
        (
            r#"editor.copy_asset("Kit/lamp.lua", "C:/lamp.lua")"#,
            "must be relative",
        ),
        (
            r#"editor.move_asset("Kit/lamp.lua.rotmeta", "x.rotmeta")"#,
            "not an asset file scripts can use",
        ),
        (
            r#"editor.move_asset("Kit/lamp.lua", "Kit/lamp.png")"#,
            "keep the file type",
        ),
        (
            r#"editor.copy_asset("Kit/lamp.lua", "Kit/door.lua")"#,
            "or its .rotmeta file exists",
        ),
        (
            r#"editor.create_material("Materials/Rust.json")"#,
            "must end in .material.json",
        ),
        (
            r#"editor.move_asset("Kit/lamp.lua", "A/l.lua") editor.delete_asset("Kit/lamp.lua")"#,
            "already used by another file call",
        ),
    ] {
        let (_folder, root, mut editor) = project(&[("files.lua", &script(call))]);
        assets(&root, &mut editor);
        let before = files(&root);
        choose(&mut editor, "Files");
        assert!(
            errors(&editor).iter().any(|error| error.contains(expected)),
            "{call}: {:?}",
            errors(&editor)
        );
        assert_eq!(files(&root), before, "{call}");
    }

    // An unsaved change that uses the asset: refused with the reason.
    let (_folder, root, mut editor) = project(&[(
        "files.lua",
        &script(r#"editor.delete_asset("Kit/door.lua")"#),
    )]);
    assets(&root, &mut editor);
    let mut object = editor.session.scene().objects[0].clone();
    object.name = "Unsaved".into();
    editor
        .session
        .put_object(editor.session.revision(), object)
        .unwrap();
    assert!(editor.session.is_dirty());
    choose(&mut editor, "Files");
    assert!(
        errors(&editor)
            .iter()
            .any(|error| error.contains("unsaved changes; save the scene first")),
        "{:?}",
        errors(&editor)
    );
    assert!(root.join("Assets/Kit/door.lua").is_file());
}

/// Rot Yard's Archive Unused Kits: two kits from Save Kit, one placed and
/// one whose instance was deleted; only the unused one moves, with its CSV.
#[test]
fn the_sample_archive_moves_only_kits_the_scene_does_not_place() {
    let save = super::tests::sample_script("save_kit.lua");
    let archive = super::tests::sample_script("archive_kits.lua");
    let (_folder, root, mut editor) =
        project(&[("save_kit.lua", &save), ("archive_kits.lua", &archive)]);
    let (store, _) = rot_assets::AssetStore::open_project(&root).unwrap();
    editor.assets = Some(store);
    let objects = editor.session.scene().objects.clone();
    let save_kit = |editor: &mut ComponentWorkspace, object: &str, kit: &str| {
        editor.select(Some(object.to_owned()));
        editor.queue_editor_script(
            "save_kit.lua".into(),
            vec![("kit".into(), rot_scene::PropertyValue::Text(kit.into()))],
            rot_behavior::EditorScriptContext::default(),
            &eframe::egui::Context::default(),
        );
        editor.run_queued_editor_script();
        assert!(errors(editor).is_empty(), "{:?}", errors(editor));
    };
    // Two top-level objects, so neither kit holds the other.
    let tops: Vec<String> = objects
        .iter()
        .filter(|object| object.parent.is_none())
        .map(|object| object.id.clone())
        .collect();
    assert!(tops.len() >= 2, "the demo scene has two top-level objects");
    save_kit(&mut editor, &tops[0], "Placed");
    save_kit(&mut editor, &tops[1], "Unused");
    let deleted = editor.ai_command(
        "session",
        "scene_delete",
        &json!({
            "expected_session_token": "session",
            "expected_revision": editor.session.revision().to_string(),
            "object_id": tops[1],
        }),
    );
    assert_eq!(deleted["ok"], true, "{deleted}");

    choose(&mut editor, "Archive Unused Kits");
    assert!(errors(&editor).is_empty(), "{:?}", errors(&editor));
    let kits = root.join("Assets/Kits");
    assert!(kits.join("Placed.prefab").is_file());
    assert!(kits.join("Placed.csv").is_file());
    assert!(!kits.join("Unused.prefab").exists());
    assert!(kits.join("Archive/Unused.prefab").is_file());
    assert!(kits.join("Archive/Unused.csv").is_file());
}
