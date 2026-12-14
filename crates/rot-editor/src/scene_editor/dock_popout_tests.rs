//! Pop Out (P5B-200), on the dock test rig. No test opens a real window:
//! popped-out panes are drawn by a test viewport renderer that runs each
//! window's pass in-process.
use super::dock_popout::{viewport_id, PoppedPane};
use super::tests::{button, pane_rect, parent_of, Rig};
use super::*;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

fn settle(rig: &mut Rig, editor: &mut ComponentWorkspace) {
    for _ in 0..3 {
        rig.frame(editor, vec![]);
    }
}

/// An accessible node: label, bounds and whether it is disabled.
type Node = (String, egui::Rect, bool);

fn nodes(output: &egui::FullOutput) -> Vec<Node> {
    output
        .platform_output
        .accesskit_update
        .as_ref()
        .map(|update| {
            update
                .nodes
                .iter()
                .filter_map(|(_, node)| {
                    let bounds = node.bounds().unwrap_or_default();
                    // egui gives plain text labels as values.
                    let text = node.label().or_else(|| node.value())?;
                    Some((
                        text.to_owned(),
                        egui::Rect::from_min_max(
                            egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
                            egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
                        ),
                        node.is_disabled(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// What the test renderer saw and will send for popped-out windows.
#[derive(Default)]
struct Windows {
    /// Each window drawn since `pass` last cleared it: id and title.
    shown: Vec<(egui::ViewportId, String)>,
    /// Events for a window's next pass.
    events: HashMap<egui::ViewportId, Vec<egui::Event>>,
    /// Windows asked to close in their next pass.
    close: HashSet<egui::ViewportId>,
    /// A widget a window focuses at the start of its next pass.
    focus: HashMap<egui::ViewportId, egui::Id>,
    /// Accessible nodes from each window's last pass.
    nodes: HashMap<egui::ViewportId, Vec<Node>>,
    /// Windows that report keyboard focus.
    focused: HashSet<egui::ViewportId>,
}

/// Size of every popped-out window in the tests.
const WINDOW: egui::Vec2 = egui::vec2(420.0, 600.0);

/// Draw popped-out windows in-process: native viewports on, with a
/// renderer that runs each window's pass at once, as eframe would, but
/// never opens a window.
fn install(ctx: &egui::Context) -> Rc<RefCell<Windows>> {
    ctx.set_embed_viewports(false);
    ctx.enable_accesskit();
    let windows = Rc::new(RefCell::new(Windows::default()));
    let shared = Rc::clone(&windows);
    egui::Context::set_immediate_viewport_renderer(move |ctx, viewport| {
        let id = viewport.ids.this;
        let (events, close, focus, focused) = {
            let mut windows = shared.borrow_mut();
            let title = viewport.builder.title.clone().unwrap_or_default();
            windows.shown.push((id, title));
            (
                windows.events.remove(&id).unwrap_or_default(),
                windows.close.remove(&id),
                windows.focus.remove(&id),
                windows.focused.contains(&id),
            )
        };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
        let mut info = egui::ViewportInfo {
            focused: Some(focused),
            inner_rect: Some(rect),
            ..Default::default()
        };
        if close {
            info.events.push(egui::ViewportEvent::Close);
        }
        let mut viewports = egui::ViewportIdMap::default();
        viewports.insert(id, info);
        let time = ctx.input(|input| input.time);
        let mut draw = viewport.viewport_ui_cb;
        let mut output = ctx.run_ui(
            egui::RawInput {
                viewport_id: id,
                viewports,
                focused,
                screen_rect: Some(rect),
                time: Some(time),
                events,
                ..Default::default()
            },
            |ui| {
                if let Some(widget) = focus {
                    ui.memory_mut(|memory| memory.request_focus(widget));
                }
                draw(ui);
            },
        );
        output.textures_delta.clear();
        shared.borrow_mut().nodes.insert(id, nodes(&output));
    });
    windows
}

/// One main-window pass, with or without keyboard focus. Returns its
/// accessible nodes.
fn pass(
    rig: &mut Rig,
    editor: &mut ComponentWorkspace,
    windows: &Rc<RefCell<Windows>>,
    focused: bool,
    events: Vec<egui::Event>,
) -> Vec<Node> {
    windows.borrow_mut().shown.clear();
    rig.time += 1.0 / 60.0;
    let mut output = rig.ctx.run_ui(
        egui::RawInput {
            focused,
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
    nodes(&output)
}

fn secondary(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

/// Right-click `pane`'s tab and find the menu item labelled `item`.
fn tab_menu_item(
    rig: &mut Rig,
    editor: &mut ComponentWorkspace,
    windows: &Rc<RefCell<Windows>>,
    pane: Pane,
    item: &str,
) -> Node {
    let tree = editor.drawn_tree().unwrap();
    let tile = tile_of(tree, pane).unwrap();
    let tab = rig
        .ctx
        .read_response(tile.egui_id(tree.id()))
        .unwrap_or_else(|| panic!("{pane:?} tab"))
        .rect
        .center();
    pass(
        rig,
        editor,
        windows,
        true,
        vec![egui::Event::PointerMoved(tab), secondary(tab, true)],
    );
    pass(rig, editor, windows, true, vec![secondary(tab, false)]);
    for _ in 0..3 {
        if let Some(node) = pass(rig, editor, windows, true, vec![])
            .into_iter()
            .find(|(label, _, _)| label.starts_with(item))
        {
            return node;
        }
    }
    panic!("{pane:?}'s tab menu offers {item}");
}

fn click(
    rig: &mut Rig,
    editor: &mut ComponentWorkspace,
    windows: &Rc<RefCell<Windows>>,
    at: egui::Pos2,
) {
    pass(
        rig,
        editor,
        windows,
        true,
        vec![egui::Event::PointerMoved(at), button(at, true)],
    );
    pass(rig, editor, windows, true, vec![button(at, false)]);
}

fn settle_windows(rig: &mut Rig, editor: &mut ComponentWorkspace, windows: &Rc<RefCell<Windows>>) {
    for _ in 0..3 {
        pass(rig, editor, windows, true, vec![]);
    }
}

fn tile_visible(editor: &ComponentWorkspace, pane: Pane) -> bool {
    let tree = editor.dock.as_ref().unwrap();
    tree.is_visible(tile_of(tree, pane).unwrap())
}

#[test]
fn pop_out_from_the_tab_menu_hides_the_tile_and_opens_a_titled_window() {
    let mut rig = Rig::new();
    let mut editor = rig.editor();
    let windows = install(&rig.ctx);
    settle_windows(&mut rig, &mut editor, &windows);
    assert!(windows.borrow().shown.is_empty(), "no window until chosen");
    let parent = parent_of(&editor, Pane::Inspector);

    let (label, rect, disabled) =
        tab_menu_item(&mut rig, &mut editor, &windows, Pane::Inspector, "Pop Out");
    assert_eq!(label, Text::PopOutPanelItem.plain(), "no default shortcut");
    assert!(!disabled);
    click(&mut rig, &mut editor, &windows, rect.center());
    settle_windows(&mut rig, &mut editor, &windows);

    assert!(editor.popped.contains(Pane::Inspector));
    assert!(
        !tile_visible(&editor, Pane::Inspector),
        "hidden in the dock"
    );
    assert_eq!(parent_of(&editor, Pane::Inspector), parent, "kept in place");
    let project = rig.dir.path().file_name().unwrap().to_str().unwrap();
    assert_eq!(
        windows.borrow().shown,
        vec![(
            viewport_id(Pane::Inspector),
            format!("Inspector — {project}")
        )]
    );
    // The window draws the Inspector.
    let inside = windows.borrow().nodes[&viewport_id(Pane::Inspector)].clone();
    assert!(
        inside
            .iter()
            .any(|(label, _, _)| label == Text::InspectorLock.plain()),
        "{inside:?}"
    );
}

#[test]
fn closing_the_window_returns_the_pane_to_the_same_parent() {
    let mut rig = Rig::new();
    let mut editor = rig.editor();
    let windows = install(&rig.ctx);
    settle_windows(&mut rig, &mut editor, &windows);
    // Hierarchy shares no dock in Default, so its dock folds away while it
    // is out and comes back with it.
    let tree = editor.dock.as_ref().unwrap();
    let parent = parent_of(&editor, Pane::Hierarchy);
    let rect = tree
        .tiles
        .rect(tile_of(tree, Pane::Hierarchy).unwrap())
        .unwrap();
    editor.pop_out(Pane::Hierarchy);
    settle_windows(&mut rig, &mut editor, &windows);
    assert_eq!(windows.borrow().shown.len(), 1);
    assert!(!tile_visible(&editor, Pane::Hierarchy));

    windows
        .borrow_mut()
        .close
        .insert(viewport_id(Pane::Hierarchy));
    settle_windows(&mut rig, &mut editor, &windows);
    assert!(windows.borrow().shown.is_empty(), "the window closed");
    assert!(!editor.popped.contains(Pane::Hierarchy));
    assert!(tile_visible(&editor, Pane::Hierarchy));
    assert_eq!(parent_of(&editor, Pane::Hierarchy), parent);
    assert_eq!(pane_rect(&editor, Pane::Hierarchy), rect, "same place");
    assert!(editor.pane_drawn(Pane::Hierarchy));
}

#[test]
fn pop_out_is_off_for_scene_game_and_agent() {
    let mut rig = Rig::new();
    let mut editor = rig.editor();
    let windows = install(&rig.ctx);
    settle_windows(&mut rig, &mut editor, &windows);
    #[cfg(any(target_os = "linux", windows))]
    {
        editor.command(Action::ToggleAgent);
        settle_windows(&mut rig, &mut editor, &windows);
    }
    let mut kept = vec![Pane::Scene, Pane::Game];
    #[cfg(any(target_os = "linux", windows))]
    kept.push(Pane::Agent);
    for pane in kept {
        let (_, rect, disabled) = tab_menu_item(&mut rig, &mut editor, &windows, pane, "Pop Out");
        assert!(disabled, "{pane:?}");
        // The disabled item says why.
        let mut hint = None;
        for frame in 0..90 {
            let shown = pass(
                &mut rig,
                &mut editor,
                &windows,
                true,
                if frame == 0 {
                    vec![egui::Event::PointerMoved(rect.center())]
                } else {
                    vec![]
                },
            );
            hint = shown
                .into_iter()
                .find(|(label, _, _)| label.ends_with("stays in the main window."));
            if hint.is_some() {
                break;
            }
        }
        let (hint, _, _) = hint.unwrap_or_else(|| panic!("{pane:?} explains"));
        assert_eq!(hint, format!("{} stays in the main window.", pane.title()));
        click(&mut rig, &mut editor, &windows, rect.center());
        // Dismiss the menu, then the command itself refuses too.
        pass(
            &mut rig,
            &mut editor,
            &windows,
            true,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        editor.pop_out(pane);
        settle_windows(&mut rig, &mut editor, &windows);
        assert!(editor.popped.panes.is_empty(), "{pane:?}");
        assert!(windows.borrow().shown.is_empty(), "{pane:?}");
        assert!(tile_visible(&editor, pane), "{pane:?}");
    }
}

#[test]
fn window_pop_out_acts_on_the_pane_last_used_and_is_a_registered_command() {
    let mut rig = Rig::new();
    let mut editor = rig.editor();
    let windows = install(&rig.ctx);
    settle_windows(&mut rig, &mut editor, &windows);
    assert_eq!(editor.workspace.shortcut_hint(Action::PopOutPanel), "");
    assert_eq!(Action::PopOutPanel.label(), "Pop Out Panel");
    // The pointer was last over Assets.
    let assets = pane_rect(&editor, Pane::Assets);
    pass(
        &mut rig,
        &mut editor,
        &windows,
        true,
        vec![egui::Event::PointerMoved(assets.center())],
    );
    pass(
        &mut rig,
        &mut editor,
        &windows,
        true,
        vec![egui::Event::PointerGone],
    );
    editor.command(Action::PopOutPanel);
    settle_windows(&mut rig, &mut editor, &windows);
    assert_eq!(
        editor
            .popped
            .panes
            .iter()
            .map(|popped| popped.pane)
            .collect::<Vec<_>>(),
        vec![Pane::Assets]
    );
    // Showing a popped-out pane keeps it in its window.
    editor.show_pane(Pane::Assets, true);
    settle_windows(&mut rig, &mut editor, &windows);
    assert!(editor.popped.contains(Pane::Assets));
    assert!(!tile_visible(&editor, Pane::Assets));
    // Window's check mark closes the window; the pane is hidden.
    editor.command(Action::ToggleAssets);
    settle_windows(&mut rig, &mut editor, &windows);
    assert!(editor.popped.panes.is_empty());
    assert!(windows.borrow().shown.is_empty());
    assert!(!tile_visible(&editor, Pane::Assets));
    // Showing it again docks it where it was.
    editor.command(Action::ToggleAssets);
    settle_windows(&mut rig, &mut editor, &windows);
    assert!(tile_visible(&editor, Pane::Assets));
}

/// Accessible labels drawn by `draw` in a plain context, outside any dock.
fn labels_outside_the_dock(editor: &mut ComponentWorkspace, pane: Pane) -> Vec<String> {
    let ctx = egui::Context::default();
    crate::editor_theme::configure(&ctx);
    ctx.enable_accesskit();
    let mut labels = Vec::new();
    for frame in 0..2 {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(480.0, 640.0),
                )),
                time: Some(f64::from(frame) / 60.0),
                ..Default::default()
            },
            |ui| {
                let env = PaneEnv {
                    blocked: false,
                    transform_active: false,
                    popup_was_open: false,
                    build_open: false,
                    asset_dialog: false,
                    escape_pressed: false,
                };
                let palette = editor_theme::colors(ui);
                editor.draw_pane(
                    ui,
                    pane,
                    PaneDraw {
                        palette,
                        env,
                        draw_viewport: false,
                        #[cfg(any(target_os = "linux", windows))]
                        agent_listening: false,
                        viewport_ai: None,
                    },
                );
            },
        );
        output.textures_delta.clear();
        labels = output
            .platform_output
            .accesskit_update
            .map(|update| {
                update
                    .nodes
                    .iter()
                    .filter_map(|(_, node)| node.label().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
    }
    labels
}

#[test]
fn the_shared_pane_body_draws_a_pane_outside_the_dock() {
    let mut rig = Rig::new();
    let mut editor = rig.editor();
    settle(&mut rig, &mut editor);
    let first = editor.session.scene().objects[0].clone();
    editor.select(Some(first.id.clone()));
    let inspector = labels_outside_the_dock(&mut editor, Pane::Inspector);
    assert!(
        inspector
            .iter()
            .any(|label| label == Text::InspectorLock.plain()),
        "the Inspector body: {inspector:?}"
    );
    let console = labels_outside_the_dock(&mut editor, Pane::Console);
    assert!(
        console.iter().any(|label| label == Text::Clear.plain()),
        "the Console body: {console:?}"
    );
}

#[test]
fn pane_active_and_pane_drawn_count_a_popped_out_pane() {
    let mut rig = Rig::new();
    let mut editor = rig.editor();
    settle(&mut rig, &mut editor);
    // Assets shares its dock with Console; Console is in front only after
    // it is chosen, so Assets is drawn and Console is not.
    assert!(!editor.pane_drawn(Pane::Console));
    assert!(!editor.pane_active(Pane::Console));
    editor.popped.panes.push(PoppedPane::new(
        Pane::Console,
        egui::vec2(400.0, 300.0),
        None,
    ));
    assert!(editor.pane_drawn(Pane::Console), "drawn in its own window");
    assert!(editor.pane_active(Pane::Console));
    assert!(editor.pane_visible(Pane::Console), "checked in Window");
    assert!(
        !editor.active_console(),
        "the main window's Ctrl+F is not the popped-out Console's"
    );
}
