//! Rename, Duplicate and Delete go to the pane in use, and the build
//! shortcuts work from a focused control. Keys go through the whole window.
use super::*;
use crate::scene_editor::component_workspace::component_dock;
use crate::workspace::Action;
use egui::{Key, Modifiers};

const A: &str = "Assets/a.png";
const B: &str = "Assets/b.png";

/// Two textures, and an object that stays selected in the saved scene.
fn window() -> Rig {
    let mut rig = Rig::new(&[(A, png(1, 4)), (B, png(2, 4))]);
    rig.editor.command(Action::CreateEmpty);
    rig.editor.command(Action::Save);
    assert!(!rig.editor.session.is_dirty(), "{:?}", rig.editor.error);
    assert_eq!(rig.editor.selection.len(), 1);
    for _ in 0..3 {
        rig.frame(Pane::Window, Vec::new());
    }
    rig
}

fn key(rig: &mut Rig, key: Key, modifiers: Modifiers) {
    let event = |pressed| egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed,
        repeat: false,
        modifiers,
    };
    rig.frame(Pane::Window, vec![event(true)]);
    rig.frame(Pane::Window, vec![event(false)]);
    rig.frame(Pane::Window, Vec::new());
}

fn shows(rig: &mut Rig, name: &str) -> bool {
    rig.find(Pane::Window, name).is_some()
}

fn click(rig: &mut Rig, name: &str) {
    rig.click(Pane::Window, name, Modifiers::NONE);
}

fn focused(rig: &Rig) -> Option<&egui::accesskit::Node> {
    let id = rig.ctx.memory(|memory| memory.focused())?.accesskit_id();
    rig.nodes
        .iter()
        .find(|(node, _)| *node == id)
        .map(|(_, node)| node)
}

/// Press Tab until `wanted` has the keyboard.
#[track_caller]
fn tab_to(rig: &mut Rig, wanted: impl Fn(&egui::accesskit::Node) -> bool) {
    for _ in 0..400 {
        if focused(rig).is_some_and(&wanted) {
            return;
        }
        key(rig, Key::Tab, Modifiers::NONE);
    }
    panic!("Tab never reached the control, last on {:?}", focused(rig));
}

fn named(name: &str) -> impl Fn(&egui::accesskit::Node) -> bool + '_ {
    move |node| node.label().or(node.value()) == Some(name)
}

fn bind(rig: &mut Rig, action: Action, key: Key, ctrl: bool) {
    let bindings = &mut rig.editor.workspace.prefs.bindings;
    let binding = bindings
        .iter_mut()
        .find(|binding| binding.action == action)
        .unwrap();
    binding.key = Some(key);
    binding.ctrl = ctrl;
    binding.shift = false;
    binding.alt = false;
}

/// The files in Assets, without their settings files.
fn files(rig: &Rig) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(rig.dir.path().join("Assets"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| !name.ends_with(".rotmeta"))
        .collect();
    names.sort();
    names
}

/// The scene and its history, which an asset command leaves alone.
fn scene(rig: &Rig) -> (ComponentScene, (usize, usize)) {
    let session = &rig.editor.session;
    (session.scene().clone(), session.history_position())
}

#[test]
fn rename_goes_to_the_clicked_asset_and_keeps_its_id() {
    let mut rig = window();
    let before = scene(&rig);
    let id = rig.id(A);
    click(&mut rig, "a.png");
    assert_eq!(rig.primary().as_deref(), Some(A));

    key(&mut rig, Key::F2, Modifiers::NONE);
    assert!(shows(&mut rig, "Rename Asset"));
    assert!(rig.editor.hierarchy_rename.is_none());
    key(&mut rig, Key::Escape, Modifiers::NONE);
    assert!(!rig.editor.asset_browser.file_dialog_open());
    assert_eq!(files(&rig), ["a.png", "b.png"]);

    // The asset still has the keys after Escape.
    key(&mut rig, Key::F2, Modifiers::NONE);
    rig.frame(Pane::Window, vec![egui::Event::Text("wall".into())]);
    key(&mut rig, Key::Enter, Modifiers::NONE);
    rig.until("the new name", |editor| {
        editor.asset_browser.row_id_for("Assets/wall.png").is_some()
    });
    assert_eq!(rig.id("Assets/wall.png"), id);
    assert_eq!(files(&rig), ["b.png", "wall.png"]);
    assert_eq!(scene(&rig), before);
}

#[test]
fn delete_goes_to_the_asset_tab_reached() {
    let mut rig = window();
    let before = scene(&rig);
    // Another asset is the selected one: the marked one is meant.
    click(&mut rig, "a.png");
    tab_to(&mut rig, named("b.png"));
    key(&mut rig, Key::Delete, Modifiers::NONE);
    assert!(shows(&mut rig, "Delete Asset"));
    assert!(shows(&mut rig, B));
    assert!(rig.editor.asset_browser.project_uses.is_some());

    // Escape gives the keyboard back to the tile, so the same asset is meant.
    key(&mut rig, Key::Escape, Modifiers::NONE);
    assert!(!rig.editor.asset_browser.file_dialog_open());
    assert_eq!(files(&rig), ["a.png", "b.png"]);
    assert!(focused(&rig).is_some_and(named("b.png")));
    key(&mut rig, Key::Delete, Modifiers::NONE);
    assert!(shows(&mut rig, B));

    // Enter answers only from a focused button, and not the tile behind.
    key(&mut rig, Key::Enter, Modifiers::NONE);
    assert!(rig.editor.asset_browser.file_dialog_open());
    assert_eq!(rig.primary().as_deref(), Some(A));
    tab_to(&mut rig, named("Move to Trash"));
    key(&mut rig, Key::Enter, Modifiers::NONE);
    let file = rig.dir.path().join(B);
    rig.until("the trash", |editor| {
        !editor.asset_worker_busy() && !file.exists()
    });
    assert_eq!(files(&rig), ["a.png"]);
    let trashed = fs::read_dir(rig.dir.path().join(".rot-trash"))
        .unwrap()
        .any(|folder| folder.unwrap().path().join("b.png").is_file());
    assert!(trashed);
    assert_eq!(scene(&rig), before);
}

#[test]
fn a_remapped_duplicate_copies_the_asset_once() {
    let mut rig = window();
    let before = scene(&rig);
    bind(&mut rig, Action::Duplicate, Key::J, true);
    click(&mut rig, "a.png");
    key(&mut rig, Key::D, Modifiers::CTRL);
    assert!(!rig.editor.asset_worker_busy());
    key(&mut rig, Key::J, Modifiers::CTRL);
    rig.until("the copy", |editor| {
        !editor.asset_worker_busy() && editor.asset_browser.visible_sources().len() == 3
    });
    assert_eq!(files(&rig).len(), 3);
    assert_eq!(scene(&rig), before);

    // Enter on a tile stays the tile's, whatever it is bound to.
    bind(&mut rig, Action::Duplicate, Key::Enter, false);
    tab_to(&mut rig, named("b.png"));
    key(&mut rig, Key::Enter, Modifiers::NONE);
    rig.settle();
    assert_eq!(rig.primary().as_deref(), Some(B));
    assert_eq!(files(&rig).len(), 3);
    assert_eq!(scene(&rig), before);
}

#[test]
fn a_refused_asset_command_never_reaches_the_object() {
    let mut rig = window();
    let before = scene(&rig);
    let refused = |rig: &mut Rig, why: &str| {
        for (code, modifiers) in [
            (Key::F2, Modifiers::NONE),
            (Key::D, Modifiers::CTRL),
            (Key::Delete, Modifiers::NONE),
        ] {
            rig.editor.error = None;
            key(rig, code, modifiers);
            assert!(rig.editor.error.is_some(), "{why}: {code:?}");
            assert!(!rig.editor.asset_browser.file_dialog_open(), "{why}");
            assert!(!rig.editor.asset_worker_busy(), "{why}: {code:?}");
            assert!(rig.editor.hierarchy_rename.is_none(), "{why}");
            assert_eq!(scene(rig), before, "{why}: {code:?}");
        }
    };
    click(&mut rig, "a.png");
    rig.click(Pane::Window, "b.png", CTRL);
    assert_eq!(rig.selected().len(), 2);
    refused(&mut rig, "several");

    // The Inspector shows the asset, so Delete there must not take the object.
    click(&mut rig, "a.png");
    rig.press(
        Pane::Window,
        "Import Settings",
        egui::PointerButton::Primary,
        Modifiers::NONE,
    );
    refused(&mut rig, "the Inspector");

    // The file is gone. An imported one is still listed, as missing.
    click(&mut rig, "a.png");
    fs::remove_file(rig.dir.path().join(A)).unwrap();
    rig.editor.command(Action::RefreshAssets);
    rig.until("the missing file", |editor| {
        let id = editor.asset_browser.row_id_for(A).unwrap();
        !editor.asset_browser.can_label(&[id])
    });
    refused(&mut rig, "a missing file");

    // One that never imported leaves the list while it is the selected one.
    let odd = rig.dir.path().join("Assets/odd.material.json");
    fs::write(&odd, b"{").unwrap();
    rig.editor.command(Action::RefreshAssets);
    let listed = |editor: &ComponentWorkspace| {
        let files = editor.asset_browser.visible_sources();
        files.iter().any(|file| file == "Assets/odd.material.json")
    };
    rig.until("the broken file", listed);
    click(&mut rig, "odd.material.json");
    assert!(rig.primary().is_some());
    fs::remove_file(&odd).unwrap();
    rig.editor.command(Action::RefreshAssets);
    rig.until("the removed row", |editor| !listed(editor));
    refused(&mut rig, "a removed asset");
    assert_eq!(files(&rig), ["b.png"]);
}

#[test]
fn the_hierarchy_and_scene_keep_their_keys_beside_a_selected_asset() {
    let mut rig = window();
    let before = rig.editor.session.scene().clone();
    click(&mut rig, "a.png");
    for pane in [component_dock::Pane::Hierarchy, component_dock::Pane::Scene] {
        let focus = |rig: &mut Rig| {
            if pane == component_dock::Pane::Hierarchy {
                rig.editor.hierarchy_focus = Some((0, false));
            } else {
                // A press that selects nothing.
                let pos = component_dock::pane_rect_for_test(&rig.editor, pane).center();
                rig.frame(Pane::Window, vec![egui::Event::PointerMoved(pos)]);
                for pressed in [true, false] {
                    rig.frame(
                        Pane::Window,
                        vec![egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Middle,
                            pressed,
                            modifiers: Modifiers::NONE,
                        }],
                    );
                }
            }
            for _ in 0..2 {
                rig.frame(Pane::Window, Vec::new());
            }
        };
        // The keyboard moves there and the asset stays selected.
        focus(&mut rig);
        assert_eq!(rig.primary().as_deref(), Some(A), "{pane:?}");
        key(&mut rig, Key::D, Modifiers::CTRL);
        assert_eq!(
            rig.editor.session.scene().objects.len(),
            before.objects.len() + 1,
            "{pane:?}"
        );
        rig.editor.command(Action::Undo);
        assert_eq!(rig.editor.session.scene(), &before);
        let object = before.objects[0].id.clone();
        rig.editor.select(Some(object));
        click(&mut rig, "a.png");
        focus(&mut rig);
        key(&mut rig, Key::Delete, Modifiers::NONE);
        assert!(rig.editor.session.scene().objects.is_empty(), "{pane:?}");
        rig.editor.command(Action::Undo);
        assert_eq!(rig.editor.session.scene(), &before);
        rig.editor.select(Some(before.objects[0].id.clone()));
        click(&mut rig, "a.png");
    }
    rig.editor.hierarchy_focus = Some((0, false));
    rig.frame(Pane::Window, Vec::new());
    rig.frame(Pane::Window, Vec::new());
    key(&mut rig, Key::F2, Modifiers::NONE);
    assert!(rig.editor.hierarchy_rename.is_some());
    assert!(!rig.editor.asset_browser.file_dialog_open());
    assert_eq!(files(&rig), ["a.png", "b.png"]);
}

#[test]
fn closing_assets_gives_up_the_keys() {
    let mut rig = window();
    let before = scene(&rig);
    click(&mut rig, "a.png");
    rig.editor.hide_pane(component_dock::Pane::Assets);
    rig.frame(Pane::Window, Vec::new());
    key(&mut rig, Key::Delete, Modifiers::NONE);
    assert!(!rig.editor.asset_browser.file_dialog_open());
    assert_eq!(scene(&rig), before);
    // Choosing the object again gives it the keys.
    let object = before.0.objects[0].id.clone();
    rig.editor.select(Some(object));
    key(&mut rig, Key::Delete, Modifiers::NONE);
    assert!(rig.editor.session.scene().objects.is_empty());
}

/// The file the open Delete dialog is about.
fn deleting(rig: &Rig) -> Option<String> {
    let browser = &rig.editor.asset_browser;
    let uses = browser.project_uses.as_ref()?;
    browser.file_dialog_open().then(|| uses.source.clone())
}

/// Choose an item of the Edit menu with the pointer.
fn edit_menu(rig: &mut Rig, label: &str) {
    click(rig, "Edit");
    rig.frame(Pane::Window, Vec::new());
    let name = rig
        .nodes
        .iter()
        .filter_map(|(_, node)| node.label().or(node.value()))
        .find(|name| name.starts_with(label))
        .unwrap()
        .to_owned();
    click(rig, &name);
    rig.frame(Pane::Window, Vec::new());
}

/// Run a command from the command palette by its name.
fn palette(rig: &mut Rig, name: &str) {
    key(rig, Key::K, Modifiers::CTRL);
    rig.frame(Pane::Window, vec![egui::Event::Text(name.into())]);
    key(rig, Key::Enter, Modifiers::NONE);
}

#[test]
fn the_edit_menu_acts_on_the_asset_in_use() {
    let mut rig = window();
    let before = scene(&rig);
    click(&mut rig, "a.png");
    edit_menu(&mut rig, "Rename");
    assert!(shows(&mut rig, "Rename Asset"));
    key(&mut rig, Key::Escape, Modifiers::NONE);
    edit_menu(&mut rig, "Delete");
    assert!(shows(&mut rig, "Delete Asset"));
    assert!(shows(&mut rig, A));
    key(&mut rig, Key::Escape, Modifiers::NONE);
    // So does the command palette.
    palette(&mut rig, "Rename");
    assert!(shows(&mut rig, "Rename Asset"));
    key(&mut rig, Key::Escape, Modifiers::NONE);
    edit_menu(&mut rig, "Duplicate");
    rig.until("the copy", |editor| {
        !editor.asset_worker_busy() && editor.asset_browser.visible_sources().len() == 3
    });
    assert_eq!(scene(&rig), before);
}

#[test]
fn the_edit_menu_and_palette_act_on_the_outlined_tile() {
    for run in [edit_menu, palette] {
        let mut rig = window();
        let before = scene(&rig);
        // One asset is selected and another has the outline.
        click(&mut rig, "a.png");
        tab_to(&mut rig, named("b.png"));
        run(&mut rig, "Delete");
        assert!(shows(&mut rig, "Delete Asset"));
        assert_eq!(deleting(&rig).as_deref(), Some(B));
        // The outline comes back, so the next command means it too.
        key(&mut rig, Key::Escape, Modifiers::NONE);
        assert!(focused(&rig).is_some_and(named("b.png")));
        run(&mut rig, "Duplicate");
        rig.until("the copy", |editor| {
            !editor.asset_worker_busy() && editor.asset_browser.visible_sources().len() == 3
        });
        let copies = files(&rig);
        assert_eq!(
            copies.iter().filter(|name| name.starts_with('b')).count(),
            2
        );
        assert_eq!(scene(&rig), before);

        // With the outline gone the selected asset is meant again.
        tab_to(&mut rig, named("b.png"));
        key(&mut rig, Key::Escape, Modifiers::NONE);
        assert!(focused(&rig).is_none());
        key(&mut rig, Key::Delete, Modifiers::NONE);
        assert_eq!(deleting(&rig).as_deref(), Some(A));
        key(&mut rig, Key::Escape, Modifiers::NONE);

        // Also after a menu that was closed without a choice.
        tab_to(&mut rig, named("b.png"));
        click(&mut rig, "Edit");
        key(&mut rig, Key::Escape, Modifiers::NONE);
        key(&mut rig, Key::Delete, Modifiers::NONE);
        assert_eq!(deleting(&rig).as_deref(), Some(A));
    }
}

#[test]
fn a_disabled_edit_menu_item_says_why() {
    let mut rig = window();
    click(&mut rig, "a.png");
    rig.click(Pane::Window, "b.png", CTRL);
    click(&mut rig, "Edit");
    rig.frame(Pane::Window, Vec::new());
    let (name, pos) = rig
        .nodes
        .iter()
        .filter_map(|(_, node)| Some((node.label()?, node.bounds()?)))
        .find(|(name, _)| name.starts_with("Duplicate"))
        .map(|(name, at)| {
            let middle = egui::pos2(
                ((at.x0 + at.x1) / 2.0) as f32,
                ((at.y0 + at.y1) / 2.0) as f32,
            );
            (name.to_owned(), middle)
        })
        .unwrap();
    rig.frame(Pane::Window, vec![egui::Event::PointerMoved(pos)]);
    // Longer than the delay before a tip.
    let shown = (0..120).any(|_| shows(&mut rig, Text::AssetsSelectedNoCommand.plain()));
    assert!(shown, "no reason on {name}");
}

#[test]
fn the_menus_show_the_configured_keys_and_turn_off_for_several_assets() {
    let mut rig = window();
    bind(&mut rig, Action::Rename, Key::F7, false);
    let items = |rig: &Rig, label: &str| -> Vec<(String, bool)> {
        rig.nodes
            .iter()
            .filter_map(|(_, node)| Some((node.label()?.to_owned(), node.is_disabled())))
            .filter(|(name, _)| name.starts_with(label))
            .collect()
    };
    rig.press(
        Pane::Window,
        "a.png",
        egui::PointerButton::Secondary,
        Modifiers::NONE,
    );
    rig.frame(Pane::Window, Vec::new());
    for (label, keys) in [
        ("Rename…", "F7"),
        ("Duplicate", "Ctrl+D"),
        ("Delete…", "Del"),
    ] {
        let items = items(&rig, label);
        assert!(
            items.iter().any(|(name, off)| name.contains(keys) && !off),
            "{label}: {items:?}"
        );
    }
    // The open menu keeps the keys.
    let before = scene(&rig);
    key(&mut rig, Key::Delete, Modifiers::NONE);
    assert!(!rig.editor.asset_browser.file_dialog_open());
    assert_eq!(scene(&rig), before);
    key(&mut rig, Key::Escape, Modifiers::NONE);

    click(&mut rig, "a.png");
    rig.click(Pane::Window, "b.png", CTRL);
    click(&mut rig, "Edit");
    rig.frame(Pane::Window, Vec::new());
    for label in ["Rename", "Duplicate", "Delete"] {
        let items = items(&rig, label);
        assert!(
            !items.is_empty() && items.iter().all(|(_, off)| *off),
            "{items:?}"
        );
    }
}

#[test]
fn build_shortcuts_work_from_a_focused_inspector_checkbox() {
    let mut rig = window();
    let object = rig.editor.session.scene().objects[0].id.clone();
    rig.editor.select(Some(object));
    bind(&mut rig, Action::BuildAndRun, Key::B, true);
    let right =
        component_dock::pane_rect_for_test(&rig.editor, component_dock::Pane::Inspector).left();
    let checkbox = |node: &egui::accesskit::Node| {
        node.role() == egui::accesskit::Role::CheckBox
            && node
                .bounds()
                .is_some_and(|bounds| bounds.x0 as f32 >= right)
    };
    let shift = Modifiers::CTRL | Modifiers::SHIFT;
    for (code, modifiers, run) in [(Key::E, shift, false), (Key::B, Modifiers::CTRL, true)] {
        tab_to(&mut rig, checkbox);
        key(&mut rig, code, modifiers);
        assert!(rig.editor.build.is_open(), "{code:?}");
        assert_eq!(rig.editor.build.prefers_run(), run);
        key(&mut rig, Key::Escape, Modifiers::NONE);
        assert!(!rig.editor.build.is_open(), "it opened once");
    }

    // With unsaved changes the usual question comes first. Save and Undo
    // work from the same control.
    rig.editor.command(Action::CreateEmpty);
    let changed = rig.editor.session.scene().clone();
    tab_to(&mut rig, checkbox);
    key(&mut rig, Key::B, Modifiers::CTRL);
    assert_eq!(rig.editor.build_after_save, Some(Action::BuildAndRun));
    key(&mut rig, Key::Escape, Modifiers::NONE);
    assert_eq!(rig.editor.build_after_save, None);
    tab_to(&mut rig, checkbox);
    key(&mut rig, Key::S, Modifiers::CTRL);
    assert!(!rig.editor.session.is_dirty());
    key(&mut rig, Key::Z, Modifiers::CTRL);
    assert_ne!(rig.editor.session.scene(), &changed);
    key(&mut rig, Key::Z, shift);
    assert_eq!(rig.editor.session.scene(), &changed);

    // A text field and an open popup keep their keys.
    // Undo took the new object, and the selection with it.
    let object = rig.editor.session.scene().objects[0].id.clone();
    rig.editor.select(Some(object));
    tab_to(&mut rig, |node| {
        node.role() == egui::accesskit::Role::TextInput
            && node
                .bounds()
                .is_some_and(|bounds| bounds.x0 as f32 >= right)
    });
    key(&mut rig, Key::E, shift);
    assert!(!rig.editor.build.is_open() && rig.editor.build_after_save.is_none());
    tab_to(&mut rig, checkbox);
    egui::Popup::open_id(&rig.ctx, egui::Id::unique("build-keys-test-popup"));
    key(&mut rig, Key::E, shift);
    assert!(!rig.editor.build.is_open() && rig.editor.build_after_save.is_none());
    egui::Popup::close_all(&rig.ctx);
    rig.frame(Pane::Window, Vec::new());
    tab_to(&mut rig, checkbox);
    key(&mut rig, Key::P, Modifiers::CTRL);
    assert!(rig.editor.runtime.in_play_mode());
}
