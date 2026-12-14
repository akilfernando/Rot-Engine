use super::*;
use crate::scene_editor::project_assets::{script_filename, ScriptTemplate};
use crate::workspace::Action;
use rot_scene::{
    component_scene::{ComponentScene, ComponentSession},
    Scene, Session,
};
use std::fs;
use std::time::{Duration, Instant};

const FOLDER: &str = "Assets/Logic/Target";

fn wait(mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ready() {
        assert!(Instant::now() < deadline, "the asset worker did not finish");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn open_project() -> (tempfile::TempDir, ComponentWorkspace, egui::Context) {
    open_project_with(|_| {})
}

fn open_project_with(
    prepare: impl FnOnce(&Path),
) -> (tempfile::TempDir, ComponentWorkspace, egui::Context) {
    let project = tempfile::tempdir().unwrap();
    fs::create_dir_all(project.path().join(FOLDER)).unwrap();
    fs::create_dir_all(project.path().join("Assets/Visible")).unwrap();
    prepare(project.path());
    let path = project.path().join("scene.json");
    ComponentScene::from_legacy(&Session::new(Scene::empty("scripts")).unwrap())
        .unwrap()
        .save_new(&path)
        .unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    let ctx = egui::Context::default();
    editor_theme::configure(&ctx);
    wait(|| {
        editor.poll_assets(&ctx);
        assert!(editor.asset_error.is_none(), "{:?}", editor.asset_error);
        editor.assets.is_some()
    });
    (project, editor, ctx)
}

fn frame(
    editor: &mut ComponentWorkspace,
    ctx: &egui::Context,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    let mut output = ctx.run_ui(
        egui::RawInput {
            events,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(960.0, 720.0),
            )),
            focused: true,
            ..Default::default()
        },
        |ui| {
            editor.start_queued_creation_dialog(false);
            editor.menu_bar(ui, false, false);
            editor.asset_context_frame(ctx, false);
            editor.assets_panel(ui, false);
        },
    );
    output.textures_delta.clear();
    output
}

fn text_position(output: &egui::FullOutput, label: &str) -> egui::Pos2 {
    output
        .shapes
        .iter()
        .filter_map(|shape| {
            if let egui::Shape::Text(text) = &shape.shape {
                if text.galley.job.text == label {
                    return Some(text.pos + text.galley.rect.center().to_vec2());
                }
            }
            None
        })
        .min_by(|a, b| a.y.total_cmp(&b.y))
        .unwrap_or_else(|| panic!("missing menu label {label:?}"))
}

fn click(
    editor: &mut ComponentWorkspace,
    ctx: &egui::Context,
    pos: egui::Pos2,
    button: egui::PointerButton,
) -> egui::FullOutput {
    frame(editor, ctx, vec![egui::Event::PointerMoved(pos)]);
    let mut click_frame = |pressed| {
        frame(
            editor,
            ctx,
            vec![egui::Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }],
        )
    };
    click_frame(true);
    click_frame(false)
}

fn key(key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

#[test]
fn manual_script_starter_from_both_menus_takes_first_text_and_keeps_scene_history() {
    let (project, mut editor, ctx) = open_project();
    editor.command(Action::CreateEmpty);
    editor.command(Action::CreateCube);
    editor.command(Action::Undo);
    assert_eq!(editor.session.history_position(), (1, 2));
    let revision = editor.session.revision();
    let scene = serde_json::to_value(editor.session.scene()).unwrap();
    let selection = editor.selection.clone();
    let saved_scene = fs::read(project.path().join("scene.json")).unwrap();

    for context_menu in [false, true] {
        for (label, template, name) in [
            (Text::AssetNewLuaScript, ScriptTemplate::Lua, "Door"),
            (
                Text::AssetNewWalkController,
                ScriptTemplate::WalkController,
                "Walk.lua",
            ),
            (
                Text::AssetNewVisualScript,
                ScriptTemplate::Visual,
                "Switch.vscript",
            ),
        ] {
            let browser = &mut editor.asset_browser;
            browser.folder = if context_menu {
                "Assets/Visible"
            } else {
                FOLDER
            }
            .into();
            browser.query = "excluded".into();
            browser.type_filter = Some(Text::Mesh);
            browser.filter();
            choose_creation(&mut editor, &ctx, context_menu.then_some("Target"), label);
            let name = if context_menu {
                format!("Context {name}")
            } else {
                name.into()
            };
            // Type immediately after the release that chose the menu command.
            frame(&mut editor, &ctx, vec![egui::Event::Text(name[..1].into())]);
            assert_eq!(typed_name(&editor), &name[..1]);
            assert!(!egui::Popup::is_any_open(&ctx));
            frame(&mut editor, &ctx, vec![egui::Event::Text(name[1..].into())]);
            assert_eq!(typed_name(&editor), name);
            assert!(editor.asset_browser.file_dialog_open());
            frame(&mut editor, &ctx, vec![key(egui::Key::Enter)]);
            assert!(!editor.asset_browser.file_dialog_open());

            wait(|| {
                editor.poll_script_create(&ctx);
                editor.asset_import_frame(&ctx, false);
                editor.poll_assets(&ctx);
                !editor.asset_import_busy()
            });
            assert!(
                editor.asset_import_error.is_none(),
                "{:?}",
                editor.asset_import_error
            );
            let source = format!("{FOLDER}/{}", script_filename(&name, template).unwrap());
            let id = editor
                .asset_browser
                .selected
                .as_deref()
                .expect("created script selected");
            let selected = editor.asset_browser.by_id[id];
            assert!(editor.asset_browser.visible.contains(&selected));
            assert_eq!(editor.asset_browser.folder, Path::new(FOLDER));
            let (info, imported) = editor.assets.as_ref().unwrap().verify_script(id).unwrap();
            assert_eq!(info.source, source);
            assert_eq!(
                fs::read(project.path().join(&source)).unwrap(),
                template.source().as_bytes()
            );
            let expected = match template {
                ScriptTemplate::Visual => {
                    rot_assets::visual_script::compile(template.source()).unwrap()
                }
                _ => template.source().to_owned(),
            };
            assert_eq!(imported.as_ref(), &expected);
            let reopened = AssetStore::open(project.path()).unwrap();
            assert_eq!(reopened.verify_script(id).unwrap().0.source, source);
        }
    }

    assert_eq!(editor.session.revision(), revision);
    assert_eq!(editor.session.history_position(), (1, 2));
    assert_eq!(serde_json::to_value(editor.session.scene()).unwrap(), scene);
    assert_eq!(editor.selection, selection);
    assert_eq!(
        fs::read(project.path().join("scene.json")).unwrap(),
        saved_scene
    );
}

fn choose_script(editor: &mut ComponentWorkspace, folder: &str) {
    let project = editor.startup_project.as_ref().unwrap();
    editor
        .asset_browser
        .queue_new_script(project, folder.into(), ScriptTemplate::Lua);
    assert!(editor.asset_browser.file_dialog_open());
}

fn typed_name(editor: &ComponentWorkspace) -> &str {
    match &editor.asset_browser.file_dialog {
        Some((_, FileDialog::Script { name, .. } | FileDialog::Material { name, .. })) => name,
        _ => panic!("the name dialog is not open"),
    }
}

fn enter_name(editor: &mut ComponentWorkspace, ctx: &egui::Context, name: &str) {
    frame(editor, ctx, vec![egui::Event::Text(name.into())]);
    assert_eq!(typed_name(editor), name);
    frame(editor, ctx, vec![key(egui::Key::Enter)]);
}

fn drain(editor: &mut ComponentWorkspace, ctx: &egui::Context) {
    wait(|| {
        editor.poll_script_create(ctx);
        !editor.asset_publish_pending()
    });
}

#[test]
fn manual_script_starter_cancels_and_refuses_invalid_occupied_or_unavailable_names() {
    let (project, mut editor, ctx) = open_project_with(|root| {
        for leaf in ["Existing.lua", "Orphan.lua.rotmeta"] {
            fs::write(root.join(FOLDER).join(leaf), b"foreign bytes").unwrap();
        }
    });
    let folder = project.path().join(FOLDER);
    for (name, submit) in [("Cancelled", false), ("../Outside", true)] {
        choose_script(&mut editor, FOLDER);
        frame(&mut editor, &ctx, vec![egui::Event::Text(name.into())]);
        if submit {
            frame(&mut editor, &ctx, vec![key(egui::Key::Enter)]);
            assert!(editor.asset_browser.file_dialog_open());
        }
        frame(&mut editor, &ctx, vec![key(egui::Key::Escape)]);
        assert!(!editor.asset_browser.file_dialog_open());
        assert!(!editor.asset_publish_pending());
        assert!(!folder.join(format!("{name}.lua")).exists());
        assert!(!project.path().join("Assets/Logic/Outside.lua").exists());
    }

    let occupied_source_error = if cfg!(windows) {
        "asset catalog"
    } else {
        "already exists"
    };
    for (name, occupied, explanation) in [
        ("Existing", "Existing.lua", occupied_source_error),
        ("Orphan", "Orphan.lua.rotmeta", "sidecar"),
    ] {
        choose_script(&mut editor, FOLDER);
        enter_name(&mut editor, &ctx, name);
        drain(&mut editor, &ctx);
        let error = editor.asset_import_error.as_deref().unwrap();
        assert!(error.contains(explanation), "{error}");
        assert_eq!(fs::read(folder.join(occupied)).unwrap(), b"foreign bytes");
    }
    assert!(!folder.join("Orphan.lua").exists());
    assert!(editor.asset_browser.selected.is_none());

    fs::remove_dir_all(project.path().join("Assets")).unwrap();
    choose_script(&mut editor, "Assets");
    enter_name(&mut editor, &ctx, "Absent");
    drain(&mut editor, &ctx);
    let error = editor.asset_import_error.as_deref().unwrap();
    #[cfg(windows)]
    assert!(error.contains("folder inside Assets"), "{error}");
    #[cfg(target_os = "linux")]
    assert_eq!(error, Text::AssetProjectUnavailable.plain());
    assert!(!project.path().join("Assets").exists());
}

#[test]
fn manual_script_starter_tab_leaves_enter_with_the_focused_cancel_button() {
    let (project, mut editor, ctx) = open_project();
    for (name, tabs_to_cancel) in [("Valid", 2), ("../Invalid", 1)] {
        choose_script(&mut editor, FOLDER);
        frame(&mut editor, &ctx, vec![egui::Event::Text(name.into())]);
        assert_eq!(typed_name(&editor), name);
        for _ in 0..tabs_to_cancel {
            frame(&mut editor, &ctx, vec![key(egui::Key::Tab)]);
            frame(&mut editor, &ctx, vec![]);
        }
        frame(&mut editor, &ctx, vec![key(egui::Key::Enter)]);
        assert!(!editor.asset_browser.file_dialog_open());
        assert!(!editor.asset_publish_pending());
    }
    assert_eq!(
        fs::read_dir(project.path().join(FOLDER)).unwrap().count(),
        0
    );
}

#[test]
fn manual_script_starter_does_not_retarget_a_changed_catalog_or_project() {
    let (project, mut editor, ctx) = open_project();
    for after_dialog in [false, true] {
        editor.asset_import_error = None;
        choose_script(&mut editor, FOLDER);
        if after_dialog {
            frame(&mut editor, &ctx, vec![egui::Event::Text("Stale".into())]);
        }
        let catalog = AssetStore::open(project.path()).unwrap();
        assert_eq!(
            editor.assets.as_ref().unwrap().revision(),
            catalog.revision()
        );
        editor.asset_browser.catalog = Some(catalog.state_identity());
        editor.assets = Some(catalog);
        frame(&mut editor, &ctx, vec![key(egui::Key::Enter)]);
        assert_eq!(
            editor.asset_import_error.as_deref(),
            Some(Text::AssetChanged.plain())
        );
        assert!(!editor.asset_browser.file_dialog_open());
        assert!(!editor.asset_publish_pending());
        assert!(!project.path().join(FOLDER).join("Stale.lua").exists());
    }

    choose_script(&mut editor, FOLDER);
    frame(
        &mut editor,
        &ctx,
        vec![egui::Event::Text("Retargeted".into())],
    );
    let retired = tempfile::tempdir().unwrap();
    let moved = retired.path().join("original");
    // A live Windows directory watch can prevent the fixture from moving the
    // project. Stop it only across the swap, keeping the typed dialog and catalog.
    #[cfg(windows)]
    drop(editor.asset_watcher.take().unwrap());
    fs::rename(project.path(), &moved).unwrap();
    fs::create_dir_all(project.path().join(FOLDER)).unwrap();
    #[cfg(windows)]
    {
        let watcher = crate::scene_editor::project_assets::ProjectAssets::start(
            project.path().to_path_buf(),
            &ctx,
        )
        .unwrap();
        editor.asset_watcher = Some(watcher);
    }
    assert!(editor.asset_watcher.is_some());
    assert_eq!(typed_name(&editor), "Retargeted");
    frame(&mut editor, &ctx, vec![key(egui::Key::Enter)]);
    assert!(!editor.asset_browser.file_dialog_open());
    assert!(!editor.asset_publish_pending());
    assert!(editor
        .asset_import_error
        .as_deref()
        .unwrap()
        .contains("replaced"));
    for root in [project.path(), moved.as_path()] {
        assert!(!root.join(FOLDER).join("Retargeted.lua").exists());
    }
}

#[test]
fn manual_script_starter_reserves_the_operation_and_preserves_approved_caller_view() {
    let (project, mut editor, ctx) = open_project();
    choose_script(&mut editor, FOLDER);
    assert!(editor.asset_import_controls_blocked());
    frame(
        &mut editor,
        &ctx,
        vec![egui::Event::Text("Competing".into())],
    );
    let (picker, files) = std::sync::mpsc::channel();
    editor.asset_picker = Some(("Assets".into(), files));
    frame(&mut editor, &ctx, vec![key(egui::Key::Enter)]);
    assert_eq!(
        editor.asset_import_error.as_deref(),
        Some(Text::AssetOperationBusy.plain())
    );
    assert!(!editor.asset_publish_pending());
    drop(picker);
    editor.asset_picker = None;
    assert!(!project.path().join(FOLDER).join("Competing.lua").exists());

    editor.command(Action::CreateCube);
    let history = editor.session.history_position();
    choose_script(&mut editor, FOLDER);
    editor.command(Action::Undo);
    assert_eq!(editor.session.history_position(), history);
    enter_name(&mut editor, &ctx, "Selected");
    assert!(editor.asset_publish_pending());
    editor.command(Action::Undo);
    assert_eq!(editor.session.history_position(), history);
    editor.queue_asset_import("Assets".into(), vec![project.path().join("Elsewhere.lua")]);
    assert_eq!(
        editor.asset_import_error.as_deref(),
        Some(Text::AssetOperationBusy.plain())
    );
    drain(&mut editor, &ctx);
    assert!(editor.asset_import_error.is_none());
    let selected = editor.asset_browser.selected.clone().unwrap();
    editor.asset_browser.query = "Selected".into();
    editor.asset_browser.type_filter = Some(Text::ComponentScript);
    editor.asset_browser.filter();

    let args = serde_json::json!({
        "expected_session_token": "test-token",
        "expected_revision": editor.session.revision().to_string(),
        "expected_asset_revision": editor.assets.as_ref().unwrap().revision().to_string(),
        "folder": FOLDER,
        "name": "Approved",
    });
    let (lease, mut reply, _authority) = crate::bridge::owned_test_lease_from_app(
        Instant::now() + Duration::from_secs(10),
        Some("claude-code"),
    );
    editor.dispatch_script_create("test-token", "visual_script_create", &args, lease);
    drain(&mut editor, &ctx);
    let reply = reply().unwrap();
    assert_eq!(reply["ok"], true, "{reply}");
    let result = &reply["result"];
    assert_eq!(result["source"], format!("{FOLDER}/Approved.vscript"));
    assert_eq!(
        result["source_digest"],
        rot_assets::visual_script::source_digest(ScriptTemplate::Visual.source()),
    );
    let id = result["asset_id"].as_str().unwrap();
    assert!(editor.assets.as_ref().unwrap().ready_script(id).is_some());
    assert_eq!(
        editor.asset_browser.selected.as_deref(),
        Some(selected.as_str())
    );
    assert_eq!(editor.asset_browser.query, "Selected");
    assert_eq!(
        editor.asset_browser.type_filter,
        Some(Text::ComponentScript)
    );
    assert_eq!(editor.session.history_position(), history);
}

#[test]
fn manual_script_starter_full_workspace_takes_first_text_after_the_top_menu_closes() {
    let (_project, mut editor, ctx) = open_project();
    editor.command(Action::CreateCube);
    let frame = |editor: &mut ComponentWorkspace, events| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                events,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                focused: true,
                ..Default::default()
            },
            |ui| {
                editor.show_workspace(ui, true);
            },
        );
        output.textures_delta.clear();
        output
    };
    let press = |editor: &mut ComponentWorkspace, pos| {
        for pressed in [true, false] {
            frame(
                editor,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
    };
    let output = frame(&mut editor, vec![]);
    let assets = text_position(&output, Text::ComponentAssetsMenu.plain());
    frame(&mut editor, vec![egui::Event::PointerMoved(assets)]);
    press(&mut editor, assets);
    let output = frame(&mut editor, vec![]);
    let create = output
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.job.text == Text::ComponentCreate.plain() => {
                Some(text.pos + text.galley.rect.center().to_vec2())
            }
            _ => None,
        })
        .max_by(|a, b| a.x.total_cmp(&b.x))
        .expect("Assets menu shows Create");
    frame(&mut editor, vec![egui::Event::PointerMoved(create)]);
    let output = frame(&mut editor, vec![]);
    let visual_script = text_position(&output, Text::AssetNewVisualScript.plain());
    frame(&mut editor, vec![egui::Event::PointerMoved(visual_script)]);
    press(&mut editor, visual_script);
    assert!(!egui::Popup::is_any_open(&ctx));
    frame(&mut editor, vec![egui::Event::Text("S".into())]);
    assert_eq!(typed_name(&editor), "S");
    frame(&mut editor, vec![egui::Event::Text("pinner".into())]);
    assert_eq!(typed_name(&editor), "Spinner");
}

fn choose_creation(
    editor: &mut ComponentWorkspace,
    ctx: &egui::Context,
    folder: Option<&str>,
    label: Text,
) {
    let output = frame(editor, ctx, vec![]);
    if let Some(folder) = folder {
        click(
            editor,
            ctx,
            text_position(&output, folder),
            egui::PointerButton::Secondary,
        );
    } else {
        click(
            editor,
            ctx,
            text_position(&output, Text::ComponentAssetsMenu.plain()),
            egui::PointerButton::Primary,
        );
        let output = frame(editor, ctx, vec![]);
        click(
            editor,
            ctx,
            text_position(&output, Text::ComponentCreate.plain()),
            egui::PointerButton::Primary,
        );
    }
    // Let the popup finish sizing before choosing the item.
    let output = frame(editor, ctx, vec![]);
    click(
        editor,
        ctx,
        text_position(&output, label.plain()),
        egui::PointerButton::Primary,
    );
}

fn finish_material(editor: &mut ComponentWorkspace, ctx: &egui::Context, expected: &str) -> String {
    frame(editor, ctx, vec![key(egui::Key::Enter)]);
    assert!(!editor.asset_browser.file_dialog_open());
    wait(|| {
        #[cfg(windows)]
        assert_eq!(editor.poll_material_create(ctx), None);
        editor.asset_import_frame(ctx, false);
        editor.poll_assets(ctx);
        !editor.asset_import_busy()
    });
    assert_eq!(editor.asset_import_error, None);
    let browser = &editor.asset_browser;
    let id = browser.selected.as_deref().expect("new material selected");
    assert_eq!(editor.material_files[id].source, expected);
    assert!(browser.visible.contains(&browser.by_id[id]));
    assert_eq!(browser.folder, Path::new(expected).parent().unwrap());
    assert!(editor.material_resolved.contains_key(id));
    id.to_owned()
}

#[test]
fn material_create_from_folder_and_assets_keeps_instances_together_and_selection_visible() {
    const SUB: &str = "Assets/Logic/Bleu été";
    let (project, mut editor, ctx) = open_project_with(|root| {
        fs::create_dir_all(root.join(SUB)).unwrap();
    });
    editor.command(Action::CreateCube);
    let history = editor.session.history_position();
    let before = editor.session.revision();
    let saved = fs::read(project.path().join("scene.json")).unwrap();
    let browser = &mut editor.asset_browser;
    browser.folder = "Assets/Visible".into();
    browser.query = "excluded".into();
    browser.type_filter = Some(Text::Mesh);
    browser.filter();
    choose_creation(&mut editor, &ctx, Some("Bleu été"), Text::AssetNewMaterial);
    frame(&mut editor, &ctx, vec![egui::Event::Text("Clay".into())]);
    assert_eq!(typed_name(&editor), "Clay");
    let source = format!("{SUB}/Clay.material.json");
    let base = finish_material(&mut editor, &ctx, &source);
    let previous = fs::read(project.path().join(&source)).unwrap();
    frame(&mut editor, &ctx, vec![]);
    choose_creation(&mut editor, &ctx, None, Text::AssetNewMaterialInstance);
    frame(
        &mut editor,
        &ctx,
        vec![egui::Event::Text("Clay Moss".into())],
    );
    assert_eq!(typed_name(&editor), "Clay Moss");
    let instance = finish_material(&mut editor, &ctx, &format!("{SUB}/Clay Moss.material.json"));
    let resolved = &editor.material_resolved[&instance];
    assert_eq!(resolved.instance.as_ref().unwrap().parent, base);
    let mut expected = editor.material_resolved[&base].material.clone();
    expected.name = Some("Clay Moss".into());
    assert_eq!(resolved.material, expected);
    assert_eq!(fs::read(project.path().join(&source)).unwrap(), previous);
    assert_eq!(editor.session.history_position(), history);
    assert_eq!(editor.session.revision(), before);
    assert_eq!(fs::read(project.path().join("scene.json")).unwrap(), saved);
}

#[test]
fn material_create_from_assets_rejects_invalid_names_and_escape_writes_nothing() {
    let (project, mut editor, ctx) = open_project();
    editor.asset_browser.folder = FOLDER.into();
    editor.asset_browser.filter();
    for input in ["Cancelled", "../Outside"] {
        choose_creation(&mut editor, &ctx, None, Text::AssetNewMaterial);
        frame(&mut editor, &ctx, vec![egui::Event::Text(input.into())]);
        if input.starts_with('.') {
            frame(&mut editor, &ctx, vec![key(egui::Key::Enter)]);
            assert!(editor.asset_browser.file_dialog_open());
        }
        frame(&mut editor, &ctx, vec![key(egui::Key::Escape)]);
        assert!(!editor.asset_browser.file_dialog_open());
        assert!(!editor.asset_import_busy());
        assert!(editor.asset_browser.selected.is_none());
        assert_eq!(
            fs::read_dir(project.path().join(FOLDER)).unwrap().count(),
            0
        );
        frame(&mut editor, &ctx, vec![]);
    }
    assert!(!project
        .path()
        .join("Assets/Logic/Outside.material.json")
        .exists());
}

#[test]
fn move_to_folder_reveals_the_registered_destination_for_each_asset_kind() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let entries = [
        ("lantern", "content/nested-prefabs/Assets/Lantern.prefab"),
        ("clip", "content/animation-clips/Assets/Bob.anim.json"),
        (
            "timeline",
            "content/timeline-files/Assets/Gate.timeline.json",
        ),
        (
            "paint",
            "content/material-instances/Assets/Materials/Painted Metal.material.json",
        ),
        (
            "arm",
            "../crates/rot-assets/tests/fixtures/fbx/skinned_arm.glb",
        ),
    ];
    let (_project, mut editor, ctx) = open_project_with(|root| {
        for (id, example) in entries {
            let path = examples.join(example);
            let source = root.join("Assets").join(path.file_name().unwrap());
            fs::copy(path, &source).unwrap();
            fs::write(
                source.with_added_extension("rotmeta"),
                format!(r#"{{"id":"{id}"}}"#),
            )
            .unwrap();
        }
    });
    for (id, example) in entries {
        let leaf = Path::new(example).file_name().unwrap();
        let source = Path::new("Assets").join(leaf);
        let folder = PathBuf::from(FOLDER);
        let destination = folder.join(leaf);
        let catalog = editor.assets.as_ref().unwrap().state_identity();
        editor.asset_browser.query = "not this asset".into();
        editor.asset_browser.type_filter = Some(Text::Mesh);
        editor.asset_browser.filter();
        #[cfg(windows)]
        editor.submit_move(MoveRequest {
            id: id.into(),
            source: source.clone(),
            folder: folder.clone(),
            hash: editor.move_hash(id, &source).unwrap(),
            origin_id: editor.asset_browser.folder_ids[source.parent().unwrap()],
            destination_id: editor.asset_browser.folder_ids[&folder],
            catalog,
        });
        #[cfg(target_os = "linux")]
        editor.submit_asset_action(
            catalog,
            FileAction::Move {
                id: id.into(),
                source: source.clone(),
                folder: folder.clone(),
            },
        );
        assert!(editor.asset_publish_pending());
        assert!(!editor.editor_scripts_runnable());
        wait(|| {
            editor.asset_import_frame(&ctx, false);
            editor.poll_assets(&ctx);
            editor.asset_import.is_none()
        });
        assert!(
            editor.asset_import_error.is_none(),
            "{id}: {:?}",
            editor.asset_import_error
        );
        assert!(!editor.asset_publish_pending());
        assert!(editor.editor_scripts_runnable());
        assert_eq!(editor.asset_browser.folder, folder);
        assert_eq!(editor.asset_browser.selected.as_deref(), Some(id));
        assert_eq!(
            editor
                .asset_browser
                .row_source_for(id)
                .as_deref()
                .map(Path::new),
            Some(destination.as_path())
        );
        assert!(
            editor.asset_browser.query.is_empty() && editor.asset_browser.type_filter.is_none()
        );
        editor.select_moved_asset(id.into(), &source);
        assert_eq!(
            editor.asset_import_error.as_deref(),
            Some(Text::AssetMoveCatalogChanged.plain())
        );
        assert_eq!(editor.asset_browser.folder, folder);
    }
}

#[test]
fn move_to_folder_opens_from_assets_and_inspector_and_keeps_keyboard_focus() {
    use egui::{Key, PointerButton};
    for inspector in [false, true] {
        let (project, mut editor, ctx) = open_project_with(|root| {
            let path = root.join("Assets/Lantern.prefab");
            let sample = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../examples/content/nested-prefabs/Assets/Lantern.prefab");
            fs::copy(sample, &path).unwrap();
            fs::write(path.with_added_extension("rotmeta"), br#"{"id":"lantern"}"#).unwrap();
        });
        assert!(editor.asset_browser.reveal("lantern"));
        let render = |editor: &mut ComponentWorkspace, events: Vec<egui::Event>| {
            if !inspector {
                return frame(editor, &ctx, events);
            }
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(960.0, 720.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    editor.asset_context_frame(&ctx, false);
                    editor.asset_browser.inspect(
                        ui,
                        &editor.meshes,
                        #[cfg(target_os = "linux")]
                        editor.assets.as_ref(),
                        BrowserActions {
                            script_project: None,
                            place: true,
                            prefabs: true,
                            place_prefabs: true,
                            find_uses: true,
                            attach_agent_shortcut: None,
                        },
                    );
                },
            );
            output.textures_delta.clear();
            output
        };
        let press = |editor: &mut ComponentWorkspace, label: &str, button| {
            render(editor, vec![]);
            let pos = text_position(&render(editor, vec![]), label);
            render(editor, vec![egui::Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                render(
                    editor,
                    vec![egui::Event::PointerButton {
                        pos,
                        button,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    }],
                );
            }
        };
        if inspector {
            press(
                &mut editor,
                Text::AssetActions.plain(),
                PointerButton::Primary,
            );
        } else {
            press(&mut editor, "Lantern.prefab", PointerButton::Secondary);
        }
        press(
            &mut editor,
            Text::AssetMoveFolderCommand.plain(),
            PointerButton::Primary,
        );
        render(&mut editor, vec![]);
        assert!(matches!(
            editor.asset_browser.file_dialog,
            Some((_, FileDialog::Move { .. }))
        ));
        render(&mut editor, vec![]);
        render(&mut editor, vec![key(Key::Enter)]);
        render(&mut editor, vec![]);
        assert!(
            egui::Popup::is_any_open(&ctx),
            "Inspector menu: {inspector}"
        );
        render(&mut editor, vec![key(Key::Escape)]);
        render(&mut editor, vec![]);
        assert!(!egui::Popup::is_any_open(&ctx));
        assert!(editor.asset_browser.file_dialog_open());
        if inspector {
            render(&mut editor, vec![key(Key::Escape)]);
            assert!(!editor.asset_browser.file_dialog_open());
            assert!(!editor.asset_import_busy());
            assert!(project.path().join("Assets/Lantern.prefab").is_file());
            continue;
        }
        render(&mut editor, vec![key(Key::Enter)]);
        render(&mut editor, vec![]);
        assert!(egui::Popup::is_any_open(&ctx));
        let target = Path::new(FOLDER);
        #[cfg(windows)]
        let target = editor
            .asset_browser
            .folder_ids
            .get_key_value(target)
            .unwrap()
            .0
            .as_path();
        let label = target.display().to_string();
        press(&mut editor, &label, PointerButton::Primary);
        assert!(!egui::Popup::is_any_open(&ctx));
        render(&mut editor, vec![]);
        render(&mut editor, vec![key(Key::Tab)]);
        render(&mut editor, vec![key(Key::Enter)]);
        assert!(
            editor.asset_publish_pending(),
            "Move did not start after Tab and Enter"
        );
        assert!(!editor.can_start_asset_creation());
        assert!(!editor.editor_scripts_runnable());
        wait(|| {
            editor.asset_import_frame(&ctx, false);
            editor.poll_assets(&ctx);
            !editor.asset_import_busy()
        });
        assert!(
            editor.asset_import_error.is_none(),
            "{:?}",
            editor.asset_import_error
        );
        assert!(project.path().join(FOLDER).join("Lantern.prefab").is_file());
        assert_eq!(editor.asset_browser.selected.as_deref(), Some("lantern"));
        assert_eq!(editor.asset_browser.folder, Path::new(FOLDER));
        assert!(editor.can_start_asset_creation());
    }
}
