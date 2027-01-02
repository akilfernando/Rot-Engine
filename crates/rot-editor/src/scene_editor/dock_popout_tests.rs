//! Pop Out (P5B-200), on the dock test rig. No test opens a real window:
//! popped-out panes are drawn by a test viewport renderer that runs each
//! window's pass in-process.
use super::dock_popout::{viewport_id, PoppedPane};
use super::tests::{button, pane_rect, parent_of, Rig};
use super::*;
use rot_scene::component_scene::ComponentScene;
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
pub(super) struct Windows {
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
    /// Where a window reports it is; none reports a place by default, as
    /// on Wayland.
    places: HashMap<egui::ViewportId, egui::Pos2>,
    /// The builder each window was last shown with.
    builders: HashMap<egui::ViewportId, egui::ViewportBuilder>,
    /// Every command sent to each popped-out window, from any pass.
    commands: HashMap<egui::ViewportId, Vec<egui::ViewportCommand>>,
}

pub(super) fn viewport_id_of(pane: Pane) -> egui::ViewportId {
    viewport_id(pane)
}

impl Windows {
    pub(super) fn send(&mut self, window: egui::ViewportId, events: Vec<egui::Event>) {
        self.events.insert(window, events);
    }

    pub(super) fn focus_window(&mut self, window: egui::ViewportId) {
        self.focused.insert(window);
    }

    pub(super) fn close_window(&mut self, window: egui::ViewportId) {
        self.close.insert(window);
    }

    fn record(&mut self, output: &egui::FullOutput) {
        for (id, viewport) in &output.viewport_output {
            if *id != egui::ViewportId::ROOT {
                self.commands
                    .entry(*id)
                    .or_default()
                    .extend(viewport.commands.iter().cloned());
            }
        }
    }
}

/// Size of every popped-out window in the tests.
const WINDOW: egui::Vec2 = egui::vec2(420.0, 600.0);

/// Draw popped-out windows in-process: native viewports on, with a
/// renderer that runs each window's pass at once, as eframe would, but
/// never opens a window.
pub(super) fn install(ctx: &egui::Context) -> Rc<RefCell<Windows>> {
    ctx.set_embed_viewports(false);
    ctx.enable_accesskit();
    let windows = Rc::new(RefCell::new(Windows::default()));
    let shared = Rc::clone(&windows);
    egui::Context::set_immediate_viewport_renderer(move |ctx, viewport| {
        let id = viewport.ids.this;
        let (events, close, focus, focused, place) = {
            let mut windows = shared.borrow_mut();
            let title = viewport.builder.title.clone().unwrap_or_default();
            windows.shown.push((id, title));
            windows.builders.insert(id, viewport.builder.clone());
            (
                windows.events.remove(&id).unwrap_or_default(),
                windows.close.remove(&id),
                windows.focus.remove(&id),
                windows.focused.contains(&id),
                windows.places.get(&id).copied(),
            )
        };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW);
        let mut info = egui::ViewportInfo {
            focused: Some(focused),
            inner_rect: place.map(|place| egui::Rect::from_min_size(place, WINDOW)),
            outer_rect: place.map(|place| egui::Rect::from_min_size(place, WINDOW)),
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
        let mut windows = shared.borrow_mut();
        windows.record(&output);
        windows.nodes.insert(id, nodes(&output));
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
    windows.borrow_mut().record(&output);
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

pub(super) fn settle_windows(
    rig: &mut Rig,
    editor: &mut ComponentWorkspace,
    windows: &Rc<RefCell<Windows>>,
) {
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
fn pop_out_is_off_for_the_agent_pane() {
    let mut rig = Rig::new();
    let mut editor = rig.editor();
    let windows = install(&rig.ctx);
    settle_windows(&mut rig, &mut editor, &windows);
    #[cfg(any(target_os = "linux", windows))]
    {
        editor.command(Action::ToggleAgent);
        settle_windows(&mut rig, &mut editor, &windows);
    }
    #[allow(unused_mut)]
    let mut kept: Vec<Pane> = Vec::new();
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

pub(super) fn key(key: egui::Key, modifiers: egui::Modifiers) -> Vec<egui::Event> {
    [true, false]
        .into_iter()
        .map(|pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        })
        .collect()
}

fn ctrl() -> egui::Modifiers {
    egui::Modifiers::CTRL | egui::Modifiers::COMMAND
}

/// The Inspector in its own window, which has keyboard focus; the main
/// window does not. The first object is selected.
fn popped_inspector() -> (
    Rig,
    ComponentWorkspace,
    Rc<RefCell<Windows>>,
    ComponentScene,
) {
    let mut rig = Rig::new();
    let mut editor = rig.editor();
    let windows = install(&rig.ctx);
    settle_windows(&mut rig, &mut editor, &windows);
    let first = editor.session.scene().objects[0].id.clone();
    editor.select(Some(first));
    editor.pop_out(Pane::Inspector);
    windows
        .borrow_mut()
        .focused
        .insert(viewport_id(Pane::Inspector));
    unfocused(&mut rig, &mut editor, &windows, 3);
    let before = editor.session.scene().clone();
    (rig, editor, windows, before)
}

/// Main-window passes while the popped-out window has keyboard focus.
fn unfocused(
    rig: &mut Rig,
    editor: &mut ComponentWorkspace,
    windows: &Rc<RefCell<Windows>>,
    passes: usize,
) {
    for _ in 0..passes {
        pass(rig, editor, windows, false, vec![]);
    }
}

/// Focus `field` in the Inspector's window, then send it `events`.
fn type_in_window(
    rig: &mut Rig,
    editor: &mut ComponentWorkspace,
    windows: &Rc<RefCell<Windows>>,
    field: Text,
    events: Vec<egui::Event>,
) {
    let id = component_field::test_field(&rig.ctx, field)
        .unwrap_or_else(|| panic!("{} in the window", field.plain()));
    let window = viewport_id(Pane::Inspector);
    windows.borrow_mut().focus.insert(window, id);
    unfocused(rig, editor, windows, 1);
    windows.borrow_mut().events.insert(window, events);
    unfocused(rig, editor, windows, 2);
}

#[test]
fn ctrl_z_sent_to_the_popped_out_window_undoes_an_inspector_edit() {
    let (mut rig, mut editor, windows, before) = popped_inspector();
    let window = viewport_id(Pane::Inspector);
    type_in_window(
        &mut rig,
        &mut editor,
        &windows,
        Text::ComponentEnabled,
        key(egui::Key::Enter, egui::Modifiers::NONE),
    );
    let after = editor.session.scene().clone();
    assert_ne!(after, before, "Enter on the checkbox edits the scene");
    assert!(after.objects[0]
        .components
        .iter()
        .any(|component| !component.enabled));

    // Ctrl+Z goes to the popped-out window only.
    windows
        .borrow_mut()
        .events
        .insert(window, key(egui::Key::Z, ctrl()));
    unfocused(&mut rig, &mut editor, &windows, 2);
    assert_eq!(editor.session.scene(), &before, "undone");
    assert!(editor.popped.input.focused);

    // Ctrl+Shift+Z redoes it there too.
    windows
        .borrow_mut()
        .events
        .insert(window, key(egui::Key::Z, ctrl() | egui::Modifiers::SHIFT));
    unfocused(&mut rig, &mut editor, &windows, 2);
    assert_eq!(editor.session.scene(), &after, "redone");
}

#[test]
fn an_unfinished_field_in_the_window_holds_its_close_and_the_main_close_and_is_recovered() {
    let (mut rig, mut editor, windows, before) = popped_inspector();
    let window = viewport_id(Pane::Inspector);
    let mut typing = key(egui::Key::A, egui::Modifiers::COMMAND);
    typing.push(egui::Event::Text("Renamed".into()));
    type_in_window(&mut rig, &mut editor, &windows, Text::ComponentName, typing);
    assert_eq!(editor.session.scene(), &before, "still in the field");
    assert!(editor.popped.input.field_pending);
    // Recovery, polled from the main window, sees the text.
    let (_, _, _, drafts) = editor.recovery_status(&rig.ctx);
    assert_ne!(drafts, 0, "the typed name is kept for recovery");
    assert_eq!(
        editor.unfinished_field(&rig.ctx).map(|field| field.text),
        Some("Renamed".to_owned())
    );

    // Closing the window keeps it open.
    windows.borrow_mut().close.insert(window);
    unfocused(&mut rig, &mut editor, &windows, 2);
    assert!(editor.popped.contains(Pane::Inspector));
    assert_eq!(windows.borrow().shown.len(), 1, "still open");
    assert_eq!(
        editor.error.as_deref(),
        Some(Text::FinishPendingEditBeforeClose.plain())
    );
    // So does closing the main window.
    editor.error = None;
    assert!(editor.queue_native_close());
    pass(&mut rig, &mut editor, &windows, true, vec![]);
    assert_eq!(
        editor.error.as_deref(),
        Some(Text::FinishPendingEditBeforeClose.plain())
    );
    assert!(!editor.close_approved && !editor.close_pending);

    // Enter applies the name; then the window closes and the pane docks.
    windows
        .borrow_mut()
        .events
        .insert(window, key(egui::Key::Enter, egui::Modifiers::NONE));
    unfocused(&mut rig, &mut editor, &windows, 2);
    assert_eq!(editor.session.scene().objects[0].name, "Renamed");
    assert!(!editor.popped.input.field_pending);
    windows.borrow_mut().close.insert(window);
    unfocused(&mut rig, &mut editor, &windows, 2);
    assert!(!editor.popped.contains(Pane::Inspector));
    assert!(windows.borrow().shown.is_empty());
    assert!(tile_visible(&editor, Pane::Inspector));
}

#[test]
fn a_dialog_in_the_main_window_disables_the_popped_out_pane() {
    let (mut rig, mut editor, windows, before) = popped_inspector();
    let window = viewport_id(Pane::Inspector);
    let lock = |windows: &Rc<RefCell<Windows>>| {
        windows.borrow().nodes[&window]
            .iter()
            .find(|(label, _, _)| label == Text::InspectorLock.plain())
            .cloned()
            .expect("Lock Inspector")
    };
    assert!(!lock(&windows).2, "enabled");
    editor.begin_save_layout();
    unfocused(&mut rig, &mut editor, &windows, 2);
    assert!(lock(&windows).2, "disabled while Save Layout is open");
    // Its shortcuts wait too.
    let id = component_field::test_field(&rig.ctx, Text::ComponentEnabled).unwrap();
    windows.borrow_mut().focus.insert(window, id);
    windows
        .borrow_mut()
        .events
        .insert(window, key(egui::Key::Enter, egui::Modifiers::NONE));
    unfocused(&mut rig, &mut editor, &windows, 2);
    assert_eq!(editor.session.scene(), &before);

    editor.dock_layouts.dialog = None;
    unfocused(&mut rig, &mut editor, &windows, 2);
    assert!(!lock(&windows).2, "enabled again");
}

#[test]
fn leaving_the_window_applies_its_edit_and_open_project_closes_it_until_cancelled() {
    let (mut rig, mut editor, windows, _) = popped_inspector();
    let window = viewport_id(Pane::Inspector);
    let mut typing = key(egui::Key::A, egui::Modifiers::COMMAND);
    typing.push(egui::Event::Text("Renamed".into()));
    type_in_window(&mut rig, &mut editor, &windows, Text::ComponentName, typing);
    assert!(editor.popped.input.field_pending);
    // The creator clicks into the main window: the popped-out window
    // loses focus and its field applies, as a field in the dock does.
    {
        let mut windows = windows.borrow_mut();
        windows.focused.remove(&window);
        windows
            .events
            .insert(window, vec![egui::Event::WindowFocused(false)]);
    }
    for _ in 0..2 {
        pass(&mut rig, &mut editor, &windows, true, vec![]);
    }
    assert_eq!(editor.session.scene().objects[0].name, "Renamed");
    assert!(!editor.popped.input.field_pending && !editor.popped.input.focused);

    // Open Project's chooser replaces the workspace view: no windows.
    editor.command(Action::OpenProject);
    settle_windows(&mut rig, &mut editor, &windows);
    assert!(windows.borrow().shown.is_empty());
    assert!(editor.popped.contains(Pane::Inspector), "remembered");
    // Back from the chooser, the window opens again with the edit kept.
    editor.project_switch = None;
    settle_windows(&mut rig, &mut editor, &windows);
    assert_eq!(windows.borrow().shown.len(), 1);
    assert_eq!(editor.session.scene().objects[0].name, "Renamed");
}

fn read_layout(rig: &Rig) -> serde_json::Value {
    let layout = layout_path(Some(&rig.state())).unwrap();
    serde_json::from_slice(&std::fs::read(layout).expect("layout.json written")).unwrap()
}

#[test]
fn popped_out_panes_and_their_windows_round_trip_through_layout_json() {
    let mut rig = Rig::new();
    let mut editor = rig.editor();
    let windows = install(&rig.ctx);
    settle_windows(&mut rig, &mut editor, &windows);
    // The Inspector's window reports where it is; the Console's does not,
    // as on Wayland.
    windows
        .borrow_mut()
        .places
        .insert(viewport_id(Pane::Inspector), egui::pos2(100.0, 50.0));
    editor.pop_out(Pane::Inspector);
    editor.pop_out(Pane::Console);
    // Saved once the windows have kept their size and place a moment.
    for _ in 0..45 {
        pass(&mut rig, &mut editor, &windows, true, vec![]);
    }
    let value = read_layout(&rig);
    assert_eq!(
        value["popped"],
        serde_json::json!([
            {"pane": "Inspector", "size": [420.0, 600.0], "position": [100.0, 50.0]},
            {"pane": "Console", "size": [420.0, 600.0]},
        ])
    );
    // The trees keep them docked, for an editor that ignores `popped`.
    let tree = repair_tree(&value["layouts"]["default"]).unwrap();
    for pane in [Pane::Inspector, Pane::Console] {
        assert!(tree.is_visible(tile_of(&tree, pane).unwrap()), "{pane:?}");
    }
    drop(editor);

    let mut reopened = rig.editor();
    settle_windows(&mut rig, &mut reopened, &windows);
    let shown: Vec<_> = windows.borrow().shown.iter().map(|(id, _)| *id).collect();
    assert_eq!(
        shown,
        [viewport_id(Pane::Inspector), viewport_id(Pane::Console)]
    );
    let windows = windows.borrow();
    let inspector = &windows.builders[&viewport_id(Pane::Inspector)];
    assert_eq!(inspector.inner_size, Some(WINDOW));
    assert_eq!(inspector.position, Some(egui::pos2(100.0, 50.0)));
    let console = &windows.builders[&viewport_id(Pane::Console)];
    assert_eq!((console.inner_size, console.position), (Some(WINDOW), None));
    assert!(!tile_visible(&reopened, Pane::Inspector));
    assert!(!tile_visible(&reopened, Pane::Console));
    assert_eq!(reopened.console.count(crate::console::Level::Warning), 0);
}

#[test]
fn damaged_popped_entries_give_one_warning_and_their_panes_dock() {
    let mut rig = Rig::new();
    let mut editor = rig.editor();
    let windows = install(&rig.ctx);
    settle_windows(&mut rig, &mut editor, &windows);
    editor.pop_out(Pane::Inspector);
    settle_windows(&mut rig, &mut editor, &windows);
    drop(editor);
    let mut value = read_layout(&rig);
    value["popped"] = serde_json::json!([
        {"pane": "Inspector", "size": [400.0, 300.0]},
        {"pane": "Nowhere", "size": [400.0, 300.0]},
        {"pane": "Console", "size": "large"},
        {"pane": "Hierarchy", "size": [400.0, 300.0], "position": [1.0]},
        {"pane": "Inspector", "size": [400.0, 300.0]},
        "Assets",
    ]);
    std::fs::write(layout_path(Some(&rig.state())).unwrap(), value.to_string()).unwrap();

    let mut reopened = rig.editor();
    settle_windows(&mut rig, &mut reopened, &windows);
    assert_eq!(reopened.console.count(crate::console::Level::Warning), 1);
    let warning = reopened
        .console
        .entries()
        .find(|entry| entry.level == crate::console::Level::Warning)
        .unwrap()
        .text
        .clone();
    assert!(
        warning.contains("Couldn't reopen 5 popped-out panel(s); they were docked."),
        "{warning}"
    );
    assert_eq!(
        reopened
            .popped
            .panes
            .iter()
            .map(|popped| popped.pane)
            .collect::<Vec<_>>(),
        [Pane::Inspector]
    );
    assert_eq!(windows.borrow().shown.len(), 1);
    for pane in [Pane::Scene, Pane::Console, Pane::Hierarchy, Pane::Assets] {
        assert!(tile_visible(&reopened, pane), "{pane:?} docked");
    }
    assert!(reopened.pane_drawn(Pane::Hierarchy));
}

#[test]
fn reset_maximize_layouts_and_saved_layouts_with_a_popped_out_pane() {
    let mut rig = Rig::new();
    let mut editor = rig.editor();
    let windows = install(&rig.ctx);
    settle_windows(&mut rig, &mut editor, &windows);
    let window = viewport_id(Pane::Inspector);
    editor.pop_out(Pane::Inspector);
    settle_windows(&mut rig, &mut editor, &windows);

    // Maximize works on the main window's dock. The popped-out pane has
    // no tile there to fill, and keeps its window while another pane fills
    // the dock.
    editor.maximize_pane(Pane::Inspector);
    assert_eq!(editor.dock_layouts.maximized_pane(), None);
    editor.maximize_pane(Pane::Hierarchy);
    settle_windows(&mut rig, &mut editor, &windows);
    assert_eq!(editor.dock_layouts.maximized_pane(), Some(Pane::Hierarchy));
    assert!(editor.pane_drawn(Pane::Inspector) && !editor.pane_drawn(Pane::Scene));
    assert_eq!(windows.borrow().shown.len(), 1);
    // Shift+Space in the popped-out window neither restores nor maximizes.
    windows
        .borrow_mut()
        .events
        .insert(window, key(egui::Key::Space, egui::Modifiers::SHIFT));
    settle_windows(&mut rig, &mut editor, &windows);
    assert_eq!(editor.dock_layouts.maximized_pane(), Some(Pane::Hierarchy));
    editor.restore_pane();
    settle_windows(&mut rig, &mut editor, &windows);

    // Save Layout As saves the pane where it docks.
    editor.save_named_layout("Popped").unwrap();
    let saved = &editor.dock_layouts.saved[0].tree;
    assert!(saved.is_visible(tile_of(saved, Pane::Inspector).unwrap()));

    // Switching layouts keeps the window open; the other layout keeps the
    // pane docked.
    editor.command(Action::LayoutSideBySide);
    settle_windows(&mut rig, &mut editor, &windows);
    assert!(editor.popped.contains(Pane::Inspector));
    assert!(!tile_visible(&editor, Pane::Inspector));
    let other = editor.other_dock.as_ref().unwrap();
    assert!(other.is_visible(tile_of(other, Pane::Inspector).unwrap()));
    assert_eq!(windows.borrow().shown.len(), 1);
    editor.command(Action::LayoutDefault);
    settle_windows(&mut rig, &mut editor, &windows);
    assert!(editor.popped.contains(Pane::Inspector));
    assert!(!tile_visible(&editor, Pane::Inspector));

    // Applying a saved layout keeps it too.
    editor.apply_saved_layout(0);
    settle_windows(&mut rig, &mut editor, &windows);
    assert!(editor.popped.contains(Pane::Inspector));
    assert!(!tile_visible(&editor, Pane::Inspector));
    assert_eq!(windows.borrow().shown.len(), 1);

    // Reset Layout closes the window and docks the pane.
    editor.command(Action::ResetLayout);
    settle_windows(&mut rig, &mut editor, &windows);
    assert!(editor.popped.panes.is_empty());
    assert!(windows.borrow().shown.is_empty());
    assert!(tile_visible(&editor, Pane::Inspector));
    assert!(read_layout(&rig).get("popped").is_none());
}

#[test]
fn switching_layouts_leaves_a_pane_hidden_in_the_other_layout_hidden() {
    let mut rig = Rig::new();
    let mut editor = rig.editor();
    let windows = install(&rig.ctx);
    settle_windows(&mut rig, &mut editor, &windows);
    // Timeline is shown in Default and hidden in Side by Side.
    editor.show_pane(Pane::Timeline, false);
    editor.pop_out(Pane::Timeline);
    settle_windows(&mut rig, &mut editor, &windows);
    assert_eq!(windows.borrow().shown.len(), 1);
    for action in [Action::LayoutSideBySide, Action::LayoutDefault] {
        editor.command(action);
        settle_windows(&mut rig, &mut editor, &windows);
        assert!(editor.popped.contains(Pane::Timeline), "{action:?}");
        assert!(!tile_visible(&editor, Pane::Timeline), "{action:?}");
        if action == Action::LayoutSideBySide {
            // Saved as this layout has it: hidden, not docked.
            let file = read_layout(&rig);
            let saved = repair_tree(&file["layouts"]["side_by_side"]).unwrap();
            assert!(!saved.is_visible(tile_of(&saved, Pane::Timeline).unwrap()));
            editor.save_named_layout("Side").unwrap();
            let named = &editor.dock_layouts.saved[0].tree;
            assert!(!named.is_visible(tile_of(named, Pane::Timeline).unwrap()));
        }
    }
    let other = editor.other_dock.as_ref().unwrap();
    assert!(
        !other.is_visible(tile_of(other, Pane::Timeline).unwrap()),
        "still hidden in Side by Side"
    );
    // Closing the window docks it in Default, where it came from.
    windows
        .borrow_mut()
        .close
        .insert(viewport_id(Pane::Timeline));
    settle_windows(&mut rig, &mut editor, &windows);
    assert!(tile_visible(&editor, Pane::Timeline));
}

// --- P5B-248: the Scene view in its own window -------------------------

/// A one-unit cube at the origin and a wide floor below it.
pub(super) fn cube_and_floor() -> ComponentScene {
    use rot_scene::component_scene::{Component, ComponentInstance, Geometry, ObjectNode};
    let object = |id: &str, translation: [f32; 3], scale: [f32; 3]| ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: id.into(),
        name: id.into(),
        enabled: true,
        parent: None,
        transform: rot_scene::Transform {
            translation,
            scale,
            ..rot_scene::Transform::default()
        },
        components: vec![ComponentInstance {
            id: format!("{id}-mesh"),
            enabled: true,
            kind: Component::MeshRenderer {
                geometry: Geometry::Cube,
                tint: [1.0; 4],
                material: None,
                lod_levels: Vec::new(),
                cross_fade: false,
                shapes: Default::default(),
                cast_shadows: Default::default(),
                is_static: false,
            },
        }],
    };
    let mut scene =
        ComponentScene::from_legacy(&rot_scene::Session::new(rot_scene::Scene::demo()).unwrap())
            .unwrap();
    scene.objects = vec![
        object("cube", [0.0; 3], [1.0; 3]),
        object("floor", [0.0, -1.0, 0.0], [20.0, 0.2, 20.0]),
    ];
    scene
}

/// Looking straight down at the origin.
const OVERHEAD: rot_render::CameraState = rot_render::CameraState {
    target: [0.0, 0.0, 0.0],
    yaw: 0.0,
    pitch: 1.5,
    distance: 7.0,
    orthographic: false,
};

/// The Scene view popped out from its tab menu, its window focused and
/// the main window not, looking down at `scene`.
fn popped_scene(
    rig: &mut Rig,
    scene: ComponentScene,
) -> (ComponentWorkspace, Rc<RefCell<Windows>>) {
    let mut editor = rig.editor_with(scene);
    let windows = install(&rig.ctx);
    settle_windows(rig, &mut editor, &windows);
    let (_, rect, disabled) = tab_menu_item(rig, &mut editor, &windows, Pane::Scene, "Pop Out");
    assert!(!disabled, "Scene can pop out");
    click(rig, &mut editor, &windows, rect.center());
    settle_windows(rig, &mut editor, &windows);
    assert!(editor.popped.contains(Pane::Scene));
    assert!(!tile_visible(&editor, Pane::Scene), "hidden in the dock");
    windows
        .borrow_mut()
        .focused
        .insert(viewport_id(Pane::Scene));
    editor.view.navigation.camera = Some(OVERHEAD);
    unfocused(rig, &mut editor, &windows, 3);
    assert_eq!(editor.view.navigation.camera, Some(OVERHEAD), "camera held");
    (editor, windows)
}

/// The popped-out Scene view's rectangle in its window, from the view the
/// window drew.
fn scene_rect(editor: &ComponentWorkspace) -> egui::Rect {
    let rect = editor
        .test_view_rect(rot_render::ViewKey::Scene)
        .expect("the Scene view drew in its window");
    assert!(
        egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW).contains_rect(rect),
        "inside the window: {rect:?}"
    );
    rect
}

/// Where `world` shows in the Scene view at `rect` under `OVERHEAD`.
fn on_screen(rect: egui::Rect, world: [f32; 3]) -> egui::Pos2 {
    let (view, projection) = OVERHEAD.matrices(rect.width() / rect.height()).unwrap();
    let clip = glam::Mat4::from_cols_array_2d(&projection)
        * glam::Mat4::from_cols_array_2d(&view)
        * glam::Vec4::new(world[0], world[1], world[2], 1.0);
    let ndc = clip.truncate() / clip.w;
    egui::pos2(
        rect.center().x + ndc.x * rect.width() / 2.0,
        rect.center().y - ndc.y * rect.height() / 2.0,
    )
}

fn send(
    rig: &mut Rig,
    editor: &mut ComponentWorkspace,
    windows: &Rc<RefCell<Windows>>,
    events: Vec<egui::Event>,
) {
    windows
        .borrow_mut()
        .events
        .insert(viewport_id(Pane::Scene), events);
    unfocused(rig, editor, windows, 1);
}

#[test]
fn a_click_in_the_popped_out_scene_view_picks_the_object_under_the_pointer() {
    let mut rig = Rig::new();
    let (mut editor, windows) = popped_scene(&mut rig, cube_and_floor());
    let rect = scene_rect(&editor);
    let matrices = OVERHEAD.matrices(rect.width() / rect.height()).unwrap();
    for (world, id) in [([0.0, 0.0, 0.0], "cube"), ([1.3, -0.9, 0.3], "floor")] {
        let point = on_screen(rect, world);
        assert!(rect.contains(point), "{point:?} in {rect:?}");
        let picked =
            editor
                .preview
                .as_ref()
                .unwrap()
                .pick_at(&editor.meshes, matrices, rect, point);
        assert_eq!(picked.as_deref(), Some(id), "{point:?}");
        editor.select(None);
        send(
            &mut rig,
            &mut editor,
            &windows,
            vec![egui::Event::PointerMoved(point)],
        );
        send(&mut rig, &mut editor, &windows, vec![button(point, true)]);
        send(&mut rig, &mut editor, &windows, vec![button(point, false)]);
        unfocused(&mut rig, &mut editor, &windows, 1);
        assert_eq!(
            editor.selection,
            HashSet::from([id.to_owned()]),
            "{point:?}"
        );
    }
    // The click made the Scene view the focused one.
    assert_eq!(editor.focused_view, rot_render::ViewKey::Scene);
}

#[test]
fn a_gizmo_drag_in_the_popped_out_scene_view_is_one_undo_step() {
    let mut rig = Rig::new();
    let (mut editor, windows) = popped_scene(&mut rig, cube_and_floor());
    editor.select(Some("cube".into()));
    editor.command(Action::Move);
    unfocused(&mut rig, &mut editor, &windows, 2);
    let rect = scene_rect(&editor);
    let before = editor.session.scene().clone();
    let (history, _) = editor.session.history_position();
    // The Move gizmo's X arrow, a little way out from the cube's centre.
    let center = on_screen(rect, [0.0; 3]);
    let along = (on_screen(rect, [1.0, 0.0, 0.0]) - center).normalized();
    let grip = center + along * 45.0;
    send(
        &mut rig,
        &mut editor,
        &windows,
        vec![egui::Event::PointerMoved(grip)],
    );
    send(&mut rig, &mut editor, &windows, vec![button(grip, true)]);
    for step in 1..=6 {
        let at = grip + along * (8.0 * step as f32);
        send(
            &mut rig,
            &mut editor,
            &windows,
            vec![egui::Event::PointerMoved(at)],
        );
        assert!(
            editor.viewport_edit_active(),
            "the drag holds at step {step}"
        );
    }
    let end = grip + along * 48.0;
    send(&mut rig, &mut editor, &windows, vec![button(end, false)]);
    unfocused(&mut rig, &mut editor, &windows, 2);
    let moved = editor.session.scene().objects[0].transform.translation;
    assert!(moved[0] > 0.1, "moved along X: {moved:?}");
    assert_eq!(moved[1], 0.0);
    assert_eq!(
        editor.session.history_position().0,
        history + 1,
        "one Undo step"
    );
    editor.command(Action::Undo);
    assert_eq!(editor.session.scene(), &before);
}

#[test]
fn an_assets_drag_released_over_the_popped_out_scene_view_places_the_asset() {
    let mut rig = Rig::new();
    std::fs::create_dir_all(rig.dir.path().join("Assets")).unwrap();
    std::fs::write(
        rig.dir.path().join("Assets/Crate.obj"),
        "v -0.5 0 -0.5\nv 0.5 0 -0.5\nv 0 0 0.5\nv 0 1 0\nf 1 2 3\nf 1 2 4\nf 2 3 4\nf 3 1 4\n",
    )
    .unwrap();
    let (mut editor, windows) = popped_scene(&mut rig, cube_and_floor());
    let (store, diagnostics) = rot_assets::AssetStore::open_project(rig.dir.path()).unwrap();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let id = store.infos().next().unwrap().id.clone();
    let drag = AssetDrag::for_test(&id, &store, false);
    editor.meshes = store.mesh_snapshots();
    editor.assets = Some(store);
    editor.refresh();
    unfocused(&mut rig, &mut editor, &windows, 2);
    let rect = scene_rect(&editor);
    let count = editor.session.scene().objects.len();

    // The drag starts in the main window, where the system keeps the
    // pointer until the release, outside that window.
    egui::DragAndDrop::set_payload(&rig.ctx, drag);
    let outside = egui::pos2(1500.0, 300.0);
    pass(
        &mut rig,
        &mut editor,
        &windows,
        true,
        vec![egui::Event::PointerMoved(outside), button(outside, false)],
    );
    assert_eq!(editor.session.scene().objects.len(), count, "not yet");
    assert!(
        editor.popped.held_drop.is_some(),
        "held for the Scene window"
    );
    // The pointer then shows up over the Scene view in its window.
    let at = on_screen(rect, [2.0, -1.0, 2.0]);
    send(
        &mut rig,
        &mut editor,
        &windows,
        vec![egui::Event::PointerMoved(at)],
    );
    unfocused(&mut rig, &mut editor, &windows, 1);
    assert_eq!(editor.session.scene().objects.len(), count + 1, "placed");
    // Only once.
    send(
        &mut rig,
        &mut editor,
        &windows,
        vec![egui::Event::PointerMoved(at + egui::vec2(5.0, 0.0))],
    );
    assert_eq!(editor.session.scene().objects.len(), count + 1);
}

#[test]
fn a_shortcut_goes_to_the_window_that_has_focus() {
    let mut rig = Rig::new();
    let (mut editor, windows) = popped_scene(&mut rig, cube_and_floor());
    editor.select(Some("cube".into()));
    // E in the Scene view's window picks Rotate.
    send(
        &mut rig,
        &mut editor,
        &windows,
        key(egui::Key::E, egui::Modifiers::NONE),
    );
    unfocused(&mut rig, &mut editor, &windows, 1);
    assert!(editor.transform_tool.enabled);
    assert!(matches!(editor.transform_tool.tool, Tool::Rotate));
    // Delete there deletes the selection, once.
    let count = editor.session.scene().objects.len();
    send(
        &mut rig,
        &mut editor,
        &windows,
        key(egui::Key::Delete, egui::Modifiers::NONE),
    );
    unfocused(&mut rig, &mut editor, &windows, 1);
    assert_eq!(editor.session.scene().objects.len(), count - 1);
    // Back in the main window, its own keys still work there.
    windows
        .borrow_mut()
        .focused
        .remove(&viewport_id(Pane::Scene));
    pass(
        &mut rig,
        &mut editor,
        &windows,
        true,
        key(egui::Key::R, egui::Modifiers::NONE),
    );
    pass(&mut rig, &mut editor, &windows, true, vec![]);
    assert!(matches!(editor.transform_tool.tool, Tool::Scale));
}

#[cfg(target_os = "linux")]
#[test]
fn rename_in_the_popped_out_assets_window_is_for_the_asset() {
    let mut rig = Rig::new();
    std::fs::create_dir_all(rig.dir.path().join("Assets")).unwrap();
    std::fs::write(rig.dir.path().join("Assets/Walk.lua"), "return {}").unwrap();
    let (mut editor, windows) = popped_scene(&mut rig, cube_and_floor());
    editor.pop_out(Pane::Assets);
    let (store, _) = rot_assets::AssetStore::open_project(rig.dir.path()).unwrap();
    let id = store.infos().next().unwrap().id.clone();
    editor.asset_browser.refresh(&store, vec![], &[], &[], &[]);
    editor.assets = Some(store);
    unfocused(&mut rig, &mut editor, &windows, 2);
    editor.select(Some("cube".into()));
    let scene = editor.session.scene().clone();
    editor.asset_browser.selected = Some(id);
    let window = viewport_id(Pane::Assets);
    windows.borrow_mut().focus_window(window);
    // A press in the window, then the key: the object stays selected.
    for events in [
        vec![button(egui::pos2(400.0, 580.0), true)],
        vec![button(egui::pos2(400.0, 580.0), false)],
        key(egui::Key::F2, egui::Modifiers::NONE),
    ] {
        windows.borrow_mut().send(window, events);
        unfocused(&mut rig, &mut editor, &windows, 1);
    }
    unfocused(&mut rig, &mut editor, &windows, 1);
    assert!(editor.asset_browser.file_dialog_open());
    assert_eq!(editor.session.scene(), &scene);
}

// --- P5B-248: the Game view in its own window --------------------------

/// Logs each Space press it sees and asks for the cursor grab.
const PROBE: &str = r#"
return {
    on_update = function(transform, properties, dt, host)
        host.set_cursor_locked(true)
        if host.key_pressed("space") then
            host.log("space reached the game")
        end
    end,
}
"#;

/// Main-window passes, unfocused, until `done` or five seconds pass.
fn until(
    rig: &mut Rig,
    editor: &mut ComponentWorkspace,
    windows: &Rc<RefCell<Windows>>,
    what: &str,
    done: impl Fn(&ComponentWorkspace, &Windows) -> bool,
) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !done(editor, &windows.borrow()) {
        assert!(
            std::time::Instant::now() < deadline,
            "{what}: {}",
            editor.runtime.status
        );
        unfocused(rig, editor, windows, 1);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

fn grabs(windows: &Windows) -> Vec<egui::CursorGrab> {
    windows
        .commands
        .get(&viewport_id(Pane::Game))
        .into_iter()
        .flatten()
        .filter_map(|command| match command {
            egui::ViewportCommand::CursorGrab(grab) => Some(*grab),
            _ => None,
        })
        .collect()
}

#[test]
fn play_in_a_popped_out_game_window_takes_its_keys_and_the_pointer_lock_ends_on_stop() {
    use rot_scene::input::{ActionDefinition, ActionKind, InputKey};
    let mut rig = Rig::new();
    std::fs::write(rig.dir.path().join("probe.lua"), PROBE).unwrap();
    let mut scene =
        ComponentScene::from_legacy(&rot_scene::Session::new(rot_scene::Scene::demo()).unwrap())
            .unwrap();
    scene.actions.insert(
        "jump".into(),
        ActionDefinition {
            set: None,
            interaction: None,
            processors: Default::default(),
            label: None,
            kind: ActionKind::Button {
                keys: vec![InputKey::Space],
                mouse_buttons: vec![],
                gamepad_buttons: vec![],
            },
        },
    );
    let holder = scene.objects[0].id.clone();
    scene.objects[0].components.push(
        serde_json::from_value(serde_json::json!({
            "id": "probe-script", "enabled": true, "type": "script", "source_kind": "asset",
            "binding": {"object_id": holder, "enabled": true, "source_id": "probe",
                "properties": {}}
        }))
        .unwrap(),
    );
    let mut editor = rig.editor_with(scene);
    let mut store = rot_assets::AssetStore::open(rig.dir.path()).unwrap();
    store.import("probe", "probe.lua").unwrap();
    editor.assets = Some(store);
    editor.workspace.prefs.maximize_on_play = true;
    let windows = install(&rig.ctx);
    settle_windows(&mut rig, &mut editor, &windows);
    let scene_tile = parent_of(&editor, Pane::Scene);
    editor.pop_out(Pane::Game);
    let game = viewport_id(Pane::Game);
    windows.borrow_mut().focused.insert(game);
    unfocused(&mut rig, &mut editor, &windows, 3);
    assert!(editor.popped.contains(Pane::Game));
    assert!(!tile_visible(&editor, Pane::Game));

    // Ctrl+P in the Game view's window starts Play there.
    windows
        .borrow_mut()
        .events
        .insert(game, key(egui::Key::P, ctrl()));
    until(
        &mut rig,
        &mut editor,
        &windows,
        "Play and the keyboard lease",
        |editor, _| editor.runtime.is_playing() && editor.runtime.game_keyboard_focus().is_some(),
    );
    assert!(
        windows.borrow().shown.iter().any(|(id, _)| *id == game),
        "the Game view draws in its window"
    );
    // Maximize on Play leaves the main window's dock as it was.
    assert!(editor.game_view.maximized.is_none());
    assert!(tile_visible(&editor, Pane::Scene));
    assert_eq!(parent_of(&editor, Pane::Scene), scene_tile);
    assert!(editor
        .drawn_tree()
        .is_some_and(|tree| tile_of(tree, Pane::Scene).is_some()));

    // Its keys reach the script, though the main window has no focus.
    windows
        .borrow_mut()
        .events
        .insert(game, key(egui::Key::Space, egui::Modifiers::NONE));
    until(
        &mut rig,
        &mut editor,
        &windows,
        "the script's log",
        |editor, _| {
            editor
                .console
                .entries()
                .any(|entry| entry.text.contains("space reached the game"))
        },
    );
    // The script's grab goes to the Game view's window.
    until(&mut rig, &mut editor, &windows, "the grab", |_, windows| {
        grabs(windows).contains(&egui::CursorGrab::Locked)
    });
    assert!(editor.runtime.input_cursor_locked());

    // Stop from the main window releases it there.
    editor.command(Action::Play);
    until(&mut rig, &mut editor, &windows, "Stop", |editor, _| {
        !editor.runtime.in_play_mode()
    });
    until(
        &mut rig,
        &mut editor,
        &windows,
        "the release",
        |_, windows| grabs(windows).last() == Some(&egui::CursorGrab::None),
    );
    assert!(!editor.runtime.input_cursor_locked());
    assert!(editor.runtime.game_keyboard_focus().is_none());
    assert!(editor.popped.contains(Pane::Game), "still in its window");
}

/// P5B-259: an agent reads the saved views and goes to one by name.
#[test]
fn mcp_lists_saved_views_and_frames_one_by_name() {
    let mut rig = Rig::new();
    let (mut editor, windows) = popped_scene(&mut rig, cube_and_floor());
    let side = rot_render::CameraState {
        yaw: 1.2,
        ..OVERHEAD
    };
    editor.save_view("Side", side).unwrap();
    let authority = crate::bridge::Authority::test_approved();
    let inspect = editor.ai_capture_command(
        &authority,
        "scene",
        "viewport_inspect",
        &serde_json::json!({"view":"scene"}),
    );
    assert_eq!(
        inspect["result"]["saved_views"],
        serde_json::json!(["Side"])
    );
    let frame = |editor: &mut ComponentWorkspace, name: &str| {
        editor.ai_capture_command(
            &authority,
            "scene",
            "viewport_frame",
            &serde_json::json!({
                "expected_session_token":"scene",
                "expected_revision":editor.session.revision().to_string(),
                "saved_view":name,
            }),
        )
    };
    let gone = frame(&mut editor, "Back");
    assert_eq!(gone["error"]["code"], "no_saved_view", "{gone}");
    assert_eq!(editor.view.navigation.camera, Some(OVERHEAD));
    let moved = frame(&mut editor, "side");
    assert_eq!(moved["ok"], true, "{moved}");
    assert_eq!(moved["result"]["saved_view"], "side");
    assert_eq!(editor.view.navigation.camera, Some(side));
    unfocused(&mut rig, &mut editor, &windows, 2);
    assert_eq!(editor.view.navigation.camera, Some(side));
    assert_eq!(editor.session.revision(), 0);
    assert!(!editor.session.is_dirty());
}

#[test]
fn mcp_view_tools_read_a_popped_out_scene_and_game_view() {
    let mut rig = Rig::new();
    let (mut editor, windows) = popped_scene(&mut rig, cube_and_floor());
    let authority = crate::bridge::Authority::test_approved();
    let inspect = editor.ai_capture_command(
        &authority,
        "scene",
        "viewport_inspect",
        &serde_json::json!({"view":"scene"}),
    );
    assert_eq!(inspect["ok"], true, "{inspect}");
    let result = &inspect["result"];
    assert_eq!(result["view"], "scene");
    // The view the tools describe is the one in the Scene view's window.
    assert_eq!(
        editor.test_view_rect(rot_render::ViewKey::Scene),
        Some(scene_rect(&editor))
    );
    // eframe cannot take a screenshot of that window: the capture says so.
    let start = editor.ai_capture_command(
        &authority,
        "scene",
        "viewport_capture_start",
        &serde_json::json!({
            "view":"scene",
            "expected_session_token":"scene",
            "expected_revision":editor.session.revision().to_string(),
            "expected_view_revision":result["view_revision"],
        }),
    );
    assert_eq!(start["ok"], true, "{start}");
    let id = start["result"]["capture_id"].clone();
    unfocused(&mut rig, &mut editor, &windows, 2);
    let finished = editor.ai_capture_command(
        &authority,
        "scene",
        "viewport_capture_inspect",
        &serde_json::json!({"capture_id":id}),
    );
    assert_eq!(finished["result"]["status"], "failed", "{finished}");
    assert_eq!(
        finished["result"]["reason"], "viewport_in_own_window",
        "{finished}"
    );
    editor.clear_ai_capture();

    // A Game view in its own window is captured off screen, as when it
    // is not showing.
    editor.pop_out(Pane::Game);
    unfocused(&mut rig, &mut editor, &windows, 3);
    assert!(editor.popped.contains(Pane::Game));
    assert!(editor.can_capture_offscreen_game());
}

#[test]
fn popped_out_scene_and_game_views_come_back_after_a_restart_and_dock_back_on_close() {
    let mut rig = Rig::new();
    let mut editor = rig.editor();
    let windows = install(&rig.ctx);
    settle_windows(&mut rig, &mut editor, &windows);
    let scene_parent = parent_of(&editor, Pane::Scene);
    let game_parent = parent_of(&editor, Pane::Game);
    editor.pop_out(Pane::Scene);
    editor.pop_out(Pane::Game);
    for _ in 0..45 {
        pass(&mut rig, &mut editor, &windows, true, vec![]);
    }
    assert_eq!(
        read_layout(&rig)["popped"],
        serde_json::json!([
            {"pane": "Scene", "size": [420.0, 600.0]},
            {"pane": "Game", "size": [420.0, 600.0]},
        ])
    );
    drop(editor);

    let mut reopened = rig.editor();
    settle_windows(&mut rig, &mut reopened, &windows);
    let shown: Vec<_> = windows.borrow().shown.iter().map(|(id, _)| *id).collect();
    assert_eq!(shown, [viewport_id(Pane::Scene), viewport_id(Pane::Game)]);
    assert!(!tile_visible(&reopened, Pane::Scene));
    assert!(!tile_visible(&reopened, Pane::Game));
    assert!(reopened
        .test_view_rect(rot_render::ViewKey::Scene)
        .is_some());

    for (pane, parent) in [(Pane::Scene, scene_parent), (Pane::Game, game_parent)] {
        windows.borrow_mut().close.insert(viewport_id(pane));
        settle_windows(&mut rig, &mut reopened, &windows);
        assert!(!reopened.popped.contains(pane), "{pane:?}");
        assert!(tile_visible(&reopened, pane), "{pane:?}");
        assert_eq!(parent_of(&reopened, pane), parent, "{pane:?}");
    }
    assert!(windows.borrow().shown.is_empty());
    assert!(!reopened.game_in_own_window(&rig.ctx));
}

#[test]
fn without_native_windows_the_scene_and_game_views_pop_out_into_egui_windows() {
    let mut rig = Rig::new();
    let mut editor = rig.editor_with(cube_and_floor());
    let windows = install(&rig.ctx);
    rig.ctx.set_embed_viewports(true);
    settle_windows(&mut rig, &mut editor, &windows);
    editor.pop_out(Pane::Scene);
    editor.pop_out(Pane::Game);
    settle_windows(&mut rig, &mut editor, &windows);
    assert!(windows.borrow().shown.is_empty(), "no native window");
    assert!(!tile_visible(&editor, Pane::Scene));
    assert!(!tile_visible(&editor, Pane::Game));
    assert!(editor.pane_drawn(Pane::Scene));
    // The Scene view draws in its egui window, in the main window.
    let rect = editor.test_view_rect(rot_render::ViewKey::Scene).unwrap();
    assert!(
        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0)).contains_rect(rect)
    );
    // The game's input stays with the main window.
    assert!(!editor.game_in_own_window(&rig.ctx));
}

/// P5B-259: there is one Scene view; popped out it keeps the one camera,
/// so Save View saves what its window shows and Go to View moves it.
#[test]
fn saved_views_save_and_move_the_popped_out_scene_view() {
    let mut rig = Rig::new();
    let (mut editor, windows) = popped_scene(&mut rig, cube_and_floor());
    assert_eq!(editor.save_view_refusal(), None, "Save View is offered");
    let side = rot_render::CameraState {
        yaw: 1.2,
        pitch: 0.2,
        ..OVERHEAD
    };
    editor.save_view("Side", side).unwrap();
    assert_eq!(editor.scene_view.views.len(), 1);
    let kept = editor.saved_view_names();
    assert_eq!(kept, ["Side"]);
    // The window keeps drawing OVERHEAD until Shift+F1 in that window.
    send(
        &mut rig,
        &mut editor,
        &windows,
        key(egui::Key::F1, egui::Modifiers::SHIFT),
    );
    unfocused(&mut rig, &mut editor, &windows, 2);
    assert_eq!(editor.view.navigation.camera, Some(side));
    assert!(!editor.session.is_dirty());
}

/// A click at `point` in the popped-out Scene view: press, then release.
fn click_view(
    rig: &mut Rig,
    editor: &mut ComponentWorkspace,
    windows: &Rc<RefCell<Windows>>,
    point: egui::Pos2,
) {
    send(rig, editor, windows, vec![egui::Event::PointerMoved(point)]);
    send(rig, editor, windows, vec![button(point, true)]);
    send(rig, editor, windows, vec![button(point, false)]);
    unfocused(rig, editor, windows, 1);
}

/// P5B-259: Measure reads two surface points and changes nothing.
#[test]
fn measure_reads_two_surface_points_and_changes_nothing() {
    let mut rig = Rig::new();
    let (mut editor, windows) = popped_scene(&mut rig, cube_and_floor());
    editor.select(Some("floor".into()));
    editor.command(Action::Move);
    editor.command(Action::Measure);
    assert!(editor.measure.active());
    unfocused(&mut rig, &mut editor, &windows, 2);
    let rect = scene_rect(&editor);
    let matrices = OVERHEAD.matrices(rect.width() / rect.height()).unwrap();
    let before = editor.session.scene().clone();
    let expected = |editor: &ComponentWorkspace, point| {
        let hit = editor
            .preview
            .as_ref()
            .unwrap()
            .surface_at(&editor.meshes, matrices, rect, point, |_| false)
            .unwrap();
        glam::DVec3::from_array(hit.surface.position)
    };
    let on_cube = on_screen(rect, [0.0; 3]);
    let on_floor = on_screen(rect, [1.5, -1.0, 1.0]);
    let (a, b) = (expected(&editor, on_cube), expected(&editor, on_floor));
    assert!(a.y > 0.2, "the cube's top: {a}");
    assert!(
        b.y < -0.7 && b.y > -1.2 && (b.x - 1.5).abs() < 0.2,
        "the floor: {b}"
    );
    click_view(&mut rig, &mut editor, &windows, on_cube);
    click_view(&mut rig, &mut editor, &windows, on_floor);
    assert_eq!(editor.measure.points(), [a, b]);
    let (distance, parts) = component_collider::scene_measure::measurement(a, b);
    assert_eq!(distance, format!("{:.2}", (b - a).length()));
    assert!(parts.starts_with("X 1."), "{parts}");
    // A third click starts again.
    click_view(&mut rig, &mut editor, &windows, on_floor);
    assert_eq!(editor.measure.points(), [b]);
    // Nothing was selected, moved or changed, and the camera still zooms.
    assert_eq!(editor.selection, HashSet::from(["floor".to_owned()]));
    assert_eq!(editor.session.scene(), &before);
    assert_eq!(editor.session.revision(), 0);
    assert!(!editor.session.is_dirty());
    send(
        &mut rig,
        &mut editor,
        &windows,
        vec![egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, 2.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
        }],
    );
    unfocused(&mut rig, &mut editor, &windows, 1);
    assert!(editor.view.navigation.camera.unwrap().distance < OVERHEAD.distance);
    // Escape leaves the tool and forgets the measurement.
    send(
        &mut rig,
        &mut editor,
        &windows,
        key(egui::Key::Escape, egui::Modifiers::NONE),
    );
    assert!(!editor.measure.active());
    assert!(editor.measure.points().is_empty());
    assert_eq!(editor.session.scene(), &before);
}

#[test]
fn measure_snaps_to_a_vertex_with_the_vertex_snap_key_and_leaves_with_a_tool() {
    let mut rig = Rig::new();
    let (mut editor, windows) = popped_scene(&mut rig, cube_and_floor());
    editor.command(Action::Measure);
    unfocused(&mut rig, &mut editor, &windows, 2);
    // Shift+V, Snap Vertex to Vertex, snaps the points while measuring.
    send(
        &mut rig,
        &mut editor,
        &windows,
        key(egui::Key::V, egui::Modifiers::SHIFT),
    );
    assert!(editor.measure.vertex());
    assert!(!editor.transform_tool.vertex_armed);
    let rect = scene_rect(&editor);
    let matrices = OVERHEAD.matrices(rect.width() / rect.height()).unwrap();
    let corner = |editor: &mut ComponentWorkspace, point| {
        let mut cache = rot_render::VertexCache::default();
        let hit = editor
            .preview
            .as_ref()
            .unwrap()
            .vertex_at(
                &editor.meshes,
                matrices,
                rect,
                point,
                12.0,
                |_| true,
                &mut cache,
            )
            .unwrap();
        glam::DVec3::from_array(hit.position)
    };
    // Near, not on, the cube's top corner.
    let near = on_screen(rect, [0.5, 0.5, 0.5]) + egui::vec2(4.0, 3.0);
    let snapped = corner(&mut editor, near);
    assert!(
        (snapped.x.abs() - snapped.z.abs()).abs() < 1e-6 && snapped.x.abs() > 0.1,
        "a corner: {snapped}"
    );
    click_view(&mut rig, &mut editor, &windows, near);
    assert_eq!(editor.measure.points(), [snapped]);
    // Choosing another tool leaves Measure.
    editor.command(Action::Rotate);
    assert!(!editor.measure.active());
    assert!(editor.measure.points().is_empty());
}

#[test]
fn measure_on_empty_ground_uses_the_view_plane_only_when_orthographic() {
    let mut rig = Rig::new();
    let mut only_cube = cube_and_floor();
    only_cube.objects.retain(|object| object.id == "cube");
    let (mut editor, windows) = popped_scene(&mut rig, only_cube);
    editor.command(Action::Measure);
    unfocused(&mut rig, &mut editor, &windows, 2);
    let rect = scene_rect(&editor);
    let empty = on_screen(rect, [1.2, 0.0, 0.9]);
    assert!(rect.contains(empty));
    // Perspective: nothing under the pointer, no point.
    click_view(&mut rig, &mut editor, &windows, empty);
    assert!(editor.measure.points().is_empty());
    // Orthographic: the point on the view's plane through the target.
    let flat = rot_render::CameraState {
        orthographic: true,
        ..OVERHEAD
    };
    editor.view.navigation.camera = Some(flat);
    unfocused(&mut rig, &mut editor, &windows, 2);
    click_view(&mut rig, &mut editor, &windows, empty);
    let [point] = editor.measure.points() else {
        panic!("one point: {:?}", editor.measure.points());
    };
    let (view, _) = flat.matrices(1.0).unwrap();
    let forward = -glam::DVec3::new(
        f64::from(view[0][2]),
        f64::from(view[1][2]),
        f64::from(view[2][2]),
    );
    assert!(point.dot(forward).abs() < 1e-4, "on the plane: {point}");
    assert!(point.x > 0.6, "{point}");
}
