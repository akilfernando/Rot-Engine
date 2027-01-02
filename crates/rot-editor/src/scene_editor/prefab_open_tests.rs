//! A prefab edited in one scene reaches the next scene opened in the same
//! editor session (P5B-118).

use super::*;
use crate::scene_editor::component_workspace::open_scenes::OnDisk;
use crate::workspace::Action;
use rot_scene::component_scene::{Component, ComponentScene, ComponentSession};
use std::{fs, path::Path};

const COIN: &str = "coin-prefab";
const GOLD: [f32; 4] = [0.9, 0.2, 0.1, 1.0];

fn temporary(prefix: &str) -> tempfile::TempDir {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&root).unwrap();
    tempfile::Builder::new()
        .prefix(prefix)
        .tempdir_in(root.canonicalize().unwrap())
        .unwrap()
}

/// The prefabs and level scenes of `examples/rot-platformer`.
fn platformer(root: &Path) {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/rot-platformer");
    fs::create_dir(root.join("Assets")).unwrap();
    for entry in fs::read_dir(sample.join("Assets")).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if name.ends_with(".prefab") || name.ends_with(".prefab.rotmeta") {
            fs::copy(&path, root.join("Assets").join(&name)).unwrap();
        }
    }
    for level in ["title", "level-1", "level-2", "level-3"] {
        let name = format!("{level}.scene.json");
        fs::copy(sample.join(&name), root.join(&name)).unwrap();
    }
}

fn load_prefabs(editor: &mut ComponentWorkspace) {
    let root = project_directory(&editor.path).to_path_buf();
    let (files, issues) = rot_assets::AssetStore::open(root)
        .unwrap()
        .read_project_prefabs();
    assert!(issues.is_empty(), "{issues:?}");
    for file in files {
        editor.prefab_files.insert(file.id.clone(), file);
    }
}

/// The same call the File menu makes to switch scenes.
fn open(path: std::path::PathBuf, prior: &mut ComponentWorkspace) -> ComponentWorkspace {
    let session = ComponentSession::open(&path).unwrap();
    ComponentWorkspace::open_in_project(path, session, Some(prior))
}

fn tint(scene: &ComponentScene, object: &str, component: &str) -> [f32; 4] {
    let object = scene.objects.iter().find(|o| o.id == object).unwrap();
    let component = object.components.iter().find(|c| c.id == component);
    match &component.unwrap().kind {
        Component::MeshRenderer { tint, .. } => *tint,
        other => panic!("not a Mesh Renderer: {other:?}"),
    }
}

/// Each coin instance: its source hash and its Coin Mesh tint.
fn coins(scene: &ComponentScene) -> Vec<(String, [f32; 4])> {
    scene
        .prefabs
        .values()
        .filter(|instance| instance.asset == COIN)
        .map(|instance| {
            let part = &instance.parts["coin-visual"];
            let renderer = &part.components["coin-renderer"];
            (
                instance.source_hash.clone(),
                tint(scene, &part.object, renderer),
            )
        })
        .collect()
}

/// Change a renderer's tint inside Prefab Mode and save the prefab.
fn edit_in_prefab_mode(
    editor: &mut ComponentWorkspace,
    asset: &str,
    object: &str,
    color: [f32; 4],
) {
    editor.open_prefab_stage(asset).unwrap();
    // Prefab Mode selects the root; its Inspector draft would apply on Save.
    editor.select(None);
    let mut node = editor
        .session
        .scene()
        .objects
        .iter()
        .find(|node| node.id == object)
        .unwrap()
        .clone();
    for component in &mut node.components {
        if let Component::MeshRenderer { tint, .. } = &mut component.kind {
            *tint = color;
        }
    }
    editor
        .session
        .put_object(editor.session.revision(), node)
        .unwrap();
    assert!(
        editor.save(),
        "{:?}",
        editor.prefab_feedback.as_ref().map(|f| f.detail())
    );
    editor.leave_prefab_stage().unwrap();
}

#[test]
fn a_coin_edited_in_level_1_shows_in_level_2_on_open() {
    let folder = temporary("prefab-open-");
    let root = folder.path();
    platformer(root);
    let level_1 = root.join("level-1.scene.json");
    let mut editor =
        ComponentWorkspace::new(level_1.clone(), ComponentSession::open(&level_1).unwrap());
    load_prefabs(&mut editor);
    let level_2 = root.join("level-2.scene.json");
    let before = fs::read(&level_2).unwrap();
    let stale = coins(ComponentSession::open(&level_2).unwrap().scene());
    assert!(!stale.is_empty());
    assert!(stale.iter().all(|(_, color)| *color != GOLD));

    edit_in_prefab_mode(&mut editor, COIN, "coin-visual", GOLD);
    let current = editor.prefab_library().resolve(COIN).unwrap().hash;
    assert!(coins(editor.session.scene())
        .iter()
        .all(|coin| coin == &(current.clone(), GOLD)));

    let opened = open(level_2.clone(), &mut editor);
    let coins_2 = coins(opened.session.scene());
    assert_eq!(coins_2.len(), stale.len());
    for coin in &coins_2 {
        assert_eq!(coin, &(current.clone(), GOLD), "every coin is current");
    }
    assert!(opened.session.is_dirty(), "the new copies are to be saved");
    assert!(opened.session.only_refreshed(), "no edit of the creator's");
    assert_eq!(suggestions(&opened, "level-2.scene.json"), 1);
    assert_eq!(opened.session.history_position(), (0, 0), "no Undo step");
    assert_eq!(fs::read(&level_2).unwrap(), before, "the file is untouched");

    // A goal kept with the file is looked up before Save changes the file.
    let mut opened = opened;
    assert!(opened.goal_pin().is_some());
    opened.agent_panel.goal.observed = true;
    assert!(opened.goal_pin().is_none(), "and is written after Save");

    // Save writes them, and the file then opens clean.
    assert!(opened.save());
    assert!(!opened.session.is_dirty());
    assert_ne!(fs::read(&level_2).unwrap(), before);
    assert_eq!(
        coins(ComponentSession::open(&level_2).unwrap().scene()),
        coins_2
    );
    let again = open(level_2, &mut opened);
    assert!(!again.session.is_dirty());

    let title = open(root.join("title.scene.json"), &mut editor);
    assert!(!title.session.is_dirty(), "a scene without the prefab");
    assert_eq!(suggestions(&title, "title.scene.json"), 0);
}

/// How often the Console suggests saving `file`'s new copies.
fn suggestions(editor: &ComponentWorkspace, file: &str) -> u32 {
    let line = Text::PrefabRefreshSave.plain().replace("{file}", file);
    let entries = editor.console.entries();
    entries
        .filter(|entry| entry.text == line)
        .map(|entry| entry.repeats.max(1))
        .sum()
}

/// Level 1 with Level 2 open beside it.
fn two_levels(root: &Path) -> ComponentWorkspace {
    platformer(root);
    let level_1 = root.join("level-1.scene.json");
    let mut editor =
        ComponentWorkspace::new(level_1.clone(), ComponentSession::open(&level_1).unwrap());
    load_prefabs(&mut editor);
    let level_2 = root.join("level-2.scene.json");
    editor
        .open_beside(level_2.clone(), ComponentSession::open(&level_2).unwrap())
        .unwrap();
    editor
}

fn beside(editor: &ComponentWorkspace) -> &ComponentSession {
    &editor.open_scenes.others[0].document.session
}

fn heading(editor: &mut ComponentWorkspace, label: &str) -> bool {
    use crate::scene_editor::component_workspace::open_scenes::tests::hierarchy;
    hierarchy(editor).iter().any(|said| said == label)
}

const BLUE: [f32; 4] = [0.1, 0.2, 0.9, 1.0];

#[test]
fn two_prefab_edits_and_a_material_reach_a_scene_open_beside() {
    let folder = temporary("prefab-beside-");
    let root = folder.path();
    let mut editor = two_levels(root);
    let file = root.join("level-2.scene.json");
    let before = fs::read(&file).unwrap();
    assert!(!beside(&editor).is_dirty());
    assert!(heading(&mut editor, "level-2.scene.json"));

    // A material alone leaves no mark.
    let paint = |editor: &mut ComponentWorkspace, tint: [f32; 3], hash: &str| {
        let material = rot_scene::OpaqueMaterial {
            tint,
            ..beside(editor).scene().materials["grass"].clone()
        };
        let resolved = rot_scene::ResolvedMaterial {
            material,
            hash: hash.into(),
            instance: None,
            ancestors: Vec::new(),
        };
        editor.material_resolved.insert("grass".into(), resolved);
        editor.settle_open_scenes();
        assert_eq!(beside(editor).scene().materials["grass"].tint, tint);
    };
    paint(&mut editor, [0.1, 0.9, 0.1], "first");
    assert!(!beside(&editor).is_dirty());
    assert_eq!(suggestions(&editor, "level-2.scene.json"), 0);

    for (edits, color) in [(1, GOLD), (2, BLUE)] {
        edit_in_prefab_mode(&mut editor, COIN, "coin-visual", color);
        editor.settle_open_scenes();
        assert!(coins(beside(&editor).scene())
            .iter()
            .all(|(_, tint)| *tint == color));
        assert!(beside(&editor).only_refreshed());
        assert_eq!(beside(&editor).history_position(), (0, 0));
        assert_eq!(suggestions(&editor, "level-2.scene.json"), edits);
        assert!(heading(&mut editor, "level-2.scene.json*"));
    }
    paint(&mut editor, [0.9, 0.9, 0.1], "second");
    assert!(beside(&editor).only_refreshed());
    assert_eq!(fs::read(&file).unwrap(), before, "nothing is written early");

    // Save All writes it with the active scene.
    assert!(editor.save_open_scenes());
    assert!(!beside(&editor).is_dirty() && !editor.session.is_dirty());
    assert!(heading(&mut editor, "level-2.scene.json"));
    let saved = ComponentSession::open(&file).unwrap();
    assert_eq!(saved.scene(), beside(&editor).scene());
    // Settling again finds nothing new.
    editor.settle_open_scenes();
    assert!(!beside(&editor).is_dirty());
}

#[test]
fn an_outside_write_reloads_new_copies_but_not_an_edit() {
    let folder = temporary("prefab-outside-");
    let root = folder.path();
    let mut editor = two_levels(root);
    let file = root.join("level-2.scene.json");
    let text = fs::read_to_string(&file).unwrap();
    let outside = |name: &str| {
        let written = text.replacen("Fern Ledge", name, 1);
        assert_ne!(written, text);
        fs::write(&file, written).unwrap();
    };
    let named = |editor: &ComponentWorkspace, name: &str| {
        let objects = &beside(editor).scene().objects;
        objects.iter().any(|object| object.name == name)
    };
    edit_in_prefab_mode(&mut editor, COIN, "coin-visual", GOLD);
    editor.settle_open_scenes();
    assert!(heading(&mut editor, "level-2.scene.json*"));

    // The file's old links come with the other program's change.
    outside("Moss Ledge, Outside");
    editor.look_at_open_files();
    assert_eq!(editor.open_scenes.others[0].on_disk, OnDisk::Same);
    assert!(named(&editor, "Moss Ledge, Outside"));
    assert!(coins(beside(&editor).scene())
        .iter()
        .all(|(_, tint)| *tint == GOLD));
    assert!(beside(&editor).only_refreshed());
    assert!(heading(&mut editor, "level-2.scene.json*"));

    // With an edit of the creator's the file is not taken.
    let session = &mut editor.open_scenes.others[0].document.session;
    let mut mine = session.scene().objects[0].clone();
    mine.name = "Mine".into();
    session.put_object(session.revision(), mine).unwrap();
    outside("Peat Ledge, Later Outside");
    editor.look_at_open_files();
    assert_eq!(editor.open_scenes.others[0].on_disk, OnDisk::Changed(None));
    assert!(named(&editor, "Mine"));
    assert!(!named(&editor, "Peat Ledge, Later Outside"));
    // Nor is it written over, and the scene stays unsaved.
    let on_disk = fs::read(&file).unwrap();
    assert!(!editor.save_open_scenes());
    assert!(beside(&editor).is_dirty());
    assert_eq!(fs::read(&file).unwrap(), on_disk);
}

#[test]
fn a_scene_with_new_copies_keeps_its_mark_when_it_becomes_active() {
    let folder = temporary("prefab-switch-");
    let mut editor = two_levels(folder.path());
    edit_in_prefab_mode(&mut editor, COIN, "coin-visual", GOLD);
    editor.settle_open_scenes();
    assert!(editor.save());
    let level_1 = editor.path.clone();
    let number = editor.open_scenes.others[0].number();
    editor.activate_scene(number, None).unwrap();
    assert_eq!(editor.active_file(), "level-2.scene.json");
    assert!(editor.session.only_refreshed());
    assert!(editor.session.pin_opened().is_some());
    // What the Agent pane keeps for the file is still found.
    let kept = editor.agent_scene_key().unwrap();
    let on_disk = ComponentSession::open(&editor.path).unwrap();
    assert_eq!(kept.saved_digest, on_disk.saved_pin().unwrap().digest());
    let number = editor.open_scenes.number_of(&level_1).unwrap();
    editor.activate_scene(number, None).unwrap();
    assert!(beside(&editor).only_refreshed());
    assert!(heading(&mut editor, "level-2.scene.json*"));
}

#[test]
fn a_play_check_asks_to_save_new_copies_and_then_compares_as_usual() {
    let folder = temporary("prefab-check-");
    let root = folder.path();
    let mut editor = two_levels(root);
    let check = "level-1.scene.play-check.json";
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/rot-platformer");
    fs::copy(sample.join(check), root.join(check)).unwrap();
    let mut editor = open(root.join("level-3.scene.json"), &mut editor);
    edit_in_prefab_mode(&mut editor, COIN, "coin-visual", GOLD);
    let mut editor = open(root.join("level-1.scene.json"), &mut editor);
    assert!(editor.session.only_refreshed());
    editor.assets = Some(rot_assets::AssetStore::open_project(root).unwrap().0);
    let start = |editor: &mut ComponentWorkspace| {
        let args = serde_json::json!({
            "expected_session_token":"scene",
            "expected_revision":editor.session.revision().to_string(),
            "expected_asset_revision":
                editor.assets.as_ref().unwrap().revision().to_string(),
        });
        editor.component_play_check_command("scene", "play_check_start", &args)
    };
    let (_, why) = start(&mut editor).unwrap_err();
    assert!(why.starts_with("Save the scene"), "{why}");

    assert!(editor.save());
    let started = start(&mut editor).unwrap();
    let args = serde_json::json!({"operation_id":started["operation_id"]});
    let result = loop {
        let result = editor
            .component_play_check_command("scene", "play_check_inspect", &args)
            .unwrap();
        if result["state"] != "running" {
            break result;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    };
    // The saved check was made for the scene with the old coins.
    assert!(result.to_string().contains("stale"), "{result}");
}

#[test]
fn a_saved_prefab_edited_in_another_scene_updates_the_original() {
    let folder = temporary("prefab-return-");
    let root = folder.path();
    let a = root.join("a.scene.json");
    let b = root.join("b.scene.json");
    for (path, id) in [(&a, "scene-a"), (&b, "scene-b")] {
        ComponentScene::from_legacy(&rot_scene::Session::new(rot_scene::Scene::empty(id)).unwrap())
            .unwrap()
            .save_new(path)
            .unwrap();
    }
    let mut scene_a = ComponentWorkspace::new(a.clone(), ComponentSession::open(&a).unwrap());
    scene_a.command(Action::CreateCube);
    let original = scene_a.selection_anchor.clone().unwrap();
    let asset = scene_a.save_prefab(&original, None).unwrap();
    assert!(scene_a.save());
    let renderer = scene_a
        .session
        .scene()
        .objects
        .iter()
        .find(|object| object.id == original)
        .and_then(|object| {
            object
                .components
                .iter()
                .find(|c| matches!(c.kind, Component::MeshRenderer { .. }))
        })
        .unwrap()
        .id
        .clone();
    assert_ne!(tint(scene_a.session.scene(), &original, &renderer), GOLD);

    let mut scene_b = open(b.clone(), &mut scene_a);
    let placed = scene_b
        .place_prefab(&asset, None, Transform::default(), None)
        .unwrap();
    let linked = scene_b.session.scene().prefabs[&placed].source_hash.clone();
    let source_root = scene_b.session.scene().prefabs[&placed].source_root.clone();
    edit_in_prefab_mode(&mut scene_b, &asset, &source_root, GOLD);
    assert!(scene_b.save());
    let current = scene_b.prefab_library().resolve(&asset).unwrap().hash;
    assert_ne!(current, linked, "the prefab changed");
    let part = &scene_b.session.scene().prefabs[&placed].parts[&source_root];
    let placed_renderer = &part.components[&renderer];
    assert_eq!(
        tint(scene_b.session.scene(), &part.object, placed_renderer),
        GOLD
    );

    let back = open(a.clone(), &mut scene_b);
    let scene = back.session.scene();
    assert_eq!(scene.prefabs[&original].source_hash, current);
    assert_eq!(tint(scene, &original, &renderer), GOLD);
    assert!(back.session.only_refreshed());
    assert_eq!(back.session.history_position(), (0, 0));
}

/// Wall-clock time of a scene switch on the Canopy levels, for P5B-118's
/// before and after comparison. Run with `--ignored --nocapture`.
#[test]
#[ignore = "timing"]
fn time_scene_switch_on_canopy_levels() {
    let folder = temporary("prefab-timing-");
    let root = folder.path();
    platformer(root);
    let level_1 = root.join("level-1.scene.json");
    let level_2 = root.join("level-2.scene.json");
    let mut editor =
        ComponentWorkspace::new(level_1.clone(), ComponentSession::open(&level_1).unwrap());
    load_prefabs(&mut editor);
    let switch = |editor: &mut ComponentWorkspace, path: &std::path::PathBuf| {
        let session = ComponentSession::open(path).unwrap();
        let started = std::time::Instant::now();
        let next = ComponentWorkspace::open_in_project(path.clone(), session, Some(editor));
        let elapsed = started.elapsed();
        *editor = next;
        elapsed
    };
    let mut unchanged = Vec::new();
    for round in 0..10 {
        let path = if round % 2 == 0 { &level_2 } else { &level_1 };
        unchanged.push(switch(&mut editor, path).as_secs_f64() * 1000.0);
    }
    edit_in_prefab_mode(&mut editor, COIN, "coin-visual", GOLD);
    let changed = switch(&mut editor, &level_2).as_secs_f64() * 1000.0;
    eprintln!("open_in_project, prefab unchanged (ms): {unchanged:.1?}");
    eprintln!("open_in_project, after a coin edit (ms): {changed:.1}");
}

#[test]
fn prefab_mode_and_opening_a_scene_unlock_the_inspector() {
    let folder = temporary("inspector-lock-");
    let root = folder.path();
    platformer(root);
    let level_1 = root.join("level-1.scene.json");
    let mut editor =
        ComponentWorkspace::new(level_1.clone(), ComponentSession::open(&level_1).unwrap());
    load_prefabs(&mut editor);
    let first = editor.session.scene().objects[0].id.clone();
    editor.select(Some(first.clone()));
    assert!(editor.set_inspector_lock(true));

    editor.open_prefab_stage(COIN).unwrap();
    assert!(!editor.inspector_locked(), "entering Prefab Mode unlocks");
    assert!(editor.set_inspector_lock(true));
    editor.select(None);
    editor.leave_prefab_stage().unwrap();
    assert!(!editor.inspector_locked(), "leaving Prefab Mode unlocks");
    assert_eq!(editor.draft.as_ref().map(|draft| &draft.id), Some(&first));

    assert!(editor.set_inspector_lock(true));
    let opened = open(root.join("level-2.scene.json"), &mut editor);
    assert!(!opened.inspector_locked(), "another scene opens unlocked");
}

#[test]
fn a_prefab_edit_put_back_takes_the_mark_away_again() {
    let folder = temporary("prefab-put-back-");
    let mut editor = two_levels(folder.path());
    let before = beside(&editor).shared_scene();
    edit_in_prefab_mode(&mut editor, COIN, "coin-visual", GOLD);
    editor.settle_open_scenes();
    assert!(heading(&mut editor, "level-2.scene.json*"));
    assert_eq!(suggestions(&editor, "level-2.scene.json"), 1);

    editor.command(Action::Undo);
    editor.settle_open_scenes();
    assert_eq!(beside(&editor).scene(), &*before);
    assert!(!beside(&editor).is_dirty());
    assert!(heading(&mut editor, "level-2.scene.json"));
    assert_eq!(suggestions(&editor, "level-2.scene.json"), 1);

    editor.command(Action::Redo);
    editor.settle_open_scenes();
    assert!(beside(&editor).only_refreshed());
}

#[test]
fn a_material_after_a_prefab_is_no_edit_in_the_active_scene() {
    let folder = temporary("prefab-material-");
    let root = folder.path();
    platformer(root);
    let level_1 = root.join("level-1.scene.json");
    let mut first =
        ComponentWorkspace::new(level_1.clone(), ComponentSession::open(&level_1).unwrap());
    load_prefabs(&mut first);
    let paint = |editor: &mut ComponentWorkspace, tint: [f32; 3], hash: &str| {
        let resolved = rot_scene::ResolvedMaterial {
            material: rot_scene::OpaqueMaterial {
                tint,
                ..editor.session.scene().materials["grass"].clone()
            },
            hash: hash.into(),
            instance: None,
            ancestors: Vec::new(),
        };
        editor.material_resolved.insert("grass".into(), resolved);
        editor.material_refresh_pending = true;
        editor.reconcile_materials();
        assert_eq!(editor.session.scene().materials["grass"].tint, tint);
    };
    edit_in_prefab_mode(&mut first, COIN, "coin-visual", GOLD);
    let mut editor = open(root.join("level-2.scene.json"), &mut first);
    assert!(editor.session.only_refreshed());
    paint(&mut editor, [0.1, 0.9, 0.1], "first");
    assert!(editor.session.only_refreshed());
    assert!(editor.session.pin_opened().is_some(), "no Undo step");

    // Without a prefab's change it stays the Undo step it was.
    assert!(editor.save());
    paint(&mut editor, [0.9, 0.9, 0.1], "second");
    assert!(editor.session.is_dirty() && !editor.session.only_refreshed());
    assert_eq!(editor.session.history_position(), (1, 1));
}

/// All the text drawn with the pointer resting on the text `over`.
fn hovered(
    editor: &mut ComponentWorkspace,
    over: &str,
    mut draw: impl FnMut(&mut ComponentWorkspace, &mut egui::Ui),
) -> Vec<String> {
    fn texts(shape: &egui::Shape, found: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::Shape::Text(text) => {
                let rect = text.galley.rect.translate(text.pos.to_vec2());
                found.push((text.galley.text().to_owned(), rect));
            }
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| texts(shape, found)),
            _ => {}
        }
    }
    let ctx = egui::Context::default();
    editor_theme::configure(&ctx);
    ctx.all_styles_mut(|style| style.interaction.tooltip_delay = 0.0);
    let mut at = None;
    let mut found = Vec::new();
    for frame in 0..8 {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                time: Some(f64::from(frame) / 2.0),
                events: at.map(egui::Event::PointerMoved).into_iter().collect(),
                ..Default::default()
            },
            |ui| draw(editor, ui),
        );
        output.textures_delta.clear();
        found.clear();
        for clipped in &output.shapes {
            texts(&clipped.shape, &mut found);
        }
        if at.is_none() {
            let label = found.iter().find(|(text, _)| text.ends_with(over));
            at = label.map(|(_, rect)| rect.center());
        }
    }
    assert!(at.is_some(), "{over} is not drawn: {found:?}");
    found.into_iter().map(|(text, _)| text).collect()
}

#[test]
fn the_mark_says_why_when_the_pointer_rests_on_it() {
    let tip = Text::PrefabRefreshTip.plain();
    let says = |drawn: &[String]| drawn.iter().any(|text| text.contains(tip));
    let menu = |editor: &mut ComponentWorkspace, ui: &mut egui::Ui| {
        editor.menu_bar(ui, false, false);
    };
    let panel = |editor: &mut ComponentWorkspace, ui: &mut egui::Ui| {
        editor.hierarchy_panel(
            ui,
            super::super::component_dock::PaneEnv {
                blocked: false,
                transform_active: false,
                popup_was_open: false,
                build_open: false,
                asset_dialog: false,
                escape_pressed: false,
            },
        );
    };
    let folder = temporary("prefab-hover-");
    let mut editor = two_levels(folder.path());
    assert!(!says(&hovered(&mut editor, "level-2.scene.json", panel)));
    edit_in_prefab_mode(&mut editor, COIN, "coin-visual", GOLD);
    editor.settle_open_scenes();
    assert!(says(&hovered(&mut editor, "level-2.scene.json*", panel)));
    // The active scene has the creator's own edit: the mark without the line.
    assert!(!says(&hovered(&mut editor, "level-1*", menu)));
    assert!(editor.save());

    let number = editor.open_scenes.others[0].number();
    editor.activate_scene(number, None).unwrap();
    assert!(says(&hovered(&mut editor, "level-2*", menu)));
    assert!(editor.save());
    assert!(!says(&hovered(&mut editor, "level-2", menu)));
}

/// A sample whose copies are older than its prefabs would ask for a save as
/// soon as it is opened.
#[test]
fn no_sample_scene_opens_with_outdated_prefab_copies() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut folders = vec![examples];
    let mut checked = 0;
    let mut outdated = Vec::new();
    while let Some(folder) = folders.pop() {
        let mut scenes = Vec::new();
        for entry in fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path.to_string_lossy().ends_with(".scene.json") {
                scenes.push(path);
            }
        }
        scenes.retain(|path| {
            ComponentSession::open(path).is_ok_and(|scene| !scene.scene().prefabs.is_empty())
        });
        if scenes.is_empty() {
            continue;
        }
        let copy = temporary("prefab-samples-");
        copy_prefabs(&folder.join("Assets"), &copy.path().join("Assets"));
        for scene in scenes {
            let path = copy.path().join(scene.file_name().unwrap());
            fs::copy(&scene, &path).unwrap();
            let session = ComponentSession::open(&path).unwrap();
            let mut prior = ComponentWorkspace::new(path.clone(), session);
            load_prefabs(&mut prior);
            assert!(!prior.prefab_files.is_empty(), "{}", scene.display());
            if open(path, &mut prior).session.is_dirty() {
                outdated.push(scene);
            }
            checked += 1;
        }
    }
    assert!(checked > 0);
    assert!(outdated.is_empty(), "of {checked}: {outdated:?}");
}

fn copy_prefabs(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() {
            copy_prefabs(&path, &to.join(name));
        } else if name.ends_with(".prefab") || name.ends_with(".prefab.rotmeta") {
            fs::copy(&path, to.join(name)).unwrap();
        }
    }
}
