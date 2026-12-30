//! Window → Version Control: the list, the keyboard, the difference of a
//! scene in words, and no work while nothing changes. Every repository is a
//! new one in a temporary folder.
use super::super::super::version_control::tests::{fed, isolated_git, printed, setup};
use super::super::super::version_control::{Gate, Git};
use super::super::ComponentWorkspace;
use super::*;
use crate::workspace::Workspace;
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use rot_scene::{Scene, Session};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// A project at the top of its own repository, with one commit.
pub(super) struct Fixture {
    pub folder: tempfile::TempDir,
    pub git: Git,
    pub editor: ComponentWorkspace,
    ctx: egui::Context,
    time: f64,
    size: egui::Vec2,
}

impl Fixture {
    pub fn new() -> Option<Self> {
        let folder = tempfile::tempdir().unwrap();
        let git = isolated_git(folder.path())?;
        let project = folder.path().join("game");
        std::fs::create_dir_all(project.join("Assets")).unwrap();
        let mut legacy = Scene::empty("yard");
        legacy
            .objects
            .push(rot_scene::Object::cube("gate-door", None));
        let mut scene = ComponentScene::from_legacy(&Session::new(legacy).unwrap()).unwrap();
        scene.objects[0].name = "Gate Door".into();
        let path = project.join("yard.scene.json");
        scene.save_new(&path).unwrap();
        std::fs::write(project.join("Assets/gate.lua"), "return { 1 }\n").unwrap();
        assert!(setup(&git, &project, &["init", "-q", "-b", "main"]));
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
        editor.version_control.git = Some(git.clone());
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let mut fixture = Self {
            folder,
            git,
            editor,
            ctx,
            time: 0.0,
            size: egui::vec2(1100.0, 600.0),
        };
        fixture.commit_all("Start");
        Some(fixture)
    }

    pub fn project(&self) -> PathBuf {
        self.folder.path().join("game")
    }

    pub fn commit_all(&mut self, message: &str) {
        let project = self.project();
        assert!(setup(&self.git, &project, &["add", "-A"]));
        assert!(setup(&self.git, &project, &["commit", "-q", "-m", message]));
    }

    pub fn write(&self, path: &str, text: &str) {
        let path = self.project().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// One frame of the pane; the text it drew, and how soon it asked to be
    /// drawn again.
    pub fn frame(&mut self, events: Vec<egui::Event>) -> (String, Duration) {
        self.time += 1.0 / 60.0;
        let input = egui::RawInput {
            focused: true,
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size)),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let editor = &mut self.editor;
        let mut output = self.ctx.run_ui(input, |ui| {
            // The editor polls before a frame is drawn and in it.
            editor.poll_version_control(&ui.ctx().clone());
            editor.poll_version_control(&ui.ctx().clone());
            let asks = editor.version_control_asks();
            editor.version_control_pane(ui, asks);
            editor.version_control_dialogs(&ui.ctx().clone());
        });
        output.textures_delta.clear();
        fn text(shape: &egui::Shape, all: &mut String) {
            match shape {
                egui::Shape::Text(text) => {
                    all.push_str(text.galley.text());
                    all.push('\n');
                }
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| text(shape, all)),
                _ => {}
            }
        }
        let mut all = String::new();
        for clipped in &output.shapes {
            text(&clipped.shape, &mut all);
        }
        let delay = output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        (all, delay)
    }

    /// Frames until the pane shows `text`; what it drew then.
    pub fn until(&mut self, text: &str) -> String {
        self.until_drawn(text, |all| all.contains(text))
    }

    pub fn until_drawn(&mut self, what: &str, ready: impl Fn(&str) -> bool) -> String {
        let start = Instant::now();
        loop {
            let (all, _) = self.frame(vec![]);
            if ready(&all) {
                // One more: a response is read a frame after it was drawn.
                return self.frame(vec![]).0;
            }
            assert!(
                start.elapsed() < Duration::from_secs(120),
                "never drew {what:?}, last was:\n{all}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    pub fn click(&mut self, name: &str) {
        // A panel that just came takes one frame to find its size.
        self.frame(vec![]);
        let id = *self
            .editor
            .version_control_pane
            .drawn
            .get(name)
            .or_else(|| self.editor.version_control_pane.history.drawn.get(name))
            .unwrap_or_else(|| panic!("no {name}"));
        let pos = self
            .ctx
            .read_response(id)
            .unwrap_or_else(|| panic!("{name} was not drawn"))
            .rect
            .center();
        self.frame(vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            self.frame(vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        self.frame(vec![]);
    }

    pub fn type_text(&mut self, text: &str) {
        self.frame(vec![egui::Event::Text(text.into())]);
        self.frame(vec![]);
    }

    /// An edit of the open scene that is not saved.
    pub fn rename_object(&mut self, name: &str) {
        let editor = &mut self.editor;
        let result = editor.ai_command(
            "session",
            "scene_rename",
            &serde_json::json!({
                "expected_session_token": "session",
                "expected_revision": editor.session.revision().to_string(),
                "object_id": editor.session.scene().objects[0].id,
                "name": name,
            }),
        );
        assert_eq!(result["ok"], true, "{result}");
        assert!(editor.session.is_dirty());
    }

    fn head(&self) -> String {
        printed(&self.git, &self.project(), &["log", "-1", "--format=%s"])
            .trim()
            .to_owned()
    }

    fn committed(&self) -> Vec<String> {
        let args = ["show", "--name-only", "--format=", "HEAD"];
        printed(&self.git, &self.project(), &args)
            .lines()
            .map(str::to_owned)
            .collect()
    }

    pub fn key(&mut self, key: egui::Key) {
        self.frame(
            [true, false]
                .map(|pressed| egui::Event::Key {
                    key,
                    physical_key: Some(key),
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                })
                .to_vec(),
        );
    }

    pub fn read_again(&mut self) {
        let reads = self.editor.version_control.reads();
        self.editor.version_control.request();
        let start = Instant::now();
        while self.editor.version_control.reads() == reads {
            self.frame(vec![]);
            assert!(start.elapsed() < Duration::from_secs(120), "no read");
            std::thread::sleep(Duration::from_millis(2));
        }
        self.frame(vec![]);
    }
}

#[test]
fn a_changed_scene_shows_its_words_and_the_arrow_keys_move_on() {
    let Some(mut fixture) = Fixture::new() else {
        return;
    };
    fixture.until("Nothing has changed");
    let path = fixture.project().join("yard.scene.json");
    let text = std::fs::read_to_string(&path).unwrap();
    let mut scene: serde_json::Value = serde_json::from_str(&text).unwrap();
    scene["scene"]["objects"][0]["transform"]["translation"][0] = serde_json::json!(4.5);
    std::fs::write(&path, serde_json::to_string_pretty(&scene).unwrap()).unwrap();
    fixture.write("Assets/gate.lua", "return { 2 }\n");
    fixture.write("Assets/new.lua", "return {}\n");
    fixture.read_again();
    let all = fixture.until("3 changed");
    assert!(all.contains("main"), "{all}");
    assert!(all.contains("Choose a file"), "{all}");

    fixture.click("yard.scene.json");
    let all = fixture.until("Gate Door");
    for word in ["Position", "4.5", "Before", "After"] {
        assert!(all.contains(word), "{word} in {all}");
    }
    // The list is sorted: the arrow goes up to the files in Assets.
    fixture.key(egui::Key::ArrowUp);
    fixture.until("+ return {}");
    fixture.key(egui::Key::ArrowUp);
    let all = fixture.until("+ return { 2 }");
    assert!(all.contains("- return { 1 }"), "{all}");

    // What is on show follows the file.
    fixture.write("Assets/gate.lua", "return { 3 }\n");
    fixture.read_again();
    fixture.until("+ return { 3 }");
    // Nothing is left to do, so nothing is drawn again.
    let (_, delay) = fixture.frame(vec![]);
    let (_, later) = fixture.frame(vec![]);
    assert!(delay.min(later) > Duration::from_secs(1), "{later:?}");
}

#[test]
fn a_narrow_pane_puts_the_difference_below() {
    let Some(mut fixture) = Fixture::new() else {
        return;
    };
    fixture.size = egui::vec2(360.0, 700.0);
    fixture.write("Assets/gate.lua", "return { 2 }\n");
    fixture.until("1 changed");
    fixture.click("Assets/gate.lua");
    fixture.until("+ return { 2 }");
}

#[test]
fn the_pane_says_why_it_has_nothing_to_show() {
    let Some(mut fixture) = Fixture::new() else {
        return;
    };
    fixture.editor.workspace.prefs.show_version_control = false;
    fixture.until("turned off in Preferences");
    fixture.editor.workspace.prefs.show_version_control = true;
    fixture.until("Nothing has changed");
    let project = fixture.project();
    std::fs::rename(project.join(".git"), project.join("moved")).unwrap();
    fixture.read_again();
    fixture.until("not in a Git repository");
}

#[test]
fn read_again_reads_a_history_that_took_too_long() {
    let Some(mut fixture) = Fixture::new() else {
        return;
    };
    fixture.write("Assets/gate.lua", "return { 2 }\n");
    fixture.commit_all("Open the gate");
    fixture.read_again();
    fixture.click("History");
    fixture.until("Open the gate");
    fixture.click("Open the gate");
    fixture.until("+ return { 2 }");
    fixture.editor.version_control_pane.history.time_out();
    fixture.until("longer than 5 seconds");
    fixture.click("read");
    // The commits, the files of the chosen one and the difference.
    fixture.until("+ return { 2 }");
}

#[test]
fn history_lists_the_commits_and_what_each_changed() {
    let Some(mut fixture) = Fixture::new() else {
        return;
    };
    fixture.write("Assets/gate.lua", "return { 2 }\n");
    fixture.commit_all("Open the gate");
    fixture.write("Assets/lamp.lua", "return {}\n");
    fixture.write("Assets/sign.lua", "return {}\n");
    fixture.commit_all("Light the yard");
    fixture.write("Assets/gate.lua", "return { 3 }\n");
    fixture.until("1 changed");
    fixture.click("History");
    let all = fixture.until("Light the yard");
    assert!(
        all.contains("Start") && all.contains("Open the gate"),
        "{all}"
    );
    fixture.click("Light the yard");
    let all = fixture.until("lamp.lua");
    assert!(
        all.contains("sign.lua") && all.contains("Rot Test"),
        "{all}"
    );
    fixture.click("commit Assets/lamp.lua");
    fixture.until("+ return {}");
    // A commit with one file shows it at once.
    fixture.click("Open the gate");
    let all = fixture.until("+ return { 2 }");
    assert!(all.contains("- return { 1 }"), "{all}");

    fixture.click("Changes");
    fixture.click("Assets/gate.lua");
    fixture.until("+ return { 3 }");
    fixture.click("file history");
    fixture.until("Commits that changed Assets/gate.lua");
    let all = fixture.until("Open the gate");
    assert!(!all.contains("Light the yard"), "{all}");
    fixture.click("whole");
    fixture.until("Light the yard");
    // A commit made elsewhere appears when the repository is read again.
    fixture.commit_all("Widen the gate");
    fixture.read_again();
    fixture.until("Widen the gate");
}

#[test]
fn a_commit_takes_the_ticked_rows_and_clears_the_message() {
    let Some(mut fixture) = Fixture::new() else {
        return;
    };
    fixture.write("Assets/gate.lua", "return { 2 }\n");
    fixture.write("Assets/gate.lua.rotmeta", "{ \"id\": \"gate\" }\n");
    fixture.write("Assets/lamp.lua", "return {}\n");
    fixture.until("2 changed");
    // Nothing is ticked, so the button does nothing.
    fixture.click("message");
    fixture.type_text("Open the gate");
    fixture.click("commit");
    assert_eq!(fixture.head(), "Start");
    // Space ticks the chosen row, and takes the tick away again.
    fixture.click("Assets/lamp.lua");
    fixture.key(egui::Key::Space);
    fixture.until("1 files ticked");
    fixture.key(egui::Key::Space);
    fixture.until("0 files ticked");
    fixture.click("tick Assets/gate.lua");
    fixture.until("2 files ticked");
    fixture.click("commit");
    let all = fixture.until("Committed ");
    assert!(!all.contains("Open the gate"), "{all}");
    assert_eq!(fixture.head(), "Open the gate");
    assert_eq!(
        fixture.committed(),
        ["Assets/gate.lua", "Assets/gate.lua.rotmeta"]
    );
    let all = fixture.until("1 changed");
    assert!(all.contains("0 files ticked"), "{all}");
    // A row that went and came back is not ticked any more.
    fixture.click("tick Assets/lamp.lua");
    std::fs::rename(
        fixture.project().join("Assets/lamp.lua"),
        fixture.folder.path().join("lamp.lua"),
    )
    .unwrap();
    fixture.read_again();
    fixture.until("Nothing has changed");
    fixture.write("Assets/lamp.lua", "return {}\n");
    fixture.read_again();
    fixture.until("0 files ticked");
}

#[test]
fn unsaved_scenes_are_named_before_a_commit() {
    let Some(mut fixture) = Fixture::new() else {
        return;
    };
    fixture.write("Assets/gate.lua", "return { 2 }\n");
    fixture.until("1 changed");
    fixture.rename_object("Wide Gate");
    fixture.click("tick Assets/gate.lua");
    fixture.click("message");
    fixture.type_text("Open the gate");
    fixture.click("commit");
    let all = fixture.until("Not saved yet:");
    assert!(all.contains("yard.scene.json"), "{all}");
    fixture.click("Cancel");
    assert_eq!(fixture.head(), "Start");
    // Save All commits nothing: the scene is a new line on the list.
    fixture.click("commit");
    fixture.until("Not saved yet:");
    fixture.click("Save All");
    fixture.until("Look at the ticked files");
    assert!(!fixture.editor.session.is_dirty());
    assert_eq!(fixture.head(), "Start");
    fixture.until("2 changed");
    fixture.click("commit");
    fixture.until("Committed ");
    assert_eq!(fixture.committed(), ["Assets/gate.lua"]);
    fixture.until("1 changed");
}

#[cfg(unix)]
#[test]
fn hooks_are_asked_about_once_and_a_commit_can_be_stopped() {
    use std::os::unix::fs::PermissionsExt;
    let Some(mut fixture) = Fixture::new() else {
        return;
    };
    let ran = fixture.folder.path().join("ran");
    let hook = fixture.project().join(".git/hooks/pre-commit");
    let script = |text: &str| {
        std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
        std::fs::write(&hook, format!("#!/bin/sh\n{text}\n")).unwrap();
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    script(&format!("echo ran >> '{}'", ran.display()));
    let commit = |fixture: &mut Fixture, text: &str| {
        fixture.write("Assets/gate.lua", text);
        fixture.read_again();
        fixture.until("1 changed");
        fixture.click("tick Assets/gate.lua");
        fixture.click("message");
        fixture.type_text(text);
        fixture.click("commit");
    };
    commit(&mut fixture, "one");
    let all = fixture.until("runs these programs");
    assert!(all.contains(".git/hooks/pre-commit"), "{all}");
    fixture.click("Cancel");
    fixture.until("No hook ran");
    assert!(!ran.exists());
    assert_eq!(fixture.head(), "Start");
    fixture.click("commit");
    fixture.until("runs these programs");
    fixture.click("Run and Commit");
    fixture.until("Committed ");
    assert_eq!(std::fs::read_to_string(&ran).unwrap(), "ran\n");
    // The same hook is not asked about again.
    fixture.until("Nothing has changed");
    commit(&mut fixture, "two");
    fixture.until_drawn("the second commit", |all| {
        assert!(!all.contains("runs these programs"), "asked again");
        all.contains("Nothing has changed")
    });
    assert_eq!(fixture.head(), "two");
    // Another text asks again, and Stop ends one that never does.
    script("sleep 600");
    commit(&mut fixture, "three");
    fixture.until("runs these programs");
    fixture.click("Run and Commit");
    fixture.until("Committing.");
    fixture.click("stop");
    fixture.until("Stopped.");
    assert_eq!(fixture.head(), "two");
    assert!(!fixture.project().join(".git/index.lock").exists());
}

/// Prints how long the pane takes for 5,000 changed files and 1,000
/// commits: `cargo test -p rot-editor version_control_speed -- --ignored
/// --nocapture`.
#[test]
#[ignore = "prints times; run it on a quiet machine"]
fn version_control_speed() {
    let Some(mut fixture) = Fixture::new() else {
        return;
    };
    let project = fixture.project();
    // 1,000 commits, each with a changed file, then 5,000 files.
    let mut stream = String::from("reset refs/heads/main\nfrom refs/heads/main^0\n\n");
    for commit in 0..1000 {
        let (message, text) = (format!("Change {commit}"), format!("return {commit}\n"));
        stream += &format!(
            "commit refs/heads/main\ncommitter Rot Test <test@example.invalid> {} +0000\n\
             data {}\n{message}\nM 100644 inline Assets/part{}.lua\ndata {}\n{text}\n",
            1_790_000_000 + commit * 60,
            message.len(),
            commit % 50,
            text.len()
        );
    }
    stream += "commit refs/heads/main\ncommitter Rot Test <test@example.invalid> 1790100000 +0000\ndata 5\nfiles\n";
    for file in 0..5000 {
        stream += &format!(
            "M 100644 inline Assets/set{}/item{file}.lua\ndata 9\nreturn 1\n\n",
            file / 100
        );
    }
    fed(
        &fixture.git,
        &project,
        &["fast-import", "--quiet", "--force"],
        &stream,
    );
    assert!(setup(&fixture.git, &project, &["reset", "-q", "--hard"]));
    for file in 0..5000 {
        fixture.write(
            &format!("Assets/set{}/item{file}.lua", file / 100),
            "return 2\n",
        );
    }
    let load = std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    let ms = |start: Instant| start.elapsed().as_secs_f64() * 1000.0;
    let start = Instant::now();
    let status = fixture
        .git
        .status(&project, &std::sync::atomic::AtomicBool::new(false))
        .unwrap();
    let read = ms(start);
    assert_eq!(status.rows.len(), 5000);
    let start = Instant::now();
    fixture.until("5000 changed");
    let shown = ms(start);
    let mut frames: Vec<f64> = (0..60)
        .map(|_| {
            let start = Instant::now();
            fixture.frame(vec![]);
            ms(start)
        })
        .collect();
    frames.sort_by(f64::total_cmp);
    let start = Instant::now();
    fixture.click("History");
    fixture.until("The newest 1000 commits");
    let history = ms(start);
    eprintln!(
        "load {}: status of 5,000 changed files {read:.0} ms, pane shown after {shown:.0} ms, \
         a frame {:.2} ms (median), history of 1,000 commits {history:.0} ms",
        load.trim(),
        frames[30]
    );
}

fn name(editor: &ComponentWorkspace) -> &str {
    &editor.session.scene().objects[0].name
}

#[test]
fn a_discard_opens_the_scene_again_and_its_copies_open_too() {
    let Some(mut fixture) = Fixture::new() else {
        return;
    };
    let store = fixture.folder.path().join("recovery");
    fixture.editor.version_control_pane.working.store = Some(store.clone());
    fixture.until("Nothing has changed");
    fixture.rename_object("Saved Gate");
    assert!(fixture.editor.save());
    fixture.rename_object("Unsaved Gate");
    fixture.write("Assets/new.lua", "return {}\n");
    fixture.write("Assets/stays.lua", "return {}\n");
    fixture.read_again();
    fixture.until("3 changed");
    fixture.click("tick yard.scene.json");
    fixture.click("tick Assets/new.lua");
    fixture.click("discard");
    let all = fixture.until("Discard Changes?");
    assert!(
        all.contains("Assets/new.lua (new, will be removed)"),
        "{all}"
    );
    assert!(all.contains("unsaved work, which goes too"), "{all}");
    assert!(!all.contains("Assets/stays.lua ("), "{all}");
    fixture.click("Cancel");
    assert_eq!(name(&fixture.editor), "Unsaved Gate");
    assert!(!store.exists());

    let revision = fixture.editor.session.revision();
    fixture.click("discard");
    fixture.until("Discard Changes?");
    fixture.click("Discard");
    fixture.until("Discarded. ");
    assert_eq!(name(&fixture.editor), "Gate Door");
    assert!(!fixture.editor.session.is_dirty());
    assert!(fixture.editor.session.revision() > revision);
    assert_eq!(fixture.editor.session.history_position(), (0, 0));
    assert!(!fixture.project().join("Assets/new.lua").exists());
    assert!(fixture.project().join("Assets/stays.lua").exists());
    fixture.until("1 changed");
    // An edit made now is one to the file as it is.
    fixture.rename_object("Next Gate");
    assert!(fixture.editor.save());

    let kept = crate::scene_editor::version_control::kept_list(&store).0;
    assert_eq!(kept.len(), 1);
    let opened = |path: PathBuf| {
        let session = ComponentSession::open(path).unwrap();
        session.scene().objects[0].name.clone()
    };
    assert_eq!(opened(kept[0].file("yard.scene.json")), "Saved Gate");
    assert_eq!(
        opened(kept[0].folder.join("unsaved/yard.scene.json")),
        "Unsaved Gate"
    );

    // Put Back never takes the place of unsaved work.
    fixture.rename_object("Unsaved Again");
    fixture.click("discarded files");
    let all = fixture.until("3 files");
    assert!(
        all.contains("yard.scene.json, as it was before saving"),
        "{all}"
    );
    fixture.click("restore 0");
    fixture.until("Save the open scenes first.");
    assert_eq!(name(&fixture.editor), "Unsaved Again");
    assert!(fixture.editor.save());
    fixture.click("discarded files");
    fixture.until("3 files");
    fixture.click("restore 0");
    fixture.until("Put back. ");
    assert_eq!(name(&fixture.editor), "Saved Gate");
    assert!(fixture.project().join("Assets/new.lua").exists());
    // What it replaced is kept as well.
    let kept = crate::scene_editor::version_control::kept_list(&store).0;
    assert_eq!(kept.len(), 2);
    let replaced = kept.iter().find(|kept| kept.files.len() == 1).unwrap();
    assert_eq!(opened(replaced.file("yard.scene.json")), "Unsaved Again");
}

#[test]
fn the_other_open_scenes_are_read_again_too() {
    let Some(mut fixture) = Fixture::new() else {
        return;
    };
    let store = fixture.folder.path().join("recovery");
    fixture.editor.version_control_pane.working.store = Some(store.clone());
    let project = fixture.project();
    let city = project.join("city.scene.json");
    std::fs::copy(project.join("yard.scene.json"), &city).unwrap();
    fixture.commit_all("City");
    fixture
        .editor
        .open_beside(city.clone(), ComponentSession::open(&city).unwrap())
        .unwrap();
    // The city is saved with one change, has another, and waits beside the
    // yard.
    let other = |fixture: &mut Fixture| {
        let number = fixture.editor.open_scenes.others[0].number();
        fixture.editor.activate_scene(number, None).unwrap();
    };
    other(&mut fixture);
    assert_eq!(fixture.editor.active_file(), "city.scene.json");
    fixture.rename_object("City Saved");
    assert!(fixture.editor.save());
    fixture.rename_object("City Unsaved");
    other(&mut fixture);
    assert_eq!(name(&fixture.editor), "Gate Door");
    assert_eq!(fixture.editor.unsaved_scenes(), ["city.scene.json"]);

    fixture.until("1 changed");
    fixture.click("tick city.scene.json");
    fixture.click("discard");
    fixture.until("unsaved work, which goes too");
    fixture.click("Discard");
    fixture.until("Discarded. ");
    let other = &fixture.editor.open_scenes.others[0];
    assert_eq!(other.file(), "city.scene.json");
    assert!(!other.is_dirty());
    assert_eq!(other.document.session.scene().objects[0].name, "Gate Door");
    // The scene being edited is the same one, untouched.
    assert_eq!(fixture.editor.active_file(), "yard.scene.json");
    let kept = crate::scene_editor::version_control::kept_list(&store).0;
    assert_eq!(kept[0].unsaved, ["city.scene.json"]);
}

#[test]
fn what_a_discard_cannot_take_back_is_said_before() {
    let Some(mut fixture) = Fixture::new() else {
        return;
    };
    let store = fixture.folder.path().join("recovery");
    fixture.editor.version_control_pane.working.store = Some(store.clone());
    let project = fixture.project();
    let git = fixture.git.clone();
    // The open scene was never committed.
    assert!(setup(
        &git,
        &project,
        &["rm", "-q", "--cached", "yard.scene.json"]
    ));
    assert!(setup(
        &git,
        &project,
        &["commit", "-q", "-m", "Take it out"]
    ));
    fixture.until("1 changed");
    fixture.click("tick yard.scene.json");
    fixture.click("discard");
    fixture.until("Close the scene first.");
    assert!(project.join("yard.scene.json").exists());
    assert!(!store.exists());

    // The project's settings are held in many places: it opens again.
    fixture.commit_all("All");
    fixture.write(".rot-project.json", "{}\n");
    fixture.read_again();
    fixture.until("1 changed");
    fixture.click("tick .rot-project.json");
    fixture.rename_object("Unsaved Gate");
    fixture.click("discard");
    fixture.until("Save the open scenes first.");
    assert!(fixture.editor.save());
    fixture.click("discard");
    fixture.until("Discard Changes?");
    assert!(!fixture.editor.version_control_reopens());
    fixture.click("Discard");
    fixture.until("Discarded. ");
    assert!(fixture.editor.version_control_reopens());
    assert!(!project.join(".rot-project.json").exists());
}

/// The pane reads when it comes into view, not over and over: a difference
/// would never be ready otherwise.
#[test]
fn an_open_pane_reads_the_repository_once() {
    let Some(mut fixture) = Fixture::new() else {
        return;
    };
    fixture.write("Assets/gate.lua", "return { 2 }\n");
    fixture.until("1 changed");
    let settled = |fixture: &mut Fixture| {
        fixture.frame(vec![]);
        fixture.until_drawn("a finished read", |_| true);
        let give_up = Instant::now() + Duration::from_secs(60);
        while fixture.editor.version_control.reading() {
            assert!(Instant::now() < give_up, "it never stops reading");
            fixture.frame(vec![]);
            std::thread::yield_now();
        }
        fixture.editor.version_control.reads()
    };
    let reads = settled(&mut fixture);
    for _ in 0..20 {
        fixture.frame(vec![]);
        assert!(!fixture.editor.version_control.reading());
    }
    assert_eq!(fixture.editor.version_control.reads(), reads);
}

/// Work on files that ends when the test says so.
fn replacing(
    fixture: &mut Fixture,
    files: &[&str],
    open: Vec<(String, u64)>,
) -> std::sync::mpsc::Sender<()> {
    let (done, wait) = std::sync::mpsc::channel::<()>();
    let task = Task::start("test-files", &fixture.ctx, move |_| {
        let _ = wait.recv();
        let kept = serde_json::json!({"format_version": 1, "time": 0, "branch": "", "files": []});
        Ok(Some(serde_json::from_value(kept).unwrap()))
    });
    fixture.editor.version_control_pane.working.work = Some(work::Work::Files {
        files: files.iter().map(|file| (*file).to_owned()).collect(),
        open,
        done: Text::VersionControlDiscarded.plain().into(),
        nothing: Text::VersionControlNoCopy.plain().into(),
        task,
        gate: Default::default(),
        stopped: None,
    });
    done
}

#[test]
fn nothing_edits_or_closes_a_scene_while_its_file_is_replaced() {
    let Some(mut fixture) = Fixture::new() else {
        return;
    };
    fixture.until("Nothing has changed");
    let open = vec![(
        "yard.scene.json".to_owned(),
        fixture.editor.session.revision(),
    )];
    let done = replacing(&mut fixture, &["yard.scene.json"], open);
    fixture.until("Replacing files");
    let editor = &mut fixture.editor;
    let result = editor.ai_command(
        "session",
        "scene_rename",
        &serde_json::json!({
            "expected_session_token": "session",
            "expected_revision": editor.session.revision().to_string(),
            "object_id": editor.session.scene().objects[0].id,
            "name": "Lost",
        }),
    );
    assert_ne!(result["ok"], true, "{result}");
    assert!(editor.queue_native_close());
    editor.resolve_native_close_without_ui(&fixture.ctx);
    assert!(!fixture.editor.close_approved);
    done.send(()).unwrap();
    fixture.until("Discarded. ");
    let ctx = fixture.ctx.clone();
    fixture.editor.resolve_native_close_without_ui(&ctx);
    assert!(fixture.editor.close_approved);
}

#[test]
fn a_scene_that_was_edited_all_the_same_keeps_its_edit() {
    let Some(mut fixture) = Fixture::new() else {
        return;
    };
    fixture.until("Nothing has changed");
    let open = vec![(
        "yard.scene.json".to_owned(),
        fixture.editor.session.revision(),
    )];
    fixture.rename_object("Edited Meanwhile");
    let done = replacing(&mut fixture, &["yard.scene.json"], open);
    done.send(()).unwrap();
    fixture.until("was edited meanwhile");
    assert_eq!(name(&fixture.editor), "Edited Meanwhile");
    assert!(fixture.editor.session.is_dirty());
}

#[test]
fn an_open_scene_that_was_moved_is_not_discarded() {
    let Some(mut fixture) = Fixture::new() else {
        return;
    };
    let (git, project) = (fixture.git.clone(), fixture.project());
    let store = fixture.folder.path().join("recovery");
    fixture.editor.version_control_pane.working.store = Some(store.clone());
    assert!(setup(
        &git,
        &project,
        &["mv", "yard.scene.json", "old.scene.json"]
    ));
    assert!(setup(&git, &project, &["commit", "-q", "-m", "Old name"]));
    assert!(setup(
        &git,
        &project,
        &["mv", "old.scene.json", "yard.scene.json"]
    ));
    fixture.read_again();
    fixture.until("1 changed");
    fixture.click("tick yard.scene.json");
    fixture.click("discard");
    fixture.until("Close the scene first.");
    assert!(project.join("yard.scene.json").exists());
    assert!(!store.exists());
}

/// Opening the pane, a difference and the history start no program of the
/// repository.
#[cfg(unix)]
#[test]
fn the_pane_runs_no_program_of_the_repository() {
    use crate::scene_editor::version_control::tests::marker_program;
    let Some(mut fixture) = Fixture::new() else {
        return;
    };
    let (git, project) = (fixture.git.clone(), fixture.project());
    let (marker, program) = marker_program(fixture.folder.path(), "any");
    fixture.write(".gitattributes", "*.lua diff=own\n");
    fixture.commit_all("Attributes");
    for (key, value) in [
        ("diff.external", program.as_str()),
        ("diff.own.command", &program),
        ("diff.own.textconv", &program),
        ("core.pager", &program),
        ("core.editor", &program),
        ("core.fsmonitor", "false"),
        ("credential.helper", &program),
        ("alias.status", &program),
        ("hook.any.command", &program),
        ("hook.any.event", "post-index-change"),
    ] {
        assert!(setup(&git, &project, &["config", key, value]));
    }
    fixture.write("Assets/gate.lua", "return { 2 }\n");
    // The fixture is live: a plain difference runs it.
    printed(&git, &project, &["diff"]);
    assert!(marker.exists());
    std::fs::remove_file(&marker).unwrap();
    fixture.read_again();
    fixture.until("1 changed");
    fixture.click("Assets/gate.lua");
    fixture.until("return { 2 }");
    fixture.click("History");
    fixture.until("Attributes");
    fixture.click("Attributes");
    fixture.until(".gitattributes");
    assert!(!marker.exists());
}

/// A connected app edits a scene while the question is open. Discarding the
/// project's settings opens the project again, which drops that edit.
#[test]
fn an_edit_made_while_the_question_was_open_is_not_dropped() {
    let Some(mut fixture) = Fixture::new() else {
        return;
    };
    let store = fixture.folder.path().join("recovery");
    fixture.editor.version_control_pane.working.store = Some(store.clone());
    fixture.write(".rot-project.json", "{}\n");
    fixture.commit_all("Settings");
    fixture.write(".rot-project.json", "{ }\n");
    fixture.read_again();
    fixture.until("1 changed");
    fixture.click("tick .rot-project.json");
    fixture.click("discard");
    fixture.until("Discard Changes?");
    // The question does not stop a connected app.
    assert!(!fixture.editor.remote_publication_blocked());
    fixture.rename_object("Made By An App");
    fixture.click("Discard");
    let start = Instant::now();
    while fixture
        .editor
        .version_control_pane
        .working
        .outcome
        .is_none()
    {
        assert!(start.elapsed() < Duration::from_secs(60));
        fixture.frame(vec![]);
        std::thread::sleep(Duration::from_millis(2));
    }
    let dirty = fixture.editor.session.is_dirty();
    let reopens = fixture.editor.version_control_reopens();
    let kept = crate::scene_editor::version_control::kept_list(&store).0;
    let copied = kept.iter().any(|kept| !kept.unsaved.is_empty());
    // The scene editor opens the project again without asking or saving.
    assert!(
        !(reopens && dirty && !copied),
        "unsaved work is dropped: {:?}",
        fixture.editor.version_control_pane.working.outcome
    );
}

/// A hook that waits; the scene, the project and the window stay until the
/// commit is made or stopped, and so do the ticks and the message.
#[cfg(unix)]
#[test]
fn nothing_leaves_the_project_while_a_commit_runs() {
    use std::os::unix::fs::PermissionsExt;
    let Some(mut fixture) = Fixture::new() else {
        return;
    };
    let go = fixture.folder.path().join("go");
    let hook = fixture.project().join(".git/hooks/pre-commit");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    let script = format!(
        "#!/bin/sh\nwhile [ ! -e '{}' ]; do sleep 0.02; done\n",
        go.display()
    );
    std::fs::write(&hook, script).unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    fixture.write("Assets/gate.lua", "return { 2 }\n");
    fixture.read_again();
    fixture.until("1 changed");
    fixture.click("tick Assets/gate.lua");
    fixture.click("message");
    fixture.type_text("The gate");
    fixture.click("commit");
    fixture.until("runs these programs");
    fixture.click("Run and Commit");
    fixture.until("Committing.");
    let path = fixture.project().join("yard.scene.json");
    let editor = &mut fixture.editor;
    let said = Text::VersionControlCommitRuns.plain();
    assert!(editor.open_document(&path, false).is_none());
    assert_eq!(editor.error.take().as_deref(), Some(said));
    for to_hub in [true, false] {
        editor.request_exit(to_hub);
        assert_eq!(editor.error.take().as_deref(), Some(said));
        assert!(!editor.close_approved && !editor.close_pending && !editor.hub_requested);
    }
    let working = &editor.version_control_pane.working;
    assert!(working.running() && working.message == "The gate");
    assert_eq!(working.ticked.len(), 1);
    std::fs::write(&go, "").unwrap();
    fixture.until("Committed ");
    assert_eq!(fixture.head(), "The gate");
    assert!(fixture.editor.open_document(&path, false).is_some());
    fixture.editor.request_exit(false);
    assert!(fixture.editor.close_approved);
}

/// A drive that is gone can hold a copy for ever.
#[test]
fn a_copy_that_does_not_stop_is_left_behind() {
    let Some(mut fixture) = Fixture::new() else {
        return;
    };
    fixture.until("Nothing has changed");
    let _never = replacing(&mut fixture, &["Assets/gate.lua"], Vec::new());
    fixture.until("Replacing files");
    let work = &mut fixture.editor.version_control_pane.working.work;
    let Some(work::Work::Files { stopped, .. }) = work else {
        panic!("no work")
    };
    *stopped = Some(Instant::now());
    fixture.until("Stopped.");
    fixture.editor.request_exit(false);
    assert!(fixture.editor.close_approved);
}

/// A command that is more than one file can start anything.
#[cfg(unix)]
#[test]
fn a_command_that_cannot_be_watched_is_asked_about_each_time() {
    let Some(mut fixture) = Fixture::new() else {
        return;
    };
    let (git, project) = (fixture.git.clone(), fixture.project());
    for (key, value) in [
        ("hook.check.command", "true; true"),
        ("hook.check.event", "pre-commit"),
    ] {
        assert!(setup(&git, &project, &["config", key, value]));
    }
    for text in ["one", "two"] {
        fixture.write("Assets/gate.lua", text);
        fixture.read_again();
        fixture.until("1 changed");
        fixture.click("tick Assets/gate.lua");
        fixture.click("message");
        fixture.type_text(text);
        fixture.click("commit");
        let all = fixture.until("runs these programs");
        assert!(all.contains(Text::VersionControlHooksEach.plain()), "{all}");
        fixture.click("Run and Commit");
        fixture.until("Nothing has changed");
        assert_eq!(fixture.head(), text);
    }
}

/// Starts a commit whose hook never ends.
#[cfg(unix)]
fn endless_commit(fixture: &mut Fixture) {
    commit_with_hook(fixture, "sleep 600");
}

#[cfg(unix)]
fn commit_with_hook(fixture: &mut Fixture, script: &str) {
    use std::os::unix::fs::PermissionsExt;
    let hook = fixture.project().join(".git/hooks/pre-commit");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(&hook, format!("#!/bin/sh\n{script}\n")).unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    fixture.write("Assets/gate.lua", "return { 2 }\n");
    fixture.read_again();
    fixture.until("1 changed");
    fixture.click("tick Assets/gate.lua");
    fixture.click("message");
    fixture.type_text("The gate");
    fixture.click("commit");
    fixture.until("runs these programs");
    fixture.click("Run and Commit");
    fixture.until("Committing.");
}

/// The list can be gone while a commit runs: on the other tab, after a read
/// that failed, or with the marks turned off.
#[cfg(unix)]
#[test]
fn a_commit_can_be_stopped_from_every_view_of_the_pane() {
    for off in [false, true] {
        let Some(mut fixture) = Fixture::new() else {
            return;
        };
        endless_commit(&mut fixture);
        if off {
            fixture.editor.workspace.prefs.show_version_control = false;
            fixture.until(Text::VersionControlTurnedOff.plain());
        } else {
            fixture.click(Text::VersionControlHistory.plain());
        }
        fixture.click("stop");
        fixture.until("Stopped.");
        assert_eq!(fixture.head(), "Start");
    }
}

/// A hook that put files aside gets the time to put them back.
#[cfg(unix)]
#[test]
fn the_editor_waits_for_the_hooks_when_it_closes() {
    let Some(mut fixture) = Fixture::new() else {
        return;
    };
    commit_with_hook(
        &mut fixture,
        "trap 'sleep 7; rm aside; exit 1' INT\ntouch aside\nwhile :; do sleep 0.05; done",
    );
    let aside = fixture.project().join("aside");
    let start = Instant::now();
    while !aside.exists() {
        assert!(start.elapsed() < Duration::from_secs(120));
        fixture.frame(vec![]);
        std::thread::sleep(Duration::from_millis(5));
    }
    // With the window's own button the editor stays.
    fixture.editor.request_exit(false);
    assert!(!fixture.editor.close_approved && aside.exists());
    fixture.editor.approve_exit();
    assert!(fixture.editor.close_approved && !aside.exists());
}

/// A drive that is gone can hold a commit for ever.
#[test]
fn a_commit_that_does_not_stop_is_left_behind() {
    // The branch may be moving already, and then only leaving is possible.
    for moving in [false, true] {
        let Some(mut fixture) = Fixture::new() else {
            return;
        };
        fixture.until("Nothing has changed");
        let (_never, wait) = std::sync::mpsc::channel::<()>();
        let task = Task::start("test-commit", &fixture.ctx, move |_| {
            let _ = wait.recv();
            Err(Failure::HeadMoved)
        });
        let gate = std::sync::Arc::new(Gate::default());
        assert!(!moving || gate.enter());
        let pane = &mut fixture.editor.version_control_pane;
        pane.working.hold(task, gate);
        fixture.until("Committing.");
        fixture.editor.request_exit(false);
        assert!(!fixture.editor.close_approved);
        fixture.editor.error = None;
        fixture.click("stop");
        if moving {
            let start = Instant::now();
            while fixture.editor.commit_in_the_way().is_some() {
                assert!(start.elapsed() < Duration::from_secs(120));
                fixture.frame(vec![]);
                std::thread::sleep(Duration::from_millis(5));
            }
        } else {
            fixture.until("Stopped.");
        }
        fixture.editor.request_exit(false);
        assert!(fixture.editor.close_approved);
    }
}

/// Staged text has no place in the project to go back to.
#[test]
fn putting_back_says_what_it_did_not_put_back() {
    let Some(mut fixture) = Fixture::new() else {
        return;
    };
    let (git, project) = (fixture.git.clone(), fixture.project());
    fixture.editor.version_control_pane.working.store = Some(fixture.folder.path().join("store"));
    fixture.write("Assets/draft.lua", "return 'staged'\n");
    assert!(setup(&git, &project, &["add", "Assets/draft.lua"]));
    std::fs::remove_file(project.join("Assets/draft.lua")).unwrap();
    fixture.read_again();
    fixture.until("1 changed");
    fixture.click("tick Assets/draft.lua");
    fixture.click("discard");
    fixture.until(Text::VersionControlDiscardTitle.plain());
    fixture.click("Discard");
    fixture.until(Text::VersionControlDiscarded.plain());
    fixture.click("discarded files");
    fixture.until("as it was staged");
    fixture.click("restore 0");
    let all = fixture.until(Text::VersionControlNothingBack.plain());
    let all = all.replace('\n', " ");
    assert!(all.contains("Open Folder"), "{all}");
    assert!(!project.join("Assets/draft.lua").exists());
}

/// A tick stands for the change that was looked at.
#[test]
fn a_tick_goes_when_the_row_becomes_another_change() {
    let Some(mut fixture) = Fixture::new() else {
        return;
    };
    fixture.write("Assets/gate.lua", "return { 2 }\n");
    fixture.read_again();
    fixture.until("1 changed");
    fixture.click("tick Assets/gate.lua");
    fixture.write("Assets/gate.lua", "return { 3 }\n");
    fixture.write("Assets/new.lua", "return 1\n");
    fixture.read_again();
    fixture.until("2 changed");
    fixture.until("1 files ticked");
    std::fs::remove_file(fixture.project().join("Assets/gate.lua")).unwrap();
    fixture.read_again();
    fixture.until("0 files ticked");
}

/// The pane shows `main`; a terminal beside the editor chose another branch
/// since, which has the same files.
#[test]
fn a_commit_does_not_go_to_a_branch_the_pane_never_showed() {
    let Some(mut fixture) = Fixture::new() else {
        return;
    };
    fixture.write("Assets/gate.lua", "return { 2 }\n");
    fixture.read_again();
    fixture.until("main");
    fixture.click("tick Assets/gate.lua");
    fixture.click("message");
    fixture.type_text("For main");
    let project = fixture.project();
    assert!(setup(
        &fixture.git,
        &project,
        &["switch", "-q", "-c", "release"]
    ));
    fixture.click("commit");
    let start = Instant::now();
    while fixture
        .editor
        .version_control_pane
        .working
        .outcome
        .is_none()
    {
        fixture.frame(vec![]);
        assert!(start.elapsed() < Duration::from_secs(120));
        std::thread::sleep(Duration::from_millis(5));
    }
    let release = printed(
        &fixture.git,
        &project,
        &["log", "-1", "--format=%s", "release"],
    );
    assert_eq!(
        release.trim(),
        "Start",
        "{:?}",
        fixture.editor.version_control_pane.working.outcome
    );
}

/// The answer was about the list that was shown when Commit was pressed.
#[cfg(unix)]
#[test]
fn a_question_that_was_open_does_not_commit_to_another_branch() {
    use std::os::unix::fs::PermissionsExt;
    let Some(mut fixture) = Fixture::new() else {
        return;
    };
    let project = fixture.project();
    let hook = project.join(".git/hooks/pre-commit");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(&hook, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    fixture.write("Assets/gate.lua", "return { 2 }\n");
    fixture.read_again();
    fixture.until("1 changed");
    fixture.click("tick Assets/gate.lua");
    fixture.click("message");
    fixture.type_text("For main");
    fixture.click("commit");
    fixture.until("runs these programs");
    let switch = ["switch", "-q", "-c", "release"];
    assert!(setup(&fixture.git, &project, &switch));
    // The pane itself may see it, behind the question.
    fixture.read_again();
    fixture.click("Run and Commit");
    let start = Instant::now();
    while fixture
        .editor
        .version_control_pane
        .working
        .outcome
        .is_none()
    {
        fixture.frame(vec![]);
        assert!(start.elapsed() < Duration::from_secs(120));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(fixture.head(), "Start");
    let outcome = &fixture.editor.version_control_pane.working.outcome;
    assert!(matches!(outcome, Some(Err(text)) if text.contains("release")));
}
