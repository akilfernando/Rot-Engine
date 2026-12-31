//! Window → Audio Mixer: the pane in old layouts, a fader edit and its Undo,
//! live values and peaks from Play, Mute and Solo reaching Play, and no idle
//! repaint. No test opens an audio device.
use super::super::component_audio_settings::{AudioEdit, CompressorPatch};
use super::super::component_dock::{default_tree, load_layouts, side_by_side_tree, Pane};
use super::super::ComponentWorkspace;
use crate::workspace::{Action, Workspace};
use eframe::egui;
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use rot_scene::{Scene, Session};
use std::path::Path;
use std::time::{Duration, Instant};

/// Sets Music to 0.3 when Play starts, as a game's options menu would.
const QUIET_MUSIC: &str = r#"return {
    on_start = function(_, _, host)
        host.audio.set_bus_volume("Music", 0.3)
        host.audio.start_clock(240, 3)
    end,
}"#;

fn project(script: bool) -> (tempfile::TempDir, ComponentWorkspace) {
    let folder = tempfile::tempdir().unwrap();
    let mut legacy = Scene::empty("mixer");
    legacy
        .objects
        .push(rot_scene::Object::cube("speaker", None));
    let mut scene = ComponentScene::from_legacy(&Session::new(legacy).unwrap()).unwrap();
    if script {
        std::fs::write(folder.path().join("quiet.lua"), QUIET_MUSIC).unwrap();
        let id = scene.objects[0].id.clone();
        scene.objects[0].components.push(
            serde_json::from_value(serde_json::json!({
                "id":"quiet-script","enabled":true,"type":"script","source_kind":"asset",
                "binding":{"object_id":id,"enabled":true,"source_id":"quiet","properties":{}}
            }))
            .unwrap(),
        );
    }
    let path = folder.path().join("scene.scene.json");
    scene.save_new(&path).unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
    if script {
        let mut store = rot_assets::AssetStore::open(folder.path()).unwrap();
        store.import("quiet", "quiet.lua").unwrap();
        editor.assets = Some(store);
    }
    (folder, editor)
}

/// The project file's bytes, or none before it is written.
fn project_bytes(folder: &Path) -> Option<Vec<u8>> {
    std::fs::read_dir(folder)
        .unwrap()
        .filter_map(Result::ok)
        .find(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .ends_with(".rot-project.json")
        })
        .map(|entry| std::fs::read(entry.path()).unwrap())
}

fn music_volume(editor: &ComponentWorkspace) -> f32 {
    editor
        .audio_settings
        .buses
        .iter()
        .find(|bus| bus.id == "music")
        .unwrap()
        .volume
}

/// Frames of the pane alone.
struct PaneFrames {
    ctx: egui::Context,
    time: f64,
    /// The last frame as a screen reader gets it.
    nodes: Vec<(egui::accesskit::NodeId, egui::accesskit::Node)>,
}

impl PaneFrames {
    fn new() -> Self {
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        ctx.enable_accesskit();
        Self {
            ctx,
            time: 0.0,
            nodes: Vec::new(),
        }
    }

    /// One frame; returns how soon it asked to be drawn again.
    fn frame(&mut self, editor: &mut ComponentWorkspace, events: Vec<egui::Event>) -> Duration {
        self.time += 1.0 / 60.0;
        let mut output = self.ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900.0, 520.0),
                )),
                time: Some(self.time),
                events,
                ..Default::default()
            },
            |ui| editor.audio_mixer_pane(ui, false),
        );
        output.textures_delta.clear();
        self.nodes = output.platform_output.accesskit_update.unwrap().nodes;
        output.viewport_output[&egui::ViewportId::ROOT].repaint_delay
    }

    /// The number the field called `name` shows in the strip whose fader is
    /// `fader`, and whether it can be edited.
    fn number(&self, fader: egui::Id, name: &str) -> Option<(f64, bool)> {
        let left = f64::from(self.response(fader).rect.left());
        self.nodes.iter().find_map(|(_, node)| {
            let across = node.bounds()?.x0 - left;
            // The meter is to the left of the fader.
            let inside = (-40.0..150.0).contains(&across);
            (inside && node.label() == Some(name))
                .then(|| Some((node.numeric_value()?, !node.is_disabled())))?
        })
    }

    fn response(&self, id: egui::Id) -> egui::Response {
        self.ctx.read_response(id).expect("drawn last frame")
    }

    fn click(&mut self, editor: &mut ComponentWorkspace, id: egui::Id) {
        let pos = self.response(id).rect.center();
        self.frame(editor, vec![egui::Event::PointerMoved(pos)]);
        self.frame(editor, vec![button(pos, true)]);
        self.frame(editor, vec![button(pos, false)]);
        self.frame(editor, vec![]);
    }

    /// Drag a fader from its middle to `share` of its length from the top,
    /// optionally pressing Escape before letting go.
    fn drag(&mut self, editor: &mut ComponentWorkspace, id: egui::Id, share: f32, escape: bool) {
        let rect = self.response(id).rect;
        let from = rect.center();
        let to = egui::pos2(from.x, rect.top() + rect.height() * share);
        self.frame(editor, vec![egui::Event::PointerMoved(from)]);
        self.frame(editor, vec![button(from, true)]);
        self.frame(editor, vec![egui::Event::PointerMoved(to)]);
        if escape {
            let key = |pressed| egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: Some(egui::Key::Escape),
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            self.frame(editor, vec![key(true), key(false)]);
        }
        self.frame(editor, vec![button(to, false)]);
        self.frame(editor, vec![]);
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
fn an_old_layout_file_loads_with_the_mixer_hidden_and_the_window_item_shows_it() {
    let folder = tempfile::tempdir().unwrap();
    let layout = folder.path().join("layout.json");
    let mut default = default_tree();
    let mut side_by_side = side_by_side_tree();
    for tree in [&mut default, &mut side_by_side] {
        let tile = tree.tiles.find_pane(&Pane::AudioMixer).unwrap();
        tree.remove_recursively(tile);
        assert!(tree.tiles.find_pane(&Pane::AudioMixer).is_none());
    }
    let saved = serde_json::json!({
        "format": "rot-editor-layout", "version": 1, "active": "default",
        "layouts": { "default": default, "side_by_side": side_by_side },
    });
    std::fs::write(&layout, saved.to_string()).unwrap();
    let (layouts, warning) = load_layouts(Some(&layout));
    assert!(warning.is_none() && layouts.loaded, "{warning:?}");
    for tree in [layouts.default, layouts.side_by_side] {
        let tile = tree.tiles.find_pane(&Pane::AudioMixer).unwrap();
        assert!(!tree.is_visible(tile));
    }

    let (_folder, mut editor) = project(false);
    assert!(!editor.pane_visible(Pane::AudioMixer));
    editor.command(Action::ToggleAudioMixer);
    assert!(editor.pane_visible(Pane::AudioMixer));
    editor.command(Action::ToggleAudioMixer);
    assert!(!editor.pane_visible(Pane::AudioMixer));
}

#[test]
fn a_fader_release_is_the_audio_page_edit_as_one_undo_step() {
    let (folder, mut editor) = project(false);
    let mut pane = PaneFrames::new();
    pane.frame(&mut editor, vec![]);
    pane.frame(&mut editor, vec![]);
    let order: Vec<_> = editor.audio_mixer.drawn.keys().cloned().collect();
    assert!(order.iter().any(|id| id == "master") && order.len() >= 4);
    let original = project_bytes(folder.path());
    let steps = editor.session.history_position();
    let fader = editor.audio_mixer.drawn["music"].fader;
    assert!(pane.response(fader).enabled());

    // Escape while dragging puts the fader back and edits nothing.
    pane.drag(&mut editor, fader, 0.6, true);
    assert_eq!(music_volume(&editor), 1.0);
    assert_eq!(editor.session.history_position(), steps);
    assert_eq!(project_bytes(folder.path()), original);

    // Released, the drag is one edit.
    pane.drag(&mut editor, fader, 0.6, false);
    let volume = music_volume(&editor);
    assert!(volume > 0.2 && volume < 0.6, "{volume}");
    assert_eq!(editor.session.history_position().0, steps.0 + 1);
    let edited = project_bytes(folder.path()).expect("the project file is written");

    // The Audio page's edit of the same value writes the same bytes.
    let (other, mut page) = project(false);
    let before = page.audio_settings.clone();
    page.publish_audio_edit(
        &before,
        AudioEdit::SetVolume {
            bus_id: "music".into(),
            volume,
        },
    )
    .unwrap();
    assert_eq!(project_bytes(other.path()).unwrap(), edited);

    editor.command(Action::Undo);
    assert_eq!(music_volume(&editor), 1.0);
    assert_eq!(editor.session.history_position().0, steps.0);
    // Undo puts the project file back as it was, here by removing the file
    // the edit created.
    assert_eq!(project_bytes(folder.path()), original);
    editor.command(Action::Redo);
    assert_eq!(project_bytes(folder.path()).unwrap(), edited);
}

#[test]
fn the_mixer_asks_for_no_repaint_while_stopped() {
    let (_folder, mut editor) = project(false);
    let mut pane = PaneFrames::new();
    for _ in 0..4 {
        pane.frame(&mut editor, vec![]);
    }
    for _ in 0..4 {
        assert_eq!(pane.frame(&mut editor, vec![]), Duration::MAX);
    }
}

#[test]
fn play_shows_script_volumes_and_peaks_read_only_and_solo_reaches_play() {
    let (_folder, mut editor) = project(true);
    // The editor's own frames poll Play; the pane is drawn in its own context.
    let ctx = egui::Context::default();
    crate::editor_theme::configure(&ctx);
    let mut time = 0.0;
    let mut workspace_frame = |editor: &mut ComponentWorkspace| {
        time += 1.0 / 60.0;
        let mut output = ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                time: Some(time),
                ..Default::default()
            },
            |ui| {
                editor.show_workspace(ui, false);
            },
        );
        output.textures_delta.clear();
    };
    let mut pane = PaneFrames::new();
    workspace_frame(&mut editor);
    editor.command(Action::Play);
    workspace_frame(&mut editor);
    // Play opens no device here; these stand in for what one would play.
    editor
        .runtime
        .inject_audio_peaks([("master".to_owned(), 0.5), ("music".to_owned(), 0.5)].into());
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        workspace_frame(&mut editor);
        pane.frame(&mut editor, vec![]);
        let drawn = editor.audio_mixer.drawn.get("music").copied();
        if drawn.is_some_and(|drawn| (drawn.volume - 0.3).abs() < 1e-4 && drawn.meter > 0.0) {
            break;
        }
        assert!(Instant::now() < deadline, "Play did not show Music at 0.3");
        std::thread::sleep(Duration::from_millis(2));
    }
    // The script's clock is shown while it runs.
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut seen = std::collections::BTreeSet::new();
    while seen.len() < 4 {
        workspace_frame(&mut editor);
        pane.frame(&mut editor, vec![]);
        if let Some((_, beat, tempo)) = editor.audio_mixer.beat {
            assert_eq!(tempo, 240.0);
            assert!((1..=3).contains(&beat), "{beat}");
            seen.extend(editor.audio_mixer.beat.map(|(bar, beat, _)| (bar, beat)));
        }
        assert!(Instant::now() < deadline, "the clock did not run: {seen:?}");
        std::thread::sleep(Duration::from_millis(2));
    }
    let music = editor.audio_mixer.drawn["music"];
    assert!((music.meter - 0.5).abs() < 1e-4, "{music:?}");
    assert_eq!(editor.audio_mixer.drawn["sfx"].meter, 0.0);
    // The authored value is unchanged, and the fader cannot change it.
    assert_eq!(music_volume(&editor), 1.0);
    assert!(!pane.response(music.fader).enabled());

    // Solo on Music reaches the running Play; Mute stays usable too.
    assert!(pane.response(music.mute).enabled());
    pane.click(&mut editor, music.solo.unwrap());
    let expected = rot_app::audio::BusMonitor {
        soloed: ["music".to_owned()].into(),
        ..Default::default()
    };
    assert_eq!(editor.runtime.bus_monitor(), &expected);
    let deadline = Instant::now() + Duration::from_secs(10);
    while editor.runtime.bus_monitor_in_play() != Some(expected.clone()) {
        workspace_frame(&mut editor);
        assert!(Instant::now() < deadline, "Solo did not reach Play");
        std::thread::sleep(Duration::from_millis(2));
    }

    // With no new peaks the meter falls a fixed step per Play frame.
    editor
        .runtime
        .inject_audio_peaks([("music".to_owned(), 0.0)].into());
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        workspace_frame(&mut editor);
        pane.frame(&mut editor, vec![]);
        let meter = editor.audio_mixer.drawn["music"].meter;
        if meter < 0.45 {
            assert!(meter > 0.0 || editor.audio_mixer.meters.is_empty());
            break;
        }
        assert!(Instant::now() < deadline, "the meter did not fall: {meter}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn a_bus_with_a_compressor_shows_its_reduction_from_play() {
    let (_folder, mut editor) = project(false);
    let before = editor.audio_settings.clone();
    editor
        .publish_audio_edit(
            &before,
            AudioEdit::SetCompressor {
                bus_id: "master".into(),
                compressor: Some(CompressorPatch::whole(Default::default())),
            },
        )
        .unwrap();
    let mut pane = PaneFrames::new();
    pane.frame(&mut editor, vec![]);
    // Stopped, Master shows no reduction; buses without one show no bar.
    assert_eq!(editor.audio_mixer.drawn["master"].reduction, Some(0.0));
    assert_eq!(editor.audio_mixer.drawn["music"].reduction, None);

    let ctx = egui::Context::default();
    crate::editor_theme::configure(&ctx);
    let mut time = 0.0;
    let mut workspace_frame = |editor: &mut ComponentWorkspace| {
        time += 1.0 / 60.0;
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                time: Some(time),
                ..Default::default()
            },
            |ui| {
                editor.show_workspace(ui, false);
            },
        );
        output.textures_delta.clear();
    };
    workspace_frame(&mut editor);
    editor.command(Action::Play);
    workspace_frame(&mut editor);
    editor
        .runtime
        .inject_audio_reductions([("master".to_owned(), 6.0)].into());
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        workspace_frame(&mut editor);
        pane.frame(&mut editor, vec![]);
        let shown = editor.audio_mixer.drawn["master"].reduction;
        if shown.is_some_and(|reduction| (reduction - 6.0).abs() < 1e-4) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "Play did not show 6 dB: {shown:?}"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(editor.audio_mixer.drawn["music"].reduction, None);

    // With no new reduction the reading falls back towards 0.
    editor.runtime.inject_audio_reductions(Default::default());
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        workspace_frame(&mut editor);
        pane.frame(&mut editor, vec![]);
        let shown = editor.audio_mixer.drawn["master"].reduction.unwrap();
        if shown < 5.0 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the reading did not fall: {shown}"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn edit(editor: &mut ComponentWorkspace, edit: AudioEdit) {
    let before = editor.audio_settings.clone();
    editor.publish_audio_edit(&before, edit).unwrap();
}

fn volume_of(editor: &ComponentWorkspace, id: &str) -> f32 {
    editor
        .audio_settings
        .buses
        .iter()
        .find(|bus| bus.id == id)
        .unwrap()
        .volume
}

#[test]
fn capture_apply_rename_and_remove_a_snapshot_are_one_undo_step_each() {
    let (_folder, mut editor) = project(false);
    let mut pane = PaneFrames::new();
    pane.frame(&mut editor, vec![]);
    pane.frame(&mut editor, vec![]);
    assert!(editor.audio_mixer.snapshots_drawn.rows.is_empty());
    let steps = editor.session.history_position().0;

    // Capture with no name typed stores the volumes now as Snapshot 1.
    edit(
        &mut editor,
        AudioEdit::SetVolume {
            bus_id: "music".into(),
            volume: 0.25,
        },
    );
    let capture = editor.audio_mixer.snapshots_drawn.capture.unwrap();
    pane.click(&mut editor, capture);
    let snapshot = &editor.audio_settings.snapshots[0];
    assert_eq!(snapshot.name, "Snapshot 1");
    assert_eq!(snapshot.volumes["music"], 0.25);
    assert_eq!(snapshot.volumes.len(), 4, "every bus: {snapshot:?}");
    assert_eq!(editor.session.history_position().0, steps + 2);

    // Apply sets the buses back to it after a change.
    edit(
        &mut editor,
        AudioEdit::SetVolume {
            bus_id: "music".into(),
            volume: 0.9,
        },
    );
    let (apply, _) = editor.audio_mixer.snapshots_drawn.rows["Snapshot 1"];
    pane.click(&mut editor, apply);
    assert_eq!(volume_of(&editor, "music"), 0.25);
    assert_eq!(editor.session.history_position().0, steps + 4);
    editor.command(Action::Undo);
    assert_eq!(volume_of(&editor, "music"), 0.9);
    editor.command(Action::Redo);
    assert_eq!(volume_of(&editor, "music"), 0.25);

    // Rename, as the name field commits it.
    edit(
        &mut editor,
        AudioEdit::RenameSnapshot {
            name: "Snapshot 1".into(),
            new_name: " Calm ".into(),
        },
    );
    assert_eq!(editor.audio_settings.snapshots[0].name, "Calm");
    assert_eq!(editor.session.history_position().0, steps + 5);
    editor.command(Action::Undo);
    assert_eq!(editor.audio_settings.snapshots[0].name, "Snapshot 1");
    editor.command(Action::Redo);
    pane.frame(&mut editor, vec![]);
    assert!(editor.audio_mixer.snapshots_drawn.rows.contains_key("Calm"));

    // Remove, and Undo brings it back.
    let (_, remove_calm) = editor.audio_mixer.snapshots_drawn.rows["Calm"];
    pane.click(&mut editor, remove_calm);
    assert!(editor.audio_settings.snapshots.is_empty());
    assert_eq!(editor.session.history_position().0, steps + 6);
    editor.command(Action::Undo);
    assert_eq!(editor.audio_settings.snapshots[0].name, "Calm");

    // A clash with another name is refused and changes nothing.
    pane.click(&mut editor, capture);
    let before = editor.audio_settings.clone();
    assert!(editor
        .publish_audio_edit(
            &before,
            AudioEdit::RenameSnapshot {
                name: "Snapshot 1".into(),
                new_name: "calm".into(),
            },
        )
        .is_err());
    assert_eq!(editor.audio_settings, before);
}

#[test]
fn a_snapshot_captured_with_effects_applies_them_as_one_undo_step_and_reopens() {
    use rot_scene::audio_mixer::BusEffects;
    let (folder, mut editor) = project(false);
    let mut pane = PaneFrames::new();
    let effects_of = |editor: &ComponentWorkspace, id: &str| {
        let buses = &editor.audio_settings.buses;
        buses.iter().find(|bus| bus.id == id).unwrap().effects()
    };
    let set = |editor: &mut ComponentWorkspace, value: serde_json::Value| {
        edit(editor, serde_json::from_value(value).unwrap());
    };
    let box_ticked = |editor: &ComponentWorkspace| editor.audio_mixer.snapshots_drawn.effects;
    pane.frame(&mut editor, vec![]);
    pane.frame(&mut editor, vec![]);
    let (effects_box, ticked) = box_ticked(&editor).unwrap();
    let capture = editor.audio_mixer.snapshots_drawn.capture.unwrap();
    assert!(!ticked, "off at first");

    // Snapshot 1 holds the plain mix with its effects, all of them off.
    pane.click(&mut editor, effects_box);
    assert!(box_ticked(&editor).unwrap().1);
    let steps = editor.session.history_position().0;
    pane.click(&mut editor, capture);
    assert_eq!(editor.session.history_position().0, steps + 1);
    let plain = &editor.audio_settings.snapshots[0];
    assert_eq!(plain.effects.len(), 4, "every bus: {plain:?}");
    assert_eq!(plain.effects["music"], BusEffects::default());
    // The box is off again, so Snapshot 2 holds volumes only and no mark.
    assert!(!box_ticked(&editor).unwrap().1);
    pane.click(&mut editor, capture);
    assert!(!editor.audio_settings.snapshots[1].holds_effects());
    assert_eq!(editor.audio_mixer.snapshots_drawn.marked, ["Snapshot 1"]);

    // Muffle the mix. Applying volumes only leaves the effects alone.
    for value in [
        serde_json::json!({"action":"set_low_pass","bus_id":"music","cutoff_hz":600}),
        serde_json::json!({"action":"set_echo","bus_id":"sfx","amount":0.3,"time_ms":120}),
        serde_json::json!({"action":"set_compressor","bus_id":"master","compressor":{}}),
        serde_json::json!({"action":"set_volume","bus_id":"music","volume":0.4}),
    ] {
        set(&mut editor, value);
    }
    let muffled = editor.audio_settings.buses.clone();
    let (apply, _) = editor.audio_mixer.snapshots_drawn.rows["Snapshot 2"];
    pane.click(&mut editor, apply);
    assert_eq!(volume_of(&editor, "music"), 1.0);
    assert_eq!(effects_of(&editor, "music").low_pass_hz, Some(600.0));
    editor.command(Action::Undo);
    assert_eq!(editor.audio_settings.buses, muffled);

    // Applying Snapshot 1 takes every effect away with the volume, in one step.
    let steps = editor.session.history_position().0;
    let (apply, _) = editor.audio_mixer.snapshots_drawn.rows["Snapshot 1"];
    pane.click(&mut editor, apply);
    assert_eq!(editor.session.history_position().0, steps + 1);
    assert_eq!(volume_of(&editor, "music"), 1.0);
    for bus in ["master", "music", "sfx", "ui"] {
        assert_eq!(effects_of(&editor, bus), BusEffects::default(), "{bus}");
    }
    editor.command(Action::Undo);
    assert_eq!(editor.audio_settings.buses, muffled);

    // Typing its name ticks the box, and capturing over it keeps the kind.
    editor.audio_mixer.snapshot_name = "Snapshot 1".into();
    pane.frame(&mut editor, vec![]);
    assert!(box_ticked(&editor).unwrap().1);
    pane.click(&mut editor, capture);
    let again = &editor.audio_settings.snapshots[0];
    assert_eq!(again.volumes["music"], 0.4);
    assert_eq!(again.effects["music"].low_pass_hz, Some(600.0));
    assert_eq!(again.effects["sfx"].echo_ms, 120.0);

    // Save and reopen gives the same snapshots.
    let saved = editor.audio_settings.clone();
    editor.command(Action::Save);
    drop(editor);
    let path = folder.path().join("scene.scene.json");
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    assert_eq!(editor.audio_settings, saved);

    // Unticking the box makes it a snapshot of volumes only.
    editor.audio_mixer.snapshot_name = "Snapshot 1".into();
    let mut pane = PaneFrames::new();
    pane.frame(&mut editor, vec![]);
    pane.frame(&mut editor, vec![]);
    let effects_box = box_ticked(&editor).unwrap().0;
    pane.click(&mut editor, effects_box);
    assert!(!box_ticked(&editor).unwrap().1);
    let capture = editor.audio_mixer.snapshots_drawn.capture.unwrap();
    pane.click(&mut editor, capture);
    assert!(!editor.audio_settings.snapshots[0].holds_effects());
    assert!(editor.audio_mixer.snapshots_drawn.marked.is_empty());
}

#[test]
fn a_duck_edit_is_one_undo_step_and_play_shows_how_far_it_holds_the_bus() {
    let (_folder, mut editor) = project(false);
    edit(
        &mut editor,
        AudioEdit::Add {
            bus_id: "voice".into(),
            name: "Voice".into(),
        },
    );
    let steps = editor.session.history_position().0;
    let duck = || {
        serde_json::from_value::<AudioEdit>(serde_json::json!({
            "action":"set_duck","bus_id":"music","duck":{"listen_to":"voice","amount_db":12}
        }))
        .unwrap()
    };
    edit(&mut editor, duck());
    let music = |editor: &ComponentWorkspace| {
        editor
            .audio_settings
            .buses
            .iter()
            .find(|bus| bus.id == "music")
            .unwrap()
            .duck
            .clone()
    };
    let set = music(&editor).unwrap();
    assert_eq!((set.listen_to.as_str(), set.amount_db), ("voice", 12.0));
    assert_eq!(editor.session.history_position().0, steps + 1);
    editor.command(Action::Undo);
    assert_eq!(music(&editor), None);
    editor.command(Action::Redo);
    assert!(music(&editor).is_some());

    // Voice cannot be removed while Music ducks under it.
    let before = editor.audio_settings.clone();
    let error = editor
        .publish_audio_edit(
            &before,
            AudioEdit::Remove {
                bus_id: "voice".into(),
            },
        )
        .unwrap_err()
        .to_string();
    assert!(error.contains("which does not exist"), "{error}");
    // Nor can Voice duck back under Music.
    let error = editor
        .publish_audio_edit(
            &before,
            serde_json::from_value(serde_json::json!({
                "action":"set_duck","bus_id":"voice","duck":{"listen_to":"music"}
            }))
            .unwrap(),
        )
        .unwrap_err()
        .to_string();
    assert!(error.contains("in a ring"), "{error}");

    // Stopped, the strip shows 0 held; in Play, the reading from the Duck.
    let mut pane = PaneFrames::new();
    pane.frame(&mut editor, vec![]);
    assert_eq!(editor.audio_mixer.drawn["music"].ducked, Some(0.0));
    assert_eq!(editor.audio_mixer.drawn["voice"].ducked, None);
    let ctx = egui::Context::default();
    crate::editor_theme::configure(&ctx);
    let mut time = 0.0;
    let mut workspace_frame = |editor: &mut ComponentWorkspace| {
        time += 1.0 / 60.0;
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                time: Some(time),
                ..Default::default()
            },
            |ui| {
                editor.show_workspace(ui, false);
            },
        );
        output.textures_delta.clear();
    };
    workspace_frame(&mut editor);
    editor.command(Action::Play);
    workspace_frame(&mut editor);
    editor
        .runtime
        .inject_audio_ducks([("music".to_owned(), 9.0)].into());
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        workspace_frame(&mut editor);
        pane.frame(&mut editor, vec![]);
        let shown = editor.audio_mixer.drawn["music"].ducked;
        if shown.is_some_and(|held| (held - 9.0).abs() < 1e-4) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "Play did not show 9 dB: {shown:?}"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    // Read only in Play: Capture is disabled. Between frames egui reports the
    // frame before the last, which can still be the stopped one.
    pane.frame(&mut editor, vec![]);
    let capture = editor.audio_mixer.snapshots_drawn.capture.unwrap();
    assert!(!pane.response(capture).enabled());
}

/// The player is held to the same script and the engine alone in
/// `rot-player`'s `snapshot_move_tests.rs`, so the two cannot differ.
#[test]
fn play_shows_effects_on_the_way_and_moves_them_as_the_engine_alone_does() {
    use super::super::component_hierarchy_runtime::tests::Play;
    use rot_scene::audio_mixer::{AudioMixerSettings, BusEffects};
    let settings: AudioMixerSettings = serde_json::from_str(include_str!(
        "../../../rot-behavior/fixtures/snapshot_moves.json"
    ))
    .unwrap();
    let mut play = Play::with_script(include_str!(
        "../../../rot-behavior/fixtures/snapshot_moves.lua"
    ));
    let mut engine = rot_behavior::Engine::new(rot_behavior::Limits::default()).unwrap();
    let session = rot_behavior::SceneSession::new(Vec::new(), "moves".into())
        .with_audio_settings(settings.clone());
    let mut alone = engine
        .reset_component_with_session(play.editor.session.scene(), 0, false, session)
        .unwrap();
    // Play reads the mixer from the project file.
    let before = play.editor.audio_settings.clone();
    play.editor
        .observed_audio()
        .unwrap()
        .replace_audio_settings(&before, settings.clone())
        .unwrap();
    play.editor.refresh_audio_settings();
    assert_eq!(play.editor.audio_settings, settings);
    let mut pane = PaneFrames::new();
    let mut moving = 0;
    let mut shown = std::collections::BTreeMap::<&str, std::collections::BTreeSet<u64>>::new();
    for tick in 1..=45 {
        play.step_to(tick);
        while alone.tick() < tick {
            engine.step(&mut alone).unwrap();
        }
        let frame = play.editor.live_inspector_frame().unwrap();
        assert_eq!(frame.tick, tick);
        let mixer = std::sync::Arc::clone(&frame.audio_mix.as_ref().unwrap().mixer);
        assert_eq!(&mixer, alone.audio_mixer(), "tick {tick}");
        pane.frame(&mut play.editor, vec![]);
        for bus in &settings.buses {
            let drawn = play.editor.audio_mixer.drawn[&bus.id];
            let reached = mixer.effects(&bus.id);
            assert_eq!(drawn.effects, reached, "tick {tick}");
            // Each moving value is on the strip, read only, and gone with
            // its effect.
            let (eq, compressor) = (reached.eq, reached.compressor);
            let reverb = (reached.reverb > 0.0).then_some(reached);
            let echo = (reached.echo > 0.0).then_some(reached);
            for (name, value) in [
                ("Low Frequency", eq.map(|eq| eq.low_hz)),
                ("High Gain", eq.map(|eq| eq.high_db)),
                ("Mid Width", eq.map(|eq| eq.mid_octaves)),
                ("Threshold", compressor.map(|c| c.threshold_db)),
                ("Ratio", compressor.map(|c| c.ratio)),
                ("Makeup", compressor.map(|c| c.makeup_db)),
                ("Reverb Size", reverb.map(|e| e.reverb_size)),
                ("Reverb Damping", reverb.map(|e| e.reverb_damping)),
                ("Echo Time", echo.map(|e| e.echo_ms)),
                ("Echo Feedback", echo.map(|e| e.echo_feedback_db)),
            ] {
                let drawn = pane.number(drawn.fader, name);
                let value = value.map(|value| (f64::from(value), false));
                assert_eq!(drawn, value, "tick {tick}, {} {name}", bus.name);
                if let Some((value, _)) = value {
                    shown.entry(name).or_default().insert(value.to_bits());
                }
            }
        }
        moving += usize::from(!mixer.effect_fades.is_empty());
    }
    assert!(moving > 30, "{moving} ticks with a move");
    assert_eq!(shown.len(), 10, "{shown:?}");
    // Master's compressor and Music's equaliser were seen on the way.
    assert!(shown["Ratio"].len() > 10 && shown["High Gain"].len() > 10);
    assert_eq!(alone.audio_mixer().effects("music"), BusEffects::default());
    // Play changed nothing in the project.
    assert_eq!(play.editor.audio_settings, settings);
}
