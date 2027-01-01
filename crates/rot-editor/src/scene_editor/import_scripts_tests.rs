use super::*;
use crate::scene_editor::project_assets::ProjectAssets;
use eframe::egui::Context;
use std::path::Path;
use std::time::{Duration, Instant};

/// Pixel art, and a refusal of names with a space.
const RULES: &str = r#"return { name = "Rules", import = function(asset)
    print(asset.path)
    if asset.name:find(" ") then
        asset.refuse("no spaces in names")
    end
    if asset.kind == "texture" then
        return { texture_filter = "pixel", labels = { "ruled" } }
    end
end }"#;

fn png(width: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, 1);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer
        .write_image_data(&vec![90; width as usize * 3])
        .unwrap();
    drop(writer);
    bytes
}

struct Rig {
    folder: tempfile::TempDir,
    worker: ProjectAssets,
    /// The newest issues, as the Assets browser has them.
    issues: Vec<String>,
    printed: Vec<String>,
}

impl Rig {
    fn new(files: &[(&str, Vec<u8>)], scripts: &[(&str, &str)]) -> Self {
        let folder = tempfile::tempdir().unwrap();
        std::fs::create_dir(folder.path().join("Assets")).unwrap();
        for (file, bytes) in files {
            std::fs::write(folder.path().join("Assets").join(file), bytes).unwrap();
        }
        let root = folder.path().to_owned();
        let worker = ProjectAssets::start_with(root, &Context::default(), scripts).unwrap();
        Self {
            folder,
            worker,
            issues: Vec::new(),
            printed: Vec::new(),
        }
    }

    fn write(&self, file: &str, bytes: &[u8]) {
        // Moved into place, so no scan sees half of it.
        let whole = self.folder.path().join("whole");
        std::fs::write(&whole, bytes).unwrap();
        std::fs::rename(whole, self.folder.path().join("Assets").join(file)).unwrap();
    }

    fn sidecar(&self, file: &str) -> Option<serde_json::Value> {
        sidecar(self.folder.path(), file)
    }

    fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let limit = Instant::now() + Duration::from_secs(60);
        loop {
            if let Some(update) = self.worker.take_update() {
                let issues = update.unwrap().issues;
                self.issues = issues.iter().map(ToString::to_string).collect();
            }
            self.printed.extend(self.worker.take_import_log());
            if done(self) {
                return;
            }
            assert!(
                Instant::now() < limit,
                "waiting for {what}: {:?} {:?}",
                self.issues,
                self.printed
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn asked(&self, file: &str) -> usize {
        let line = format!("Editor/rules.lua: Assets/{file}");
        self.printed
            .iter()
            .filter(|printed| **printed == line)
            .count()
    }
}

fn sidecar(root: &Path, file: &str) -> Option<serde_json::Value> {
    let bytes = std::fs::read(root.join("Assets").join(format!("{file}.rotmeta"))).ok()?;
    serde_json::from_slice(&bytes).ok()
}

#[test]
fn import_hook_sets_only_new_files() {
    let mut rig = Rig::new(&[("old.png", png(1))], &[]);
    rig.until("the first import", |rig| rig.sidecar("old.png").is_some());
    let old = rig.sidecar("old.png").unwrap();
    rig.worker.set_import_scripts(&[("rules.lua", RULES)]);
    // New content is not a new file.
    rig.write("old.png", &png(2));
    rig.write("new.png", &png(1));
    rig.until("the new file", |rig| rig.sidecar("new.png").is_some());
    let new = rig.sidecar("new.png").unwrap();
    assert_eq!(new["texture_filter"], "pixel");
    assert_eq!(new["labels"], serde_json::json!(["ruled"]));
    // Settings a person changed later stay, also when the script changes.
    let path = rig.folder.path().join("Assets/new.png.rotmeta");
    let edited = std::fs::read_to_string(&path).unwrap();
    let edited = edited.replace("\"ruled\"", "\"mine\"");
    std::fs::write(&path, &edited).unwrap();
    let changed = RULES.replace("\"ruled\"", "\"again\"");
    rig.worker.set_import_scripts(&[("rules.lua", &changed)]);
    rig.write("last.png", &png(1));
    rig.until("the last file", |rig| rig.sidecar("last.png").is_some());
    assert_eq!(rig.sidecar("last.png").unwrap()["labels"][0], "again");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), edited);
    assert_eq!(rig.sidecar("old.png").unwrap(), old);
    assert_eq!(rig.asked("old.png"), 0);
}

#[test]
fn import_hook_refusal_writes_no_sidecar() {
    let files = [("Bad Name.png", png(1)), ("good.png", png(1))];
    let mut rig = Rig::new(&files, &[("rules.lua", RULES)]);
    rig.until("the refusal", |rig| !rig.issues.is_empty());
    assert_eq!(
        rig.issues,
        ["Assets/Bad Name.png: Editor/rules.lua:4: no spaces in names"]
    );
    assert!(rig.sidecar("Bad Name.png").is_none());
    // One bad file does not take the others with it.
    assert_eq!(rig.sidecar("good.png").unwrap()["texture_filter"], "pixel");
}

#[test]
fn refused_file_is_not_retried_until_it_changes() {
    let mut rig = Rig::new(&[("Bad Name.png", png(1))], &[("rules.lua", RULES)]);
    rig.until("the refusal", |rig| rig.asked("Bad Name.png") == 1);
    // Other changes scan the project again.
    for file in ["a.png", "b.png"] {
        rig.write(file, &png(1));
        rig.until("another file", |rig| rig.asked(file) == 1);
    }
    assert_eq!(rig.asked("Bad Name.png"), 1);
    rig.write("Bad Name.png", &png(2));
    rig.until("the changed file", |rig| rig.asked("Bad Name.png") == 2);
    assert!(rig.sidecar("Bad Name.png").is_none());
    // A changed script is asked without a change to the file.
    let relaxed = RULES.replace("\" \"", "\"_\"");
    rig.worker.set_import_scripts(&[("rules.lua", &relaxed)]);
    rig.until("the import", |rig| rig.sidecar("Bad Name.png").is_some());
    rig.until("no issue", |rig| rig.issues.is_empty());
}

#[test]
fn import_hook_error_names_file_and_line() {
    let broken =
        "return { name = 'Broken', import = function(asset)\n\n  asset.kind.x.y = 1\nend }";
    let mut rig = Rig::new(&[("a.png", png(1))], &[("broken.lua", broken)]);
    rig.until("the failure", |rig| !rig.issues.is_empty());
    let issue = &rig.issues[0];
    assert!(issue.starts_with("Assets/a.png: "), "{issue}");
    assert!(issue.contains("Editor/broken.lua:3: "), "{issue}");
    assert!(rig.sidecar("a.png").is_none());
}

#[test]
fn later_files_win_setting_by_setting_and_any_refusal_wins() {
    let script =
        |body: &str| format!("return {{ name = 'S', import = function(asset) {body} end }}");
    let first = script("return { texture_filter = 'pixel', texture_max_size = 512 }");
    let second = script("return { texture_max_size = 256 }");
    let refusing = script("asset.refuse('never')");
    let choose = |scripts: &[(&str, &str)]| {
        let scripts = scripts
            .iter()
            .map(|(file, text)| (file.to_string(), text.to_string()));
        let scripts = ImportScripts::new(scripts.collect(), Arc::default(), Arc::default());
        scripts.choose(NewSource {
            path: "Assets/a.png",
            kind: "texture",
        })
    };
    // Given out of order.
    let chosen = choose(&[("b.lua", &second), ("a.lua", &first)]).unwrap();
    let files: Vec<_> = chosen.iter().map(|one| one.script.as_str()).collect();
    assert_eq!(files, ["Editor/a.lua", "Editor/b.lua"]);
    assert_eq!(chosen[1].settings["texture_max_size"], 256);
    let refused = Err(ImportRefusal::Refused("Editor/b.lua:1: never".into()));
    assert_eq!(choose(&[("a.lua", &first), ("b.lua", &refusing)]), refused);

    let folder = [("a.png", png(1))];
    let mut rig = Rig::new(&folder, &[("a.lua", &first), ("b.lua", &second)]);
    rig.until("the import", |rig| rig.sidecar("a.png").is_some());
    let written = rig.sidecar("a.png").unwrap();
    assert_eq!(written["texture_filter"], "pixel");
    assert_eq!(written["texture_max_size"], 256);
}

const ENDLESS: &str =
    "return { name = 'Endless', import = function(asset) while true do print(asset.path) end end }";

#[test]
fn cancel_stops_an_endless_import_hook() {
    let log = Arc::new(ImportLog::default());
    let scripts = vec![("endless.lua".to_owned(), ENDLESS.to_owned())];
    let scripts = Arc::new(ImportScripts::new(scripts, Arc::default(), log.clone()));
    let source = NewSource {
        path: "Assets/a.png",
        kind: "texture",
    };
    let running = scripts.clone();
    let run = std::thread::spawn(move || running.choose(source));
    // Once it has printed, hold the log: the script waits at its next print,
    // so it is stopped in its loop and not at a limit.
    let held = loop {
        let lines = lock(&log.0);
        if !lines.is_empty() {
            break lines;
        }
        drop(lines);
        assert!(!run.is_finished());
        std::thread::yield_now();
    };
    scripts.stop();
    drop(held);
    assert_eq!(run.join().unwrap(), Err(ImportRefusal::Stopped));
    assert_eq!(scripts.choose(source), Err(ImportRefusal::Stopped));

    // The files it left are imported once other rules hold.
    let mut rig = Rig::new(&[("a.png", png(1))], &[("endless.lua", ENDLESS)]);
    rig.until("the script to run", |rig| !rig.printed.is_empty());
    assert!(rig.sidecar("a.png").is_none());
    rig.worker.set_import_scripts(&[]);
    rig.until("the import", |rig| rig.sidecar("a.png").is_some());
    rig.until("no issue", |rig| rig.issues.is_empty());
}

#[test]
fn a_script_that_reached_its_limit_does_not_run_for_every_file() {
    let endless =
        "return { name = 'E', import = function(asset) print(asset.path) while true do end end }";
    let log = Arc::new(ImportLog::default());
    let scripts = vec![("endless.lua".to_owned(), endless.to_owned())];
    let scripts = ImportScripts::new(scripts, Arc::default(), log.clone());
    let choose = |path| {
        let kind = "texture";
        match scripts.choose(NewSource { path, kind }) {
            Err(ImportRefusal::Refused(message)) => message,
            other => panic!("{other:?}"),
        }
    };
    assert!(choose("Assets/a.png").contains("Editor/endless.lua"));
    let second = choose("Assets/b.png");
    assert!(
        second.contains("runs again when it changes") && second.contains("Assets/a.png"),
        "{second}"
    );
    assert_eq!(log.take(), ["Editor/endless.lua: Assets/a.png"]);
}

/// The guide's section on import scripts.
fn guide() -> &'static str {
    let guide = include_str!("../../../../docs/guide/editor-scripts.md");
    let section = guide
        .split("\n## ")
        .find(|section| section.starts_with("Choose settings for new files"));
    section.unwrap()
}

#[test]
fn the_guide_import_example_works() {
    let example = guide().split("```lua\n").nth(1).unwrap();
    let example = example.split("```").next().unwrap();
    let mut rig = Rig::new(&[("Bad Name.png", png(1))], &[("rules.lua", example)]);
    rig.until("the refusal", |rig| !rig.issues.is_empty());
    assert!(rig.issues[0].ends_with(": Use a name without spaces."));
    std::fs::create_dir(rig.folder.path().join("Assets/Pixel")).unwrap();
    rig.write("Pixel/brick.png", &png(1));
    rig.until("the import", |rig| rig.sidecar("Pixel/brick.png").is_some());
    let written = rig.sidecar("Pixel/brick.png").unwrap();
    assert_eq!(written["texture_filter"], "pixel");
    assert_eq!(written["texture_max_size"], 512);
}

/// A setting the kind does not have is answered with the ones it has, which
/// must be the guide's.
#[test]
fn the_guide_lists_each_kinds_settings() {
    let wrong = "return { name = 'Wrong', import = function() return { wrong = 1 } end }";
    let files = ["a.png", "b.obj", "c.glb", "d.wav"].map(|file| (file, Vec::new()));
    let mut rig = Rig::new(&files, &[("wrong.lua", wrong)]);
    rig.until("four refusals", |rig| rig.issues.len() == 4);
    for (file, kind) in [
        ("a.png", "texture"),
        ("b.obj", "mesh"),
        ("c.glb", "model"),
        ("d.wav", "sound"),
    ] {
        let start = format!("Assets/{file}: ");
        let issue = rig.issues.iter().find(|issue| issue.starts_with(&start));
        let (_, names) = issue.unwrap().split_once("it has ").unwrap();
        let names: Vec<_> = names
            .split(", ")
            .filter(|name| !["labels", "address"].contains(name))
            .collect();
        let row = guide()
            .lines()
            .rfind(|line| line.starts_with(&format!("| `{kind}` |")))
            .unwrap();
        let listed: Vec<_> = row
            .split('`')
            .skip(3)
            .step_by(2)
            .filter(|name| !name.starts_with('.'))
            .collect();
        assert_eq!(listed, names, "{kind}");
    }
}
