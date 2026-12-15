use super::super::super::component_dock::{default_tree, load_layouts, side_by_side_tree, Pane};
use super::super::super::ComponentWorkspace;
use crate::console::Level;
use crate::workspace::{Action, Workspace};
use eframe::egui;
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use rot_scene::{Scene, Session};

const COPY_TOOL: &str = r#"
return {
    name = "Copy Tool",
    arguments = { count = 2 },
    panel = { buttons = { "Copy", "Count", "Fail" } },
    run = function(editor, args, context)
        assert(context.panel == true and context.object == nil)
        if context.button == "Copy" then
            local id = editor.selection()[1]
            for n = 1, args.count do
                local copy = editor.call("scene_duplicate", { object_ids = { id } })
                editor.report_object(copy.root_ids[1], "Copy " .. n)
            end
        elseif context.button == "Count" then
            local scene = editor.call("scene_inspect")
            editor.report("Objects: " .. #scene.objects)
            editor.report_object(scene.objects[1].id, scene.objects[1].name)
        else
            editor.report("never shown")
            error("stopped on purpose")
        end
    end,
}
"#;

fn project(scripts: &[(&str, &str)]) -> (tempfile::TempDir, ComponentWorkspace) {
    project_with(scripts, 0)
}

/// The demo scene with `extra` copies of its first root mesh, so that
/// `scene_inspect` takes several pages.
fn project_with(scripts: &[(&str, &str)], extra: usize) -> (tempfile::TempDir, ComponentWorkspace) {
    let folder = tempfile::tempdir().unwrap();
    std::fs::create_dir(folder.path().join("Editor")).unwrap();
    for (file, text) in scripts {
        std::fs::write(folder.path().join("Editor").join(file), text).unwrap();
    }
    let path = folder.path().join("scene.scene.json");
    let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    let mesh = scene
        .objects
        .iter()
        .find(|object| {
            object.parent.is_none()
                && object.components.iter().any(|component| {
                    matches!(
                        component.kind,
                        rot_scene::component_scene::Component::MeshRenderer { .. }
                    )
                })
        })
        .unwrap()
        .clone();
    for n in 0..extra {
        let mut copy = mesh.clone();
        copy.id = format!("extra-{n}");
        for component in &mut copy.components {
            component.id = format!("{}-extra-{n}", component.id);
        }
        scene.objects.push(copy);
    }
    scene.save_new(&path).unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
    (folder, editor)
}

fn scene_bytes(editor: &ComponentWorkspace) -> Vec<u8> {
    serde_json::to_vec(editor.session.scene()).unwrap()
}

fn errors(editor: &ComponentWorkspace) -> Vec<String> {
    editor
        .console
        .entries()
        .filter(|entry| entry.level == Level::Error)
        .map(|entry| entry.text.clone())
        .collect()
}

/// Frames of the pane alone. A queued run starts the next frame, as it
/// does in the editor.
struct PaneFrames {
    ctx: egui::Context,
    time: f64,
}

impl PaneFrames {
    fn new() -> Self {
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        Self { ctx, time: 0.0 }
    }

    fn run(
        &mut self,
        editor: &mut ComponentWorkspace,
        events: Vec<egui::Event>,
        draw: impl FnMut(&mut egui::Ui, &mut ComponentWorkspace),
    ) {
        let mut draw = draw;
        self.time += 1.0 / 60.0;
        self.ctx
            .run_ui(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(480.0, 640.0),
                    )),
                    time: Some(self.time),
                    events,
                    ..Default::default()
                },
                |ui| draw(ui, editor),
            )
            .textures_delta
            .clear();
    }

    fn frame(&mut self, editor: &mut ComponentWorkspace, events: Vec<egui::Event>) {
        editor.run_queued_editor_script();
        self.run(editor, events, |ui, editor| {
            editor.script_panels_pane(ui, false)
        });
    }

    /// The control the last frame drew with this label.
    fn control(&self, editor: &ComponentWorkspace, label: &str) -> egui::Response {
        let id = editor.editor_scripts.panel.drawn[label];
        self.ctx.read_response(id).expect(label)
    }

    fn click(&mut self, editor: &mut ComponentWorkspace, label: &str) {
        let pos = self.control(editor, label).rect.center();
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.frame(editor, vec![egui::Event::PointerMoved(pos)]);
        self.frame(editor, vec![button(true)]);
        self.frame(editor, vec![button(false)]);
        // The queued run starts here.
        self.frame(editor, vec![]);
    }
}

fn key(key: egui::Key) -> Vec<egui::Event> {
    [true, false]
        .map(|pressed| egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        })
        .into()
}

fn report(editor: &ComponentWorkspace) -> (Vec<String>, Option<String>) {
    let (lines, error) = editor.editor_scripts.panel.report("copy_tool.lua").unwrap();
    (lines, error.map(str::to_owned))
}

#[test]
fn a_panel_button_runs_the_typed_values_as_one_undo_step() {
    let (_folder, mut editor) = project(&[("copy_tool.lua", COPY_TOOL)]);
    // A panel script is not a Tools command.
    assert!(editor.editor_scripts.names().is_empty());
    let first = editor.session.scene().objects[0].id.clone();
    editor.select(Some(first));
    let before = scene_bytes(&editor);
    let count = editor.session.scene().objects.len();
    let mut pane = PaneFrames::new();
    pane.frame(&mut editor, vec![]);
    assert_eq!(
        editor.editor_scripts.panel.choice(),
        Some("copy_tool.lua"),
        "the only panel script is chosen"
    );

    // Tab past the picker into Count, then type a new value.
    pane.frame(&mut editor, key(egui::Key::Tab));
    pane.frame(&mut editor, key(egui::Key::Tab));
    assert!(pane.ctx.text_edit_focused(), "focus is in Count");
    pane.frame(&mut editor, vec![egui::Event::Text("3".into())]);
    pane.frame(&mut editor, key(egui::Key::Enter));
    pane.click(&mut editor, "Copy");

    assert!(errors(&editor).is_empty(), "{:?}", errors(&editor));
    assert_eq!(editor.session.scene().objects.len(), count + 3);
    assert_eq!(editor.session.history_position(), (1, 1));
    assert_eq!(editor.session.history_label(true), Some("Copy Tool"));
    assert_eq!(
        report(&editor),
        (
            vec!["Copy 1".into(), "Copy 2".into(), "Copy 3".into()],
            None
        )
    );
    editor.command(Action::Undo);
    assert_eq!(scene_bytes(&editor), before);
}

#[test]
fn a_read_only_refresh_leaves_no_undo_step_and_a_failed_run_keeps_the_report() {
    let (_folder, mut editor) = project(&[("copy_tool.lua", COPY_TOOL)]);
    let before = scene_bytes(&editor);
    let objects = editor.session.scene().objects.len();
    let mut pane = PaneFrames::new();
    pane.frame(&mut editor, vec![]);
    pane.frame(&mut editor, vec![]);
    pane.click(&mut editor, "Count");

    assert!(errors(&editor).is_empty(), "{:?}", errors(&editor));
    assert_eq!(editor.session.history_position(), (0, 0));
    assert_eq!(scene_bytes(&editor), before);
    let (lines, error) = report(&editor);
    assert_eq!(lines[0], format!("Objects: {objects}"));
    assert_eq!(error, None);

    pane.click(&mut editor, "Fail");
    let (kept, error) = report(&editor);
    assert_eq!(kept, lines, "a failed run keeps the last report");
    assert!(
        error
            .as_deref()
            .is_some_and(|error| error.contains("stopped on purpose")),
        "{error:?}"
    );
    assert_eq!(editor.session.history_position(), (0, 0));
    // The report draws the warning above the kept lines.
    pane.frame(&mut editor, vec![]);
    assert!(editor.editor_scripts.panel.drawn.contains_key(&lines[1]));
}

#[test]
fn clicking_a_report_row_selects_its_object() {
    let (_folder, mut editor) = project(&[("copy_tool.lua", COPY_TOOL)]);
    let first = editor.session.scene().objects[0].clone();
    let other = editor.session.scene().objects[1].id.clone();
    editor.select(Some(other));
    let mut pane = PaneFrames::new();
    pane.frame(&mut editor, vec![]);
    pane.frame(&mut editor, vec![]);
    pane.click(&mut editor, "Count");
    pane.frame(&mut editor, vec![]);

    pane.click(&mut editor, &first.name);
    assert_eq!(editor.selection.len(), 1);
    assert!(editor.selection.contains(&first.id));
    assert_eq!(editor.selection_anchor.as_deref(), Some(first.id.as_str()));
    assert_eq!(editor.session.history_position(), (0, 0));
}

#[test]
fn panel_buttons_are_disabled_in_play() {
    let (_folder, mut editor) = project(&[("copy_tool.lua", COPY_TOOL)]);
    let mut pane = PaneFrames::new();
    editor.command(Action::Play);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !editor.runtime.in_play_mode() {
        assert!(
            std::time::Instant::now() < deadline,
            "{}",
            editor.runtime.status
        );
        pane.run(&mut editor, vec![], |ui, editor| {
            editor.show_workspace(ui, false);
        });
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    pane.frame(&mut editor, vec![]);
    pane.frame(&mut editor, vec![]);
    assert_eq!(
        editor.editor_script_block(),
        Some(crate::strings::Text::EditorScriptStopPlay.plain())
    );
    for label in ["Copy", "Count", "Fail"] {
        assert!(!pane.control(&editor, label).enabled(), "{label}");
    }
    pane.click(&mut editor, "Copy");
    assert!(editor.editor_scripts.queued.is_none());
    assert!(editor
        .editor_scripts
        .panel
        .report("copy_tool.lua")
        .is_none());
}

#[test]
fn an_old_layout_file_loads_with_the_pane_hidden() {
    let folder = tempfile::tempdir().unwrap();
    let layout = folder.path().join("layout.json");
    let mut default = default_tree();
    let mut side_by_side = side_by_side_tree();
    for tree in [&mut default, &mut side_by_side] {
        let tile = tree.tiles.find_pane(&Pane::ScriptPanels).unwrap();
        tree.remove_recursively(tile);
        assert!(tree.tiles.find_pane(&Pane::ScriptPanels).is_none());
    }
    let saved = serde_json::json!({
        "format": "rot-editor-layout", "version": 1, "active": "default",
        "layouts": { "default": default, "side_by_side": side_by_side },
    });
    std::fs::write(&layout, saved.to_string()).unwrap();

    let (layouts, warning) = load_layouts(Some(&layout));
    assert!(warning.is_none() && layouts.loaded, "{warning:?}");
    for tree in [layouts.default, layouts.side_by_side] {
        let tile = tree.tiles.find_pane(&Pane::ScriptPanels).unwrap();
        assert!(!tree.is_visible(tile));
    }
}

#[test]
fn a_script_file_that_disappears_clears_the_choice() {
    let (folder, mut editor) = project(&[("copy_tool.lua", COPY_TOOL)]);
    let mut pane = PaneFrames::new();
    pane.frame(&mut editor, vec![]);
    pane.frame(&mut editor, vec![]);
    pane.click(&mut editor, "Count");
    assert_eq!(editor.editor_scripts.panel.choice(), Some("copy_tool.lua"));
    assert!(editor
        .editor_scripts
        .panel
        .report("copy_tool.lua")
        .is_some());

    std::fs::remove_file(folder.path().join("Editor/copy_tool.lua")).unwrap();
    // The pane is hidden for a frame, then shown again: it rereads Editor/.
    pane.run(&mut editor, vec![], |_, _| {});
    pane.frame(&mut editor, vec![]);
    assert_eq!(editor.editor_scripts.panel.choice(), None);
    assert!(editor
        .editor_scripts
        .panel
        .report("copy_tool.lua")
        .is_none());
    assert!(editor.editor_scripts.panel.drawn.is_empty());
}

#[test]
fn window_menu_shows_the_hidden_pane() {
    let (_folder, mut editor) = project(&[]);
    assert!(!editor.pane_visible(Pane::ScriptPanels));
    editor.command(Action::ToggleScriptPanels);
    assert!(editor.pane_visible(Pane::ScriptPanels));
    editor.command(Action::ToggleScriptPanels);
    assert!(!editor.pane_visible(Pane::ScriptPanels));
}

#[test]
fn the_sample_scene_report_lists_meshes_without_colliders_and_selects_them() {
    let sample = super::super::tests::sample_script("scene_report.lua");
    let (_folder, mut editor) = project_with(&[("scene_report.lua", &sample)], 40);
    assert!(editor.session.scene().objects.len() > 32, "three pages");
    let scene = editor.session.scene();
    let expected: Vec<String> = scene
        .objects
        .iter()
        .filter(|object| {
            let has = |kind: &str| {
                object
                    .components
                    .iter()
                    .any(|component| serde_json::to_value(&component.kind).unwrap()["type"] == kind)
            };
            has("mesh_renderer") && !has("collider")
        })
        .map(|object| object.id.clone())
        .collect();
    assert!(
        !expected.is_empty(),
        "the demo scene has meshes without colliders"
    );
    let before = scene_bytes(&editor);
    let mut pane = PaneFrames::new();
    pane.frame(&mut editor, vec![]);
    pane.frame(&mut editor, vec![]);

    pane.click(&mut editor, "Refresh");
    assert!(errors(&editor).is_empty(), "{:?}", errors(&editor));
    let (lines, error) = editor
        .editor_scripts
        .panel
        .report("scene_report.lua")
        .unwrap();
    assert_eq!(error, None);
    // A heading, three rows and a separator, then one line per object.
    assert_eq!(lines.len(), expected.len() + 5, "{lines:?}");
    assert_eq!(lines[0], "Meshes Without Colliders");
    assert_eq!(lines[1], "Objects checked");
    let order = &editor.editor_scripts.panel.order;
    assert_eq!(
        order[..5],
        [
            "heading:Meshes Without Colliders".to_owned(),
            format!(
                "row:Objects checked={}",
                editor.session.scene().objects.len()
            ),
            format!("row:Without a collider={}", expected.len()),
            "progress:Objects not listed below".to_owned(),
            "separator".to_owned(),
        ]
    );
    assert_eq!(editor.session.history_position(), (0, 0));

    pane.click(&mut editor, "Select Them");
    assert!(errors(&editor).is_empty(), "{:?}", errors(&editor));
    let mut selected: Vec<_> = editor.selection.iter().cloned().collect();
    selected.sort();
    let mut wanted = expected.clone();
    wanted.sort();
    assert_eq!(selected, wanted);
    assert_eq!(scene_bytes(&editor), before);
    assert_eq!(editor.session.history_position(), (0, 0));
}

const LAID_OUT: &str = r#"
return {
    name = "Laid Out",
    panel = { buttons = { "Refresh" } },
    run = function(editor)
        editor.report_heading("Summary")
        editor.report_row("Objects", 12)
        editor.report_separator()
        editor.report_progress("Checked", 0.25)
        editor.report("after")
        for n = 1, 600 do editor.report("row " .. n) end
    end,
}
"#;

#[test]
fn a_report_draws_a_heading_a_row_a_separator_and_a_progress_bar_in_order_within_the_cap() {
    let (_folder, mut editor) = project(&[("laid_out.lua", LAID_OUT)]);
    let mut pane = PaneFrames::new();
    pane.frame(&mut editor, vec![]);
    pane.frame(&mut editor, vec![]);
    pane.click(&mut editor, "Refresh");
    assert!(errors(&editor).is_empty(), "{:?}", errors(&editor));
    pane.frame(&mut editor, vec![]);
    let order = &editor.editor_scripts.panel.order;
    assert_eq!(
        order[..5],
        [
            "heading:Summary",
            "row:Objects=12",
            "separator",
            "progress:Checked",
            "text:after",
        ]
    );
    // The new rows count toward the same 500-line cap, then one note.
    assert_eq!(
        order.len(),
        rot_behavior::MAX_EDITOR_SCRIPT_REPORT_LINES + 1
    );
    assert_eq!(
        order.last().unwrap(),
        "text:Report truncated after 500 lines."
    );
    // The progress bar is a real widget with its label and percentage.
    let bar = pane.control(&editor, "progress:Checked");
    assert!(bar.rect.width() > 100.0, "{:?}", bar.rect);
}
