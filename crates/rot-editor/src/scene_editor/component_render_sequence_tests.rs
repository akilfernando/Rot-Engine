//! The Render Sequence window: what it offers, what it refuses, and that it
//! asks before it touches a folder that holds files.
use super::*;
use rot_scene::component_scene::{ComponentInstance, ComponentSession};
use rot_scene::timeline::Timeline;
use rot_scene::{Scene, Session};

fn scene_with_timeline() -> ComponentScene {
    let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    scene.objects[0].name = "Intro".into();
    scene.objects[0].components.push(ComponentInstance {
        id: "intro-timeline".into(),
        enabled: true,
        kind: Component::Timeline(Timeline {
            duration: 2.0,
            ..Default::default()
        }),
    });
    scene
}

struct Rig {
    dir: tempfile::TempDir,
    ctx: egui::Context,
    editor: ComponentWorkspace,
    time: f64,
}

impl Rig {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("game");
        std::fs::create_dir(&project).unwrap();
        let path = project.join("intro.scene.json");
        scene_with_timeline().save_new(&path).unwrap();
        let ctx = egui::Context::default();
        editor_theme::configure(&ctx);
        let editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(path).unwrap());
        Self {
            dir,
            ctx,
            editor,
            time: 0.0,
        }
    }

    /// The texts of one drawn frame.
    fn frame(&mut self) -> Vec<String> {
        self.time += 0.02;
        let mut output = self.ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1600.0, 1200.0),
                )),
                time: Some(self.time),
                ..Default::default()
            },
            |ui| {
                self.editor.show_workspace(ui, false);
            },
        );
        output.textures_delta.clear();
        let mut texts = Vec::new();
        for clipped in output.shapes {
            if let egui::Shape::Text(text) = clipped.shape {
                texts.push(text.galley.text().to_owned());
            }
        }
        texts
    }
}

#[test]
fn the_window_opens_on_the_scene_s_timeline_with_a_folder_beside_the_project() {
    let mut rig = Rig::new();
    rig.frame();
    let closed = rig.frame();
    assert!(!closed
        .iter()
        .any(|text| text == Text::RenderSequenceStart.plain()));
    rig.editor.open_render_sequence();
    for _ in 0..3 {
        rig.frame();
    }
    let texts = rig.frame();
    for shown in ["Intro", "1920 × 1080", "30", "1"] {
        assert!(texts.iter().any(|text| text == shown), "{shown}: {texts:?}");
    }
    let folder = rig.dir.path().join("game-renders").join("Intro");
    let window = &rig.editor.render_sequence;
    assert_eq!(window.timeline.as_deref(), Some("intro-timeline"));
    assert_eq!(Path::new(&window.folder), folder);
    assert_eq!(window.range, [0.0, 2.0]);
    assert!(!folder.exists(), "nothing is made before Render");
}

#[test]
fn a_run_goes_on_when_another_scene_opens() {
    let mut rig = Rig::new();
    rig.editor.open_render_sequence();
    rig.editor.render_sequence.samples = 8;
    let path = rig.editor.path.clone();
    let mut next = ComponentWorkspace::new(path.clone(), ComponentSession::open(path).unwrap());
    next.adopt_render_sequence(&mut rig.editor);
    assert!(next.render_sequence.open && !rig.editor.render_sequence.open);
    assert_eq!(next.render_sequence.samples, 8);
}

#[test]
fn settings_that_cannot_run_say_why() {
    let choice = timelines(&scene_with_timeline()).remove(0);
    assert_eq!(
        (choice.name.as_str(), choice.duration),
        ("Intro", Some(2.0))
    );
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("game");
    let mut window = RenderWindow::default();
    assert_eq!(
        window.refusal(None, &project),
        Some(Text::RenderSequenceNoTimeline)
    );
    window.pick(&choice, &project);
    assert_eq!(window.refusal(Some(&choice), &project), None);
    for (folder, why) in [
        ("", Text::RenderSequenceFolderNeeded),
        ("renders", Text::RenderSequenceFolderNeeded),
    ] {
        window.folder = folder.into();
        assert_eq!(window.refusal(Some(&choice), &project), Some(why));
    }
    window.folder = project.join("Assets/Intro").display().to_string();
    assert_eq!(
        window.refusal(Some(&choice), &project),
        Some(Text::RenderSequenceFolderAssets)
    );
    window.folder = root.path().join("out").display().to_string();
    window.whole = false;
    window.range = [1.0, 1.0];
    assert_eq!(
        window.refusal(Some(&choice), &project),
        Some(Text::RenderSequenceRangeEmpty)
    );
    window.range = [0.0, 3600.0];
    window.rate = "60";
    assert_eq!(window.refusal(Some(&choice), &project), None);
    let request = window.request("intro-timeline", false);
    assert_eq!(request.range, Some([0.0, 3600.0]));
    assert!(!request.replace);
}

#[test]
fn a_folder_with_files_is_asked_about_first() {
    let mut rig = Rig::new();
    let folder = rig.dir.path().join("out");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("frame_000000.png"), b"earlier").unwrap();
    std::fs::write(folder.join("notes.txt"), b"mine").unwrap();
    rig.editor.open_render_sequence();
    rig.frame();
    let window = &mut rig.editor.render_sequence;
    window.folder = folder.display().to_string();
    window.folder_chosen = true;
    window.asking = Some(inspect_folder(&folder).unwrap());
    rig.frame();
    let texts = rig.frame();
    let ask = Text::RenderSequenceReplaceAsk
        .plain()
        .replace("{count}", "1");
    assert!(texts.contains(&ask), "{texts:?}");
    assert!(texts
        .iter()
        .any(|text| text == Text::RenderSequenceReplace.plain()));
    assert!(!texts
        .iter()
        .any(|text| text == Text::RenderSequenceStart.plain()));
    assert!(rig.editor.render_sequence.job.is_none());
    assert_eq!(
        std::fs::read(folder.join("frame_000000.png")).unwrap(),
        b"earlier"
    );
}

#[test]
fn folder_names_and_times_read_well() {
    let folder = default_folder(Path::new("/work/game"), "Act 1: \"Door\"");
    assert_eq!(folder, Path::new("/work/game-renders/Act 1- -Door-"));
    assert_eq!(
        default_folder(Path::new("/work/game"), " "),
        Path::new("/work/game-renders/timeline")
    );
    let times = [8.6, 309.0, 3909.0].map(duration);
    assert_eq!(times, ["9 s", "5:09", "1:05:09"]);
}
