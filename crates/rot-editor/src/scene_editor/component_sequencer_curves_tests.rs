//! The Timeline pane's Curves view, driven through the pane with egui events.
use super::super::component_timeline::{curves_test_channel, curves_test_geometry};
use super::*;
use rot_scene::component_scene::ComponentSession;
use rot_scene::timeline::{CurvePreset, TimelineEase};

/// The Timeline sample with the lift's first stretch on an Ease In Out
/// curve, open in an editor with the Timeline pane on the Director.
struct Pane {
    _project: tempfile::TempDir,
    editor: ComponentWorkspace,
    ctx: egui::Context,
    time: f64,
    part: String,
}

impl Pane {
    fn new() -> Self {
        let sample = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/content/timeline/lift-and-door.scene.json")
            .canonicalize()
            .unwrap();
        let mut scene = ComponentScene::read_project_scene(&sample).unwrap();
        let director = scene
            .objects
            .iter_mut()
            .find(|o| o.id == "director")
            .unwrap();
        let part = director
            .components
            .iter_mut()
            .find(|part| matches!(part.kind, Component::Timeline(_)))
            .unwrap();
        let Component::Timeline(timeline) = &mut part.kind else {
            unreachable!()
        };
        let lift = &mut timeline.tracks[0];
        assert_eq!(lift.target, "lift");
        lift.keys[0].ease = TimelineEase::Curve;
        lift.keys[0].curve = Some(CurvePreset::EaseInOut.handles());
        let part = part.id.clone();
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("scene.json");
        scene.save_new(&path).unwrap();
        let editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let mut pane = Self {
            _project: project,
            editor,
            ctx: egui::Context::default(),
            time: 0.0,
            part,
        };
        crate::editor_theme::configure(&pane.ctx);
        let part = pane.part.clone();
        pane.editor.open_sequencer("director", &part);
        pane.editor.update_sequencer(&pane.ctx);
        pane
    }

    fn frame(&mut self, events: Vec<egui::Event>) {
        self.time += 0.02;
        let editor = &mut self.editor;
        let mut output = self.ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 700.0),
                )),
                time: Some(self.time),
                events,
                ..Default::default()
            },
            |ui| editor.sequencer_pane(ui, false),
        );
        output.textures_delta.clear();
    }

    fn timeline(&self) -> Timeline {
        let director = self
            .editor
            .session
            .scene()
            .objects
            .iter()
            .find(|o| o.id == "director");
        director
            .unwrap()
            .components
            .iter()
            .find_map(|part| match &part.kind {
                Component::Timeline(timeline) => Some(timeline.clone()),
                _ => None,
            })
            .unwrap()
    }

    fn click(&mut self, at: egui::Pos2) {
        self.frame(vec![egui::Event::PointerMoved(at), button(at, true)]);
        self.frame(vec![button(at, false)]);
    }

    /// Press at `start`, move by `by` in three steps, release. The session
    /// is unchanged until the release.
    fn drag(&mut self, start: egui::Pos2, by: egui::Vec2) {
        let revision = self.editor.session.revision();
        self.frame(vec![egui::Event::PointerMoved(start), button(start, true)]);
        for step in 1..=3 {
            let at = start + by * step as f32 / 3.0;
            self.frame(vec![egui::Event::PointerMoved(at)]);
            assert_eq!(self.editor.session.revision(), revision, "no edit mid-drag");
        }
        self.frame(vec![button(start + by, false)]);
        self.frame(vec![]);
    }
}

fn button(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

#[test]
fn curves_view_drags_a_value_a_time_and_a_handle_each_as_one_undo_step() {
    let mut pane = Pane::new();
    let part = pane.part.clone();
    let original = pane.timeline();
    let revision = pane.editor.session.revision();
    let undo = pane.editor.session.history_position().0;

    // Opening the view changes nothing.
    pane.editor.sequencer.curves = true;
    for _ in 0..3 {
        pane.frame(vec![]);
    }
    assert_eq!(pane.editor.session.revision(), revision);
    assert!(!pane.editor.session.is_dirty());
    assert!(
        curves_test_geometry(&pane.ctx, &part).is_some(),
        "the plot is drawn"
    );

    // Hide every line but Position Y by clicking the other names.
    for channel in (0..9).filter(|channel| *channel != 1) {
        let id = curves_test_channel(&pane.ctx, &part, channel).unwrap();
        let at = pane.ctx.read_response(id).unwrap().rect.center();
        pane.click(at);
    }
    pane.frame(vec![]);
    assert_eq!(
        pane.editor.session.revision(),
        revision,
        "hiding is not an edit"
    );
    // The view refits to the one line: the lift's Y runs from 0.2 to 3.2.
    let (inner, bounds) = curves_test_geometry(&pane.ctx, &part).unwrap();
    assert!(bounds.value.0 > -0.5 && bounds.value.1 < 4.0, "{bounds:?}");
    assert_eq!(bounds.time, (0.0, original.duration));

    // Dragging the lift's key at 2.5 s up raises its Y only.
    let lift = &original.tracks[0].keys[1];
    let start = bounds.point(inner, lift.time, lift.translation[1]);
    pane.drag(start, egui::vec2(0.0, -40.0));
    assert_eq!(pane.editor.session.history_position().0, undo + 1);
    let raised = pane.timeline();
    let y = raised.tracks[0].keys[1].translation[1];
    assert!(y > lift.translation[1] + 0.1, "{y}");
    let mut expected = original.clone();
    expected.tracks[0].keys[1].translation[1] = y;
    assert_eq!(raised, expected, "one channel of one key changed");
    // The stopped preview follows the edit.
    pane.frame(vec![]);
    assert_eq!(
        pane.editor.sequencer.prepared.as_ref().unwrap().timeline,
        raised
    );

    // Dragging it sideways retimes the key and keeps its value.
    let (inner, bounds) = curves_test_geometry(&pane.ctx, &part).unwrap();
    let start = bounds.point(inner, 2.5, y);
    pane.drag(start, egui::vec2(-30.0, 2.0));
    assert_eq!(pane.editor.session.history_position().0, undo + 2);
    let moved = pane.timeline();
    let key = &moved.tracks[0].keys[1];
    assert!(key.time < 2.5 && key.time > 0.0, "{}", key.time);
    assert_eq!(key.translation[1], y);

    // The lift's first stretch is a curve: its second handle sits at
    // (2/3, 1) of the stretch on the selected Y line.
    let (inner, bounds) = curves_test_geometry(&pane.ctx, &part).unwrap();
    let (from, to) = (&moved.tracks[0].keys[0], &moved.tracks[0].keys[1]);
    let handle_time = from.time + 2.0 / 3.0 * (to.time - from.time);
    let start = bounds.point(inner, handle_time, to.translation[1]);
    pane.drag(start, egui::vec2(0.0, -30.0));
    assert_eq!(pane.editor.session.history_position().0, undo + 3);
    let shaped = pane.timeline();
    let handles = shaped.tracks[0].keys[0].curve.unwrap();
    let before = CurvePreset::EaseInOut.handles();
    assert_eq!(handles[..2], before[..2], "the first handle stays");
    // A dragged handle lands on thousandths.
    assert!((handles[2] - before[2]).abs() <= 0.001, "{handles:?}");
    assert!(handles[3] > 1.0, "the stretch now overshoots: {handles:?}");
    let mut expected = moved.clone();
    expected.tracks[0].keys[0].curve = Some(handles);
    assert_eq!(shaped, expected, "only the handle changed");

    // Escape during a drag leaves everything as it was.
    let revision = pane.editor.session.revision();
    let (inner, bounds) = curves_test_geometry(&pane.ctx, &part).unwrap();
    let start = bounds.point(inner, to.time, to.translation[1]);
    pane.frame(vec![egui::Event::PointerMoved(start), button(start, true)]);
    pane.frame(vec![egui::Event::PointerMoved(
        start + egui::vec2(0.0, 40.0),
    )]);
    pane.frame(vec![egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    pane.frame(vec![button(start + egui::vec2(0.0, 40.0), false)]);
    pane.frame(vec![]);
    assert_eq!(pane.editor.session.revision(), revision);

    for _ in 0..3 {
        pane.editor.command(crate::workspace::Action::Undo);
    }
    assert_eq!(pane.timeline(), original);
}

#[test]
fn a_locked_timeline_plots_but_drags_change_nothing() {
    let mut pane = Pane::new();
    let part = pane.part.clone();
    pane.editor.sequencer.curves = true;
    pane.editor.scene_view.locked.insert("director".into());
    pane.editor.refresh_view();
    pane.frame(vec![]);
    pane.frame(vec![]);
    let revision = pane.editor.session.revision();
    let original = pane.timeline();
    let (inner, bounds) = curves_test_geometry(&pane.ctx, &part).unwrap();
    let lift = &original.tracks[0].keys[1];
    let start = bounds.point(inner, lift.time, lift.translation[1]);
    pane.drag(start, egui::vec2(0.0, -40.0));
    assert_eq!(pane.editor.session.revision(), revision);
    assert_eq!(pane.timeline(), original);
}
