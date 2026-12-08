//! Maximize Panel and saved layouts (P5B-168), on the dock test rig.
use super::tests::{button, pane_rect, Rig};
use super::*;

fn shift_space() -> egui::Event {
    egui::Event::Key {
        key: egui::Key::Space,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::SHIFT,
    }
}

/// `layout.json` with the hidden set sorted (it is a hash set).
fn arrangement(tree: &Tree<Pane>) -> serde_json::Value {
    let mut value = serde_json::to_value(tree).unwrap();
    if let Some(serde_json::Value::Array(hidden)) = value.pointer_mut("/tiles/invisible") {
        hidden.sort_by_key(|tile| tile.as_u64());
    }
    value
}

fn settle(rig: &mut Rig, editor: &mut ComponentWorkspace) {
    for _ in 0..3 {
        rig.frame(editor, vec![]);
    }
}

/// Panes laid out in the tree drawn this frame.
fn drawn_panes(editor: &ComponentWorkspace) -> Vec<Pane> {
    Pane::ALL
        .into_iter()
        .filter(|pane| editor.pane_drawn(*pane))
        .collect()
}

#[test]
fn shift_space_over_inspector_maximizes_it_and_again_restores_the_same_arrangement() {
    let mut rig = Rig::new();
    let mut editor = rig.editor();
    assert_eq!(
        editor.workspace.shortcut_hint(Action::MaximizePanel),
        "Shift+Space"
    );
    settle(&mut rig, &mut editor);
    editor.hide_pane(Pane::Console);
    settle(&mut rig, &mut editor);
    let layout = layout_path(Some(&rig.state())).unwrap();
    let bytes = std::fs::read(&layout).expect("written when Console closed");
    let before = arrangement(editor.dock.as_ref().unwrap());
    let inspector = pane_rect(&editor, Pane::Inspector);

    rig.frame(
        &mut editor,
        vec![egui::Event::PointerMoved(inspector.center()), shift_space()],
    );
    settle(&mut rig, &mut editor);
    assert_eq!(editor.dock_layouts.maximized_pane(), Some(Pane::Inspector));
    assert_eq!(drawn_panes(&editor), vec![Pane::Inspector]);
    let copy = editor.dock_layouts.tree.as_ref().expect("drawn copy");
    let filled = copy
        .tiles
        .rect(tile_of(copy, Pane::Inspector).unwrap())
        .unwrap();
    assert!(filled.width() > inspector.width() * 2.0, "{filled:?}");
    assert!(!editor.live_views().contains(&rot_render::ViewKey::Scene));
    // Showing the maximized pane again keeps it maximized.
    editor.show_pane(Pane::Inspector, false);
    assert_eq!(editor.dock_layouts.maximized_pane(), Some(Pane::Inspector));
    assert_eq!(std::fs::read(&layout).unwrap(), bytes);

    // The pointer is still over the filled Inspector; the shortcut restores.
    rig.frame(
        &mut editor,
        vec![egui::Event::PointerMoved(filled.center()), shift_space()],
    );
    settle(&mut rig, &mut editor);
    assert_eq!(editor.dock_layouts.maximized_pane(), None);
    assert_eq!(arrangement(editor.dock.as_ref().unwrap()), before);
    assert_eq!(pane_rect(&editor, Pane::Inspector), inspector);
    assert!(editor.live_views().contains(&rot_render::ViewKey::Scene));
    assert_eq!(
        std::fs::read(&layout).unwrap(),
        bytes,
        "layout.json untouched"
    );
}

#[test]
fn maximize_is_blocked_in_a_text_field_and_uses_keyboard_focus_without_a_pointer() {
    let mut rig = Rig::new();
    let mut editor = rig.editor();
    settle(&mut rig, &mut editor);
    let inspector = pane_rect(&editor, Pane::Inspector);
    // Ctrl+F puts keyboard focus in the Hierarchy search field.
    editor.command(Action::FindObjects);
    settle(&mut rig, &mut editor);
    assert!(rig.ctx.text_edit_focused(), "the search field has focus");
    rig.frame(
        &mut editor,
        vec![egui::Event::PointerMoved(inspector.center()), shift_space()],
    );
    settle(&mut rig, &mut editor);
    assert_eq!(editor.dock_layouts.maximized_pane(), None, "text field");

    // A focused control that is not a text field does not block it, and
    // without a pointer the focused pane is the target.
    rig.ctx.memory_mut(|memory| {
        if let Some(id) = memory.focused() {
            memory.surrender_focus(id);
        }
    });
    // Console's first control is a button.
    editor.show_pane(Pane::Console, true);
    settle(&mut rig, &mut editor);
    let focused = rig.ctx.memory(|memory| memory.focused());
    assert!(focused.is_some() && !rig.ctx.text_edit_focused());
    rig.frame(&mut editor, vec![egui::Event::PointerGone, shift_space()]);
    settle(&mut rig, &mut editor);
    assert_eq!(editor.dock_layouts.maximized_pane(), Some(Pane::Console));
    // The copy keeps the pane's widget ids, so focus stays where it was.
    assert_eq!(rig.ctx.memory(|memory| memory.focused()), focused);
    rig.frame(&mut editor, vec![shift_space()]);
    settle(&mut rig, &mut editor);
    assert_eq!(editor.dock_layouts.maximized_pane(), None);
    assert_eq!(rig.ctx.memory(|memory| memory.focused()), focused);
}

/// Accessible labels and bounds of everything drawn in one frame.
fn labelled_frame(
    rig: &mut Rig,
    editor: &mut ComponentWorkspace,
    events: Vec<egui::Event>,
) -> Vec<(String, egui::Rect)> {
    rig.time += 1.0 / 60.0;
    let mut output = rig.ctx.run_ui(
        egui::RawInput {
            focused: true,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            time: Some(rig.time),
            events,
            ..Default::default()
        },
        |ui| {
            editor.show_workspace(ui, true);
        },
    );
    output.textures_delta.clear();
    output
        .platform_output
        .accesskit_update
        .map(|update| {
            update
                .nodes
                .iter()
                .filter_map(|(_, node)| {
                    let bounds = node.bounds()?;
                    Some((
                        node.label()?.to_owned(),
                        egui::Rect::from_min_max(
                            egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
                            egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
                        ),
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn secondary(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

/// Right-click the Inspector tab and choose the item starting with `item`.
fn tab_menu_choose(rig: &mut Rig, editor: &mut ComponentWorkspace, item: &str) {
    let tree = editor.drawn_tree().unwrap();
    let tile = tile_of(tree, Pane::Inspector).unwrap();
    let tab = rig
        .ctx
        .read_response(tile.egui_id(tree.id()))
        .expect("Inspector tab")
        .rect
        .center();
    rig.frame(
        editor,
        vec![egui::Event::PointerMoved(tab), secondary(tab, true)],
    );
    rig.frame(editor, vec![secondary(tab, false)]);
    let mut found = None;
    for _ in 0..3 {
        found = labelled_frame(rig, editor, vec![])
            .into_iter()
            .find(|(label, _)| label.starts_with(item));
        if found.is_some() {
            break;
        }
    }
    let (label, rect) = found.unwrap_or_else(|| panic!("the tab menu offers {item}"));
    assert!(label.contains("Shift+Space"), "shows the shortcut: {label}");
    let at = rect.center();
    rig.frame(
        editor,
        vec![egui::Event::PointerMoved(at), button(at, true)],
    );
    rig.frame(editor, vec![button(at, false)]);
    settle(rig, editor);
}

#[test]
fn a_tabs_secondary_click_menu_offers_maximize_then_restore() {
    let mut rig = Rig::new();
    let mut editor = rig.editor();
    rig.ctx.enable_accesskit();
    settle(&mut rig, &mut editor);
    tab_menu_choose(&mut rig, &mut editor, "Maximize");
    assert_eq!(editor.dock_layouts.maximized_pane(), Some(Pane::Inspector));
    assert_eq!(drawn_panes(&editor), vec![Pane::Inspector]);
    tab_menu_choose(&mut rig, &mut editor, "Restore");
    assert_eq!(editor.dock_layouts.maximized_pane(), None);
    assert!(editor.pane_drawn(Pane::Scene));
}

#[test]
fn showing_console_from_window_while_maximized_restores_and_shows_it() {
    let mut rig = Rig::new();
    let mut editor = rig.editor();
    settle(&mut rig, &mut editor);
    editor.hide_pane(Pane::Console);
    settle(&mut rig, &mut editor);
    editor.maximize_pane(Pane::Inspector);
    settle(&mut rig, &mut editor);
    assert_eq!(drawn_panes(&editor), vec![Pane::Inspector]);
    editor.command(Action::ToggleConsole);
    settle(&mut rig, &mut editor);
    assert_eq!(editor.dock_layouts.maximized_pane(), None);
    assert!(editor.pane_drawn(Pane::Console) && editor.pane_drawn(Pane::Inspector));

    // Switching or resetting the layout restores first too.
    for action in [Action::LayoutSideBySide, Action::ResetLayout] {
        editor.maximize_pane(Pane::Hierarchy);
        settle(&mut rig, &mut editor);
        assert_eq!(editor.dock_layouts.maximized_pane(), Some(Pane::Hierarchy));
        editor.command(action);
        assert_eq!(editor.dock_layouts.maximized_pane(), None, "{action:?}");
        settle(&mut rig, &mut editor);
    }
}

#[test]
fn a_manual_maximize_wins_over_maximize_on_play_and_survives_stop() {
    let mut rig = Rig::new();
    let mut editor = rig.editor();
    editor.workspace.prefs.maximize_on_play = true;
    settle(&mut rig, &mut editor);
    let wait =
        |rig: &mut Rig, editor: &mut ComponentWorkspace, ready: fn(&ComponentWorkspace) -> bool| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while !ready(editor) {
                assert!(
                    std::time::Instant::now() < deadline,
                    "{}",
                    editor.runtime.status
                );
                std::thread::sleep(std::time::Duration::from_millis(2));
                rig.frame(editor, vec![]);
            }
        };
    editor.maximize_pane(Pane::Inspector);
    settle(&mut rig, &mut editor);
    editor.command(Action::Play);
    wait(&mut rig, &mut editor, |editor| editor.runtime.is_playing());
    settle(&mut rig, &mut editor);
    assert_eq!(drawn_panes(&editor), vec![Pane::Inspector]);
    assert!(!editor.game_view_active());

    editor.command(Action::Play);
    wait(&mut rig, &mut editor, |editor| {
        !editor.runtime.in_play_mode()
    });
    settle(&mut rig, &mut editor);
    assert_eq!(editor.dock_layouts.maximized_pane(), Some(Pane::Inspector));
    assert_eq!(drawn_panes(&editor), vec![Pane::Inspector]);

    // Restored, Maximize on Play applies again.
    editor.command(Action::MaximizePanel);
    editor.command(Action::Play);
    wait(&mut rig, &mut editor, |editor| editor.runtime.is_playing());
    settle(&mut rig, &mut editor);
    assert_eq!(drawn_panes(&editor), vec![Pane::Game]);
    editor.command(Action::Play);
    wait(&mut rig, &mut editor, |editor| {
        !editor.runtime.in_play_mode()
    });
}

#[test]
fn a_saved_layout_applies_survives_a_reopen_and_can_be_deleted() {
    let mut rig = Rig::new();
    let mut editor = rig.editor();
    settle(&mut rig, &mut editor);
    editor.save_named_layout(" Wide ").unwrap();
    editor.hide_pane(Pane::Console);
    settle(&mut rig, &mut editor);
    assert!(!editor.pane_visible(Pane::Console));
    assert_eq!(editor.dock_layouts.saved[0].name, "Wide", "trimmed");
    editor.apply_saved_layout(0);
    settle(&mut rig, &mut editor);
    assert!(editor.pane_visible(Pane::Console), "Console is back");
    assert_eq!(editor.active_layout, LayoutKind::Default);

    editor.hide_pane(Pane::Console);
    settle(&mut rig, &mut editor);
    drop(editor);
    let mut reopened = rig.editor();
    settle(&mut rig, &mut reopened);
    assert!(!reopened.pane_visible(Pane::Console));
    let names: Vec<_> = reopened
        .dock_layouts
        .saved
        .iter()
        .map(|layout| layout.name.clone())
        .collect();
    assert_eq!(names, ["Wide"]);
    reopened.apply_saved_layout(0);
    settle(&mut rig, &mut reopened);
    assert!(reopened.pane_visible(Pane::Console), "after a reopen");
    // The built-in items keep working after a saved layout is applied.
    reopened.command(Action::LayoutSideBySide);
    assert_eq!(reopened.active_layout, LayoutKind::SideBySide);
    reopened.command(Action::LayoutDefault);
    assert!(reopened.pane_visible(Pane::Console));

    reopened.delete_saved_layout(0);
    assert!(reopened.dock_layouts.saved.is_empty());
    drop(reopened);
    let mut again = rig.editor();
    settle(&mut rig, &mut again);
    assert!(again.dock_layouts.saved.is_empty(), "deleted for good");
    assert_eq!(again.console.count(crate::console::Level::Warning), 0);
}

#[test]
fn a_damaged_saved_layout_gives_one_warning_and_the_rest_load() {
    let mut rig = Rig::new();
    let mut editor = rig.editor();
    settle(&mut rig, &mut editor);
    editor.hide_pane(Pane::Hierarchy);
    settle(&mut rig, &mut editor);
    editor.save_named_layout("Wide").unwrap();
    drop(editor);
    let layout = layout_path(Some(&rig.state())).unwrap();
    let mut value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&layout).unwrap()).unwrap();
    let good = value["custom"][0].clone();
    value["custom"] = serde_json::json!([
        {"name": "Broken", "tree": {"tiles": "not a tree"}},
        good,
        {"name": "wide", "tree": good["tree"]},
    ]);
    std::fs::write(&layout, value.to_string()).unwrap();

    let mut reopened = rig.editor();
    settle(&mut rig, &mut reopened);
    assert_eq!(reopened.console.count(crate::console::Level::Warning), 1);
    assert!(reopened.layout_loaded, "the built-in layouts loaded");
    assert!(!reopened.pane_visible(Pane::Hierarchy), "from the file");
    let names: Vec<_> = reopened
        .dock_layouts
        .saved
        .iter()
        .map(|layout| layout.name.as_str())
        .collect();
    assert_eq!(names, ["Wide"]);
}

#[test]
fn saving_refuses_an_empty_name_a_long_name_and_a_17th_layout() {
    let mut rig = Rig::new();
    let mut editor = rig.editor();
    settle(&mut rig, &mut editor);
    assert_eq!(editor.save_named_layout("   "), Err(Text::LayoutNameEmpty));
    assert_eq!(
        editor.save_named_layout(&"x".repeat(41)),
        Err(Text::LayoutNameTooLong)
    );
    editor.save_named_layout(&"x".repeat(40)).unwrap();
    for n in 1..dock_layouts::MAX_SAVED_LAYOUTS {
        editor.save_named_layout(&format!("Layout {n}")).unwrap();
    }
    assert_eq!(editor.dock_layouts.saved.len(), 16);
    assert_eq!(editor.save_named_layout("One More"), Err(Text::LayoutLimit));
    // An existing name, in any case, is replaced, even at the limit.
    editor.hide_pane(Pane::Console);
    editor.save_named_layout("layout 3").unwrap();
    assert_eq!(editor.dock_layouts.saved.len(), 16);
    let replaced = &editor.dock_layouts.saved[3];
    assert_eq!(replaced.name, "layout 3");
    let console = tile_of(&replaced.tree, Pane::Console).unwrap();
    assert!(!replaced.tree.is_visible(console));
}

#[test]
fn the_save_layout_dialog_saves_on_enter_refuses_empty_and_cancels_on_escape() {
    let key = |key| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    let mut rig = Rig::new();
    let mut editor = rig.editor();
    settle(&mut rig, &mut editor);
    editor.command(Action::SaveLayoutAs);
    assert!(editor.save_layout_open());
    settle(&mut rig, &mut editor);
    rig.frame(&mut editor, vec![key(egui::Key::Enter)]);
    assert_eq!(
        editor.dock_layouts.dialog.as_ref().unwrap().error,
        Some(Text::LayoutNameEmpty),
        "an empty name is refused with a message"
    );
    // The field takes focus back for a new name.
    rig.frame(&mut editor, vec![]);
    assert!(rig.ctx.text_edit_focused());
    rig.frame(&mut editor, vec![egui::Event::Text("Wide".into())]);
    assert_eq!(editor.dock_layouts.dialog.as_ref().unwrap().error, None);
    rig.frame(&mut editor, vec![key(egui::Key::Enter)]);
    assert!(!editor.save_layout_open());
    assert_eq!(editor.dock_layouts.saved.len(), 1);

    editor.command(Action::SaveLayoutAs);
    settle(&mut rig, &mut editor);
    rig.frame(&mut editor, vec![egui::Event::Text("Other".into())]);
    rig.frame(&mut editor, vec![key(egui::Key::Escape)]);
    assert!(!editor.save_layout_open());
    assert_eq!(editor.dock_layouts.saved.len(), 1, "Escape cancels");
}

/// Window -> Maximize: the click is over the menu, so it acts on the pane
/// last used, here the Inspector after a click on its tab.
#[test]
fn window_maximize_acts_on_the_pane_last_used() {
    let mut rig = Rig::new();
    let mut editor = rig.editor();
    rig.ctx.enable_accesskit();
    settle(&mut rig, &mut editor);
    let click = |rig: &mut Rig, editor: &mut ComponentWorkspace, label: &str| {
        let mut found = None;
        for _ in 0..3 {
            found = labelled_frame(rig, editor, vec![])
                .into_iter()
                .find(|(text, _)| text == label);
            if found.is_some() {
                break;
            }
        }
        let at = found.unwrap_or_else(|| panic!("{label}")).1.center();
        rig.frame(
            editor,
            vec![egui::Event::PointerMoved(at), button(at, true)],
        );
        rig.frame(editor, vec![button(at, false)]);
    };
    click(&mut rig, &mut editor, "Inspector");
    settle(&mut rig, &mut editor);
    assert_eq!(editor.dock_layouts.recent, Some(Pane::Inspector));
    click(&mut rig, &mut editor, "Window");
    assert_eq!(
        editor.dock_layouts.recent,
        Some(Pane::Inspector),
        "menu open"
    );
    click(&mut rig, &mut editor, "Maximize Shift+Space");
    settle(&mut rig, &mut editor);
    assert_eq!(editor.dock_layouts.maximized_pane(), Some(Pane::Inspector));
}
