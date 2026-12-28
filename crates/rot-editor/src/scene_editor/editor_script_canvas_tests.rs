//! Panel and Inspector drawings: what they draw, when they run again, that
//! they run nothing while hidden, and what a failing or greedy one leaves.
use super::super::super::script_hint_tests::Rig;
use super::super::super::ComponentWorkspace;
use crate::console::Level;
use crate::workspace::{Action, Workspace};
use eframe::egui;
use rot_behavior::{CanvasShape, EditorDrawing};
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use rot_scene::PropertyValue;
use rot_scene::{Scene, Session};
use serde_json::json;

const CHART: &str = r#"
return {
    name = "Chart",
    arguments = { mode = "ok", scale = 2 },
    panel = { buttons = { "Count" }, height = 80, draw = function(canvas, context)
        local selected = context.selection[1]
        canvas.text(4, 10, selected and selected.name or "Nothing selected")
        for _, line in ipairs(context.report) do
            if line.kind == "row" then
                canvas.rect(0, 30, tonumber(line.value) * context.arguments.scale, 20, { fill = true })
                canvas.text(4, 60, line.text .. " " .. line.value)
            end
        end
        local mode = context.arguments.mode
        if mode == "loop" then
            while true do end
        elseif mode == "many" then
            for n = 1, 1100 do canvas.line(0, 0, n % 100, 10) end
        elseif mode == "edit" then
            editor.call("scene_delete", { object_id = selected.id })
        end
    end },
    run = function(editor)
        editor.report_row("Objects", #editor.call("scene_inspect").objects)
    end,
}
"#;

fn project(scripts: &[(&str, &str)]) -> (tempfile::TempDir, ComponentWorkspace) {
    let folder = tempfile::tempdir().unwrap();
    std::fs::create_dir(folder.path().join("Editor")).unwrap();
    for (file, text) in scripts {
        std::fs::write(folder.path().join("Editor").join(file), text).unwrap();
    }
    let path = folder.path().join("scene.scene.json");
    let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    scene.save_new(&path).unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
    (folder, editor)
}

/// The accessible names drawn last frame, with their values.
type Names = Vec<(String, String)>;

fn names(output: &egui::FullOutput) -> Names {
    output
        .platform_output
        .accesskit_update
        .as_ref()
        .map(|update| {
            update
                .nodes
                .iter()
                .filter_map(|(_, node)| {
                    Some((
                        node.label()?.to_owned(),
                        node.value().unwrap_or_default().to_owned(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn texts(output: &egui::FullOutput) -> Vec<String> {
    output
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Text(text) => Some(text.galley.job.text.clone()),
            _ => None,
        })
        .collect()
}

/// Frames of the Script Panels pane, or of nothing, with the accessible
/// tree on.
struct Pane {
    ctx: egui::Context,
    time: f64,
    size: egui::Vec2,
}

impl Pane {
    fn new() -> Self {
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        ctx.enable_accesskit();
        Self {
            ctx,
            time: 0.0,
            size: egui::vec2(480.0, 640.0),
        }
    }

    fn run(
        &mut self,
        editor: &mut ComponentWorkspace,
        events: Vec<egui::Event>,
        mut draw: impl FnMut(&mut egui::Ui, &mut ComponentWorkspace),
    ) -> egui::FullOutput {
        self.time += 1.0 / 60.0;
        let mut output = self.ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size)),
                time: Some(self.time),
                events,
                ..Default::default()
            },
            |ui| draw(ui, editor),
        );
        output.textures_delta.clear();
        output
    }

    /// One frame with the pane shown.
    fn shown(&mut self, editor: &mut ComponentWorkspace) -> egui::FullOutput {
        editor.run_queued_editor_script();
        self.run(editor, vec![], |ui, editor| {
            editor.script_panels_pane(ui, false)
        })
    }

    /// One frame with the pane hidden.
    fn hidden(&mut self, editor: &mut ComponentWorkspace) {
        editor.run_queued_editor_script();
        self.run(editor, vec![], |_, _| {});
    }

    fn click(&mut self, editor: &mut ComponentWorkspace, label: &str) {
        let id = editor.editor_scripts.panel.drawn[label];
        let pos = self.ctx.read_response(id).expect(label).rect.center();
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        for events in [
            vec![egui::Event::PointerMoved(pos)],
            vec![button(true)],
            vec![button(false)],
        ] {
            editor.run_queued_editor_script();
            self.run(editor, events, |ui, editor| {
                editor.script_panels_pane(ui, false)
            });
        }
        self.shown(editor);
    }
}

fn passes(editor: &ComponentWorkspace) -> usize {
    editor.editor_scripts.drawings.passes.get()
}

fn drawn(editor: &ComponentWorkspace, file: &str) -> (EditorDrawing, Option<String>) {
    let (drawing, error) = editor
        .editor_scripts
        .drawings
        .panel_drawing(file)
        .expect("drawn");
    (drawing.expect("a drawing"), error)
}

fn shown_texts(drawing: &EditorDrawing) -> Vec<&str> {
    drawing.texts().collect()
}

fn console(editor: &ComponentWorkspace, level: Level) -> Vec<String> {
    editor
        .console
        .entries()
        .filter(|entry| entry.level == level)
        .map(|entry| entry.text.clone())
        .collect()
}

fn set_mode(editor: &mut ComponentWorkspace, mode: &str) {
    editor.editor_scripts.remembered.insert(
        "chart.lua".into(),
        vec![
            ("mode".into(), PropertyValue::Text(mode.into())),
            ("scale".into(), PropertyValue::Number(2.0)),
        ],
    );
}

#[test]
fn a_panel_draws_its_report_and_runs_again_only_when_a_shown_input_changes() {
    let (_folder, mut editor) = project(&[("chart.lua", CHART)]);
    let objects = editor.session.scene().objects.clone();
    editor.select(None);
    let mut pane = Pane::new();
    let output = pane.shown(&mut editor);
    assert_eq!(passes(&editor), 1);
    let (drawing, error) = drawn(&editor, "chart.lua");
    assert_eq!(error, None);
    assert_eq!(shown_texts(&drawing), ["Nothing selected"]);
    // The box is the pane's width by the declared height, and has a name.
    assert_eq!(drawing.height, 80.0);
    assert!(drawing.width > 400.0, "{}", drawing.width);
    assert!(
        names(&output)
            .iter()
            .any(|(name, value)| name == "Chart drawing" && value == "Nothing selected"),
        "{:?}",
        names(&output)
    );

    // Nothing changed: no pass, however many frames.
    for _ in 0..5 {
        pane.shown(&mut editor);
    }
    assert_eq!(passes(&editor), 1);

    // A new selection draws again, with the selected object's name.
    editor.select(Some(objects[1].id.clone()));
    pane.shown(&mut editor);
    assert_eq!(passes(&editor), 2);
    assert_eq!(
        shown_texts(&drawn(&editor, "chart.lua").0),
        [objects[1].name.as_str()]
    );

    // A run's report draws a bar from its row.
    pane.click(&mut editor, "Count");
    assert_eq!(editor.session.history_position(), (0, 0));
    let (drawing, _) = drawn(&editor, "chart.lua");
    let width = 2.0 * objects.len() as f32;
    assert!(
        drawing.shapes.iter().any(|shape| matches!(shape,
            CanvasShape::Rect { min: [0.0, 30.0], max: [w, 50.0], fill: true, .. } if *w == width)),
        "{:?}",
        drawing.shapes
    );
    let counted = format!("Objects {}", objects.len());
    assert!(shown_texts(&drawing).contains(&counted.as_str()));
    let ran = passes(&editor);

    // Hidden: neither a selection, a scene edit nor a field change runs it.
    editor.select(Some(objects[2].id.clone()));
    pane.hidden(&mut editor);
    set_mode(&mut editor, "ok");
    editor
        .editor_scripts
        .remembered
        .get_mut("chart.lua")
        .unwrap()[1]
        .1 = PropertyValue::Number(3.0);
    pane.hidden(&mut editor);
    let renamed = editor.ai_command(
        "session",
        "scene_rename",
        &json!({"expected_session_token":"session",
            "expected_revision":editor.session.revision().to_string(),
            "object_id":objects[2].id, "name":"Renamed"}),
    );
    assert_eq!(renamed["ok"], true, "{renamed}");
    pane.hidden(&mut editor);
    assert_eq!(passes(&editor), ran, "no pass while the pane is hidden");
    // Shown again: one pass with everything that changed.
    pane.shown(&mut editor);
    pane.shown(&mut editor);
    assert_eq!(passes(&editor), ran + 1);
    let (drawing, _) = drawn(&editor, "chart.lua");
    assert_eq!(shown_texts(&drawing)[0], "Renamed");
    assert!(drawing.shapes.iter().any(|shape| matches!(shape,
        CanvasShape::Rect { max: [w, _], .. } if *w == 3.0 * objects.len() as f32)));
}

#[test]
fn a_failing_or_greedy_panel_draw_keeps_the_last_drawing_and_says_why_once() {
    let (_folder, mut editor) = project(&[("chart.lua", CHART)]);
    let objects = editor.session.scene().objects.clone();
    let before = serde_json::to_vec(editor.session.scene()).unwrap();
    editor.select(Some(objects[0].id.clone()));
    let mut pane = Pane::new();
    pane.shown(&mut editor);
    let good = drawn(&editor, "chart.lua").0;
    assert_eq!(shown_texts(&good), [objects[0].name.as_str()]);

    // An endless loop stops at the budget; the last drawing stays, with
    // the error under it and one Console line.
    set_mode(&mut editor, "loop");
    let started = std::time::Instant::now();
    let output = pane.shown(&mut editor);
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
    let stopped = "panel.draw stopped after 1000000 instructions";
    let (kept, error) = drawn(&editor, "chart.lua");
    assert_eq!(kept, good, "the last drawing is kept");
    assert_eq!(error.as_deref(), Some(stopped));
    assert!(
        texts(&output).iter().any(|text| text == stopped),
        "shown under it"
    );
    let line = format!("Editor/chart.lua: {stopped}");
    assert_eq!(console(&editor, Level::Error), std::slice::from_ref(&line));
    editor.select(Some(objects[1].id.clone()));
    pane.shown(&mut editor);
    assert_eq!(console(&editor, Level::Error), [line], "once per file text");

    // A draw function that tries to change the scene is refused.
    set_mode(&mut editor, "edit");
    pane.shown(&mut editor);
    let (kept, error) = drawn(&editor, "chart.lua");
    assert_eq!(kept, good);
    assert!(
        error
            .as_deref()
            .is_some_and(|error| error.contains("editor")),
        "{error:?}"
    );
    assert_eq!(serde_json::to_vec(editor.session.scene()).unwrap(), before);
    assert_eq!(editor.session.revision(), 0);

    // The 1,025th shape is dropped with one Console line; a working pass
    // clears the error.
    set_mode(&mut editor, "many");
    pane.shown(&mut editor);
    let (drawing, error) = drawn(&editor, "chart.lua");
    assert_eq!(error, None);
    assert_eq!(drawing.shapes.len(), rot_behavior::MAX_CANVAS_SHAPES);
    editor.select(Some(objects[2].id.clone()));
    pane.shown(&mut editor);
    let dropped: Vec<_> = console(&editor, Level::Warning)
        .into_iter()
        .filter(|line| line.contains("1024 shapes"))
        .collect();
    assert_eq!(dropped.len(), 1, "{dropped:?}");
}

const GAUGE: &str = r#"return { name = "Gauge", inspector = { script = "hinted.lua", height = 40,
    draw = function(canvas, object, properties)
        canvas.rect(0, 0, canvas.width * properties.speed / 10, 20, { fill = true })
        canvas.text(4, 30, ("%s %g"):format(object.name, properties.speed))
    end } }"#;

const SPEED: &str = r#"return {
    properties = { speed = { 5, min = 0, max = 10 } },
    on_update = function() end,
}"#;

fn inspector_drawing(rig: &Rig) -> (EditorDrawing, Option<String>) {
    let (drawing, error) = rig
        .editor
        .editor_scripts
        .drawings
        .inspector_drawing("gauge.lua")
        .expect("drawn");
    (drawing.expect("a drawing"), error)
}

#[test]
fn an_inspector_section_draws_the_object_s_values_and_runs_only_while_shown() {
    let mut rig = Rig::with_script(SPEED, json!({}), |_| {});
    let folder = rig.editor.path.parent().unwrap().to_owned();
    std::fs::create_dir(folder.join("Editor")).unwrap();
    std::fs::write(folder.join("Editor/gauge.lua"), GAUGE).unwrap();
    rig.editor.load_editor_scripts();
    rig.ctx.enable_accesskit();
    let name = rig.editor.session.scene().objects[0].name.clone();
    rig.frame(vec![]);
    rig.frame(vec![]);
    assert_eq!(passes(&rig.editor), 1);
    let (drawing, error) = inspector_drawing(&rig);
    assert_eq!(error, None);
    assert_eq!(shown_texts(&drawing), [format!("{name} 5").as_str()]);
    assert!(
        matches!(drawing.shapes[0], CanvasShape::Rect { max: [w, 20.0], .. }
        if (w - drawing.width / 2.0).abs() < 0.01)
    );
    // An Inspector drawing has no buttons.
    assert!(rig
        .editor
        .editor_scripts
        .by_file("gauge.lua")
        .is_some_and(|(_, declaration)| declaration
            .inspector
            .as_ref()
            .unwrap()
            .buttons
            .is_empty()));

    // A changed value draws again.
    let set = rig.mcp(json!({"operation":"set_script_number","name":"speed","value":7}));
    assert_eq!(set["ok"], true, "{set}");
    rig.frame(vec![]);
    assert_eq!(passes(&rig.editor), 2);
    assert_eq!(
        shown_texts(&inspector_drawing(&rig).0),
        [format!("{name} 7").as_str()]
    );

    // Another object in the Inspector: the section is not shown, so a new
    // value does not run it; showing it again does, once.
    let other = rig.editor.session.scene().objects[1].id.clone();
    let owner = rig.owner.clone();
    rig.editor.select(Some(other));
    rig.frame(vec![]);
    let set = rig.mcp(json!({"operation":"set_script_number","name":"speed","value":2}));
    assert_eq!(set["ok"], true, "{set}");
    for _ in 0..3 {
        rig.frame(vec![]);
    }
    assert_eq!(passes(&rig.editor), 2);
    rig.editor.select(Some(owner));
    rig.frame(vec![]);
    rig.frame(vec![]);
    assert_eq!(passes(&rig.editor), 3);
    assert_eq!(
        shown_texts(&inspector_drawing(&rig).0),
        [format!("{name} 2").as_str()]
    );

    // It keeps drawing in Play.
    rig.editor.command(Action::Play);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !rig.editor.runtime.in_play_mode() {
        assert!(
            std::time::Instant::now() < deadline,
            "{}",
            rig.editor.runtime.status
        );
        rig.frame(vec![]);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    // The Inspector shows the object once Play's first values arrive, which
    // can take more than two frames on a busy machine.
    let drawn_text = format!("{name} 2");
    let painted = |shapes: &[egui::epaint::ClippedShape]| {
        super::super::super::script_hint_tests::texts(shapes)
            .iter()
            .any(|(text, _)| *text == drawn_text)
    };
    let mut shapes = rig.frame(vec![]);
    while !painted(&shapes) && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(2));
        shapes = rig.frame(vec![]);
    }
    assert!(
        painted(&shapes),
        "the drawing is painted in Play: {:?} {:?}",
        super::super::super::script_hint_tests::texts(&shapes),
        rig.editor
            .editor_scripts
            .drawings
            .inspector_drawing("gauge.lua")
    );
}

#[test]
fn the_samples_draw_a_report_chart_and_a_drone_path() {
    // Rot Yard: Scene Report charts what Refresh counted.
    let sample = super::super::tests::sample_script("scene_report.lua");
    let (_folder, mut editor) = project(&[("scene_report.lua", &sample)]);
    let mut pane = Pane::new();
    pane.shown(&mut editor);
    let (drawing, error) = drawn(&editor, "scene_report.lua");
    assert_eq!(error, None);
    assert_eq!(shown_texts(&drawing), ["Press Refresh to count"]);
    pane.click(&mut editor, "Refresh");
    assert!(console(&editor, Level::Error).is_empty());
    let (drawing, error) = drawn(&editor, "scene_report.lua");
    assert_eq!(error, None);
    let bars = drawing
        .shapes
        .iter()
        .filter(|shape| matches!(shape, CanvasShape::Rect { fill: true, .. }))
        .count();
    assert_eq!(bars, 2, "{:?}", drawing.shapes);
    let count = editor.session.scene().objects.len().to_string();
    let labels = shown_texts(&drawing);
    assert!(
        labels.contains(&"Objects checked") && labels.contains(&count.as_str()),
        "{labels:?}"
    );

    // Script Layout: the drone's Inspector shows its note, rows and path.
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let tmp = root.join("target/tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let copy = tempfile::Builder::new()
        .prefix("script-layout-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    let sample = root.join("examples/content/script-layout");
    for folder in ["Assets", "Editor"] {
        std::fs::create_dir(copy.path().join(folder)).unwrap();
        for file in std::fs::read_dir(sample.join(folder)).unwrap() {
            let file = file.unwrap();
            std::fs::copy(file.path(), copy.path().join(folder).join(file.file_name())).unwrap();
        }
    }
    let path = copy.path().join("drones.scene.json");
    std::fs::copy(sample.join("drones.scene.json"), &path).unwrap();
    let (assets, issues) = rot_assets::AssetStore::open_project(copy.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.adopt_workspace(Workspace::at_for_test(copy.path().join("editor.json")));
    editor.assets = Some(assets);
    editor.load_editor_scripts();
    let walker = editor
        .session
        .scene()
        .objects
        .iter()
        .find(|object| object.name == "Walker")
        .unwrap()
        .id
        .clone();
    editor.select(Some(walker));
    let mut frames = Pane::new();
    frames.size = egui::vec2(1920.0, 2400.0);
    let mut output = None;
    for _ in 0..3 {
        output = Some(frames.run(&mut editor, vec![], |ui, editor| {
            editor.show_workspace(ui, false);
        }));
    }
    let output = output.unwrap();
    assert!(
        console(&editor, Level::Error).is_empty(),
        "{:?}",
        console(&editor, Level::Error)
    );
    let (drawing, error) = editor
        .editor_scripts
        .drawings
        .inspector_drawing("drone_path.lua")
        .unwrap_or_else(|| {
            panic!(
                "the drone path is not drawn; scripts {:?}, warnings {:?}, texts {:?}",
                editor
                    .editor_scripts
                    .listed()
                    .map(|(entry, _)| entry.file.clone())
                    .collect::<Vec<_>>(),
                console(&editor, Level::Warning),
                texts(&output)
            )
        });
    assert_eq!(error, None);
    let drawing = drawing.unwrap();
    assert!(drawing.shapes.len() >= 4, "{:?}", drawing.shapes);
    assert!(
        shown_texts(&drawing).contains(&"4 m, 0.5 s wait"),
        "{:?}",
        shown_texts(&drawing)
    );
    assert!(names(&output)
        .iter()
        .any(|(name, _)| name == "Drone Path drawing"));
    let drawn = texts(&output);
    assert!(
        drawn
            .iter()
            .any(|text| text.starts_with("Speeds are in metres")),
        "{drawn:?}"
    );
}
