//! P5B-312: what `build.before` and `build.after` do to a published build.
use super::cli_build_test::{player_fixture, small_project, tree};
use super::play_players::PlayCook;
use super::play_players_test::{copy_dir, net_session_copy};
use super::project_request::{load_startup, CapturePurpose};
use super::scripts::{take_lines, BuildScripts, ScriptLog};
use super::*;
use crate::scene_editor::component_workspace::editor_scripts::ProjectScripts;
use crate::scene_editor::project_startup::ProjectDirectory;

struct Fixture {
    scratch: tempfile::TempDir,
    project: PathBuf,
    /// The scene open in the editor.
    scene: &'static str,
    player: PathBuf,
    log: ScriptLog,
    cancel: Arc<AtomicBool>,
}

impl Fixture {
    fn new() -> Self {
        let scratch = tempfile::tempdir().unwrap();
        let project = small_project(scratch.path());
        Self::of(scratch, project, "scene.json")
    }

    fn of(scratch: tempfile::TempDir, project: PathBuf, scene: &'static str) -> Self {
        let player = player_fixture(scratch.path());
        fs::create_dir_all(project.join("Editor")).unwrap();
        fs::create_dir(project.join("Legal")).unwrap();
        fs::write(project.join("Legal/licence.txt"), b"The licence").unwrap();
        Self {
            scratch,
            project,
            scene,
            player,
            log: ScriptLog::default(),
            cancel: Arc::default(),
        }
    }

    fn script(&self, file: &str, text: &str) {
        fs::write(self.project.join("Editor").join(file), text).unwrap();
    }

    fn after(&self, body: &str) {
        self.script(
            "rules.lua",
            &format!(
                "return {{ name = \"Rules\", build = {{ after = function(build)\n{body}\nend }} }}"
            ),
        );
    }

    fn output(&self, name: &str) -> PathBuf {
        self.scratch.path().join(name)
    }

    /// Build the project with the scripts it has now, all of them allowed.
    fn build_as(&self, name: &str, format: OutputFormat) -> Result<PathBuf, PublishError> {
        let session = ComponentSession::open(self.project.join(self.scene)).unwrap();
        let (assets, issues) = AssetStore::open_project(&self.project).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
        let observed = ProjectDirectory::capture(&self.project)
            .and_then(|directory| directory.observe())
            .unwrap();
        let mut request = load_startup(observed)
            .unwrap()
            .capture_request(&session, Some(&assets), CapturePurpose::Export)
            .unwrap();
        request.player.product_version = Some("1.4".into());
        let scripts = ProjectScripts::read(&self.project).build;
        if !scripts.is_empty() {
            request.scripts = Some(BuildScripts::new(
                scripts,
                "Demo",
                format,
                &request,
                self.cancel.clone(),
                self.log.clone(),
            ));
        }
        let destination = self.output(name);
        request
            .publish_output(&destination, &self.player, &self.cancel, format, |_| {})
            .map(|_| destination)
    }

    fn build(&self, name: &str) -> Result<PathBuf, PublishError> {
        self.build_as(name, OutputFormat::Folder)
    }

    /// What is beside the project: builds, and anything one left behind.
    fn beside(&self) -> BTreeSet<String> {
        fs::read_dir(self.scratch.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect()
    }
}

fn stopped(result: Result<PathBuf, PublishError>) -> String {
    match result {
        Err(PublishError::Failed(failure)) => {
            assert_eq!(failure.kind, BuildFailureKind::ScriptStopped);
            failure.diagnostic
        }
        other => panic!("expected a stopped build, found {other:?}"),
    }
}

#[test]
fn projects_without_hooks_build_the_same_bytes() {
    let fixture = Fixture::new();
    fs::remove_dir(fixture.project.join("Editor")).unwrap();
    let plain = tree(&fixture.build("plain").unwrap());
    fs::create_dir(fixture.project.join("Editor")).unwrap();
    // Neither a tool nor a broken file without `build` is a build script.
    fixture.script(
        "tool.lua",
        "return { name = \"Tool\", run = function() end }",
    );
    fixture.script("broken.lua", "-- rebuild\nlocal prebuild = 1 return {");
    assert!(ProjectScripts::read(&fixture.project).build.is_empty());
    assert!(tree(&fixture.build("tools").unwrap()) == plain);
    // A check that passes changes nothing either.
    fixture.script(
        "check.lua",
        "return { name = \"Check\", build = { before = function() print(\"checked\") end } }",
    );
    assert!(tree(&fixture.build("checked").unwrap()) == plain);
    assert_eq!(take_lines(&fixture.log), ["Editor/check.lua: checked"]);
}

#[test]
fn after_build_files_are_in_the_build() {
    let fixture = Fixture::new();
    let plain = tree(&fixture.build("plain").unwrap());
    fixture.after(
        r#"
        build.write_file("version.txt", table.concat({ build.version, build.configuration,
            build.format, tostring(build.development), build.scenes[1], #build.scenes }, " "))
        build.write_file("notes/en/read me.txt", build.date .. " " .. build.time)
        build.copy_file("Legal/licence.txt", "notes/licence.txt")"#,
    );
    // Every file's functions run, in name order.
    fixture.script(
        "a_first.lua",
        "return { name = \"First\", build = { after = function(build) build.write_file(\"first.txt\", \"\") end } }",
    );
    let mut built = tree(&fixture.build("scripted").unwrap());
    let mut take = |path: &str| {
        let (bytes, _) = built.remove(Path::new(path)).expect(path);
        String::from_utf8(bytes).unwrap()
    };
    assert_eq!(take("version.txt"), "1.4 Demo folder false scene.json 1");
    assert_eq!(take("notes/licence.txt"), "The licence");
    assert_eq!(take("first.txt"), "");
    let moment = take("notes/en/read me.txt");
    assert_eq!(moment.len(), "2026-12-31 23:59:59".len(), "{moment}");
    assert!(built == plain, "the rest of the build stays as it was");
}

/// The hosted Windows check picks its tests by the start of this name.
#[cfg(windows)]
#[test]
fn windows_folder_build_has_the_files_of_after() {
    after_build_files_are_in_the_build();
}

/// The guide's example, as a creator would paste it.
#[test]
fn the_guides_build_script_works() {
    let guide = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/guide/editor-scripts.md");
    let guide = fs::read_to_string(guide).unwrap().replace("\r\n", "\n");
    let script = guide
        .split("```lua\n")
        .filter_map(|part| part.split_once("```"))
        .map(|(block, _)| block)
        .find(|block| block.contains("name = \"Release\""))
        .unwrap();
    let fixture = Fixture::new();
    fs::write(fixture.project.join("Legal/LICENCE.txt"), b"The licence").unwrap();
    fixture.script("release.lua", script);
    let built = tree(&fixture.build("release").unwrap());
    let (version, _) = &built[Path::new("version.txt")];
    assert!(version.starts_with(b"1.4 20"));
    assert_eq!(built[Path::new("licence.txt")].0, b"The licence");
}

#[cfg(target_os = "linux")]
#[test]
fn an_archive_holds_the_files_of_after_as_deep_as_they_may_go() {
    use std::io::Read;
    let fixture = Fixture::new();
    fixture.after("build.write_file('1/2/3/4/5/6/deep.txt', build.format)");
    let archive = fixture
        .build_as("Game.tar.gz", OutputFormat::LinuxArchive)
        .unwrap();
    let file = fs::File::open(archive).unwrap();
    let mut text = String::new();
    for entry in tar::Archive::new(flate2::read::GzDecoder::new(file))
        .entries()
        .unwrap()
    {
        let mut entry = entry.unwrap();
        if entry.path().unwrap().ends_with("1/2/3/4/5/6/deep.txt") {
            entry.read_to_string(&mut text).unwrap();
        }
    }
    assert_eq!(text, "archive");
}

#[test]
fn build_hook_error_publishes_nothing() {
    let fixture = Fixture::new();
    let before = fixture.beside();
    for (body, expected) in [
        ("before = function(build) build.stop('add a licence') end", "add a licence"),
        ("before = function(build) local x = nil + 1 end", "Editor/rules.lua:1:"),
        (
            "after = function(build) build.write_file('a.txt', 'a') build.stop('no') end",
            "no",
        ),
        (
            "after = function(build) build.write_file('b/a.txt', 'a') pcall(build.stop, 'caught') end",
            "caught",
        ),
        ("after = function(build) while true do end end", "Editor/rules.lua"),
        // A check nobody can read is not one that passed.
        ("before = function(build) if end", "Editor/rules.lua"),
        ("befor = function(build) end", "build needs a table"),
    ] {
        fixture.script(
            "rules.lua",
            &format!("return {{ name = \"Rules\", build = {{ {body} }} }}"),
        );
        let message = stopped(fixture.build("stopped"));
        assert!(message.contains(expected), "{body}: {message}");
        assert_eq!(fixture.beside(), before, "{body}");
    }
}

#[test]
fn cancel_in_a_build_script_publishes_nothing() {
    let fixture = Fixture::new();
    let before = fixture.beside();
    fixture.after("build.write_file('a.txt', 'a') print('waiting') while true do end");
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while fixture.log.lock().unwrap().is_empty() {
                std::thread::yield_now();
            }
            fixture.cancel.store(true, Ordering::Relaxed);
        });
        assert!(matches!(
            fixture.build("cancelled"),
            Err(PublishError::Cancelled)
        ));
    });
    assert_eq!(fixture.beside(), before);
}

#[test]
fn build_hook_cannot_leave_or_replace() {
    // Its second scene is built in a folder of its own.
    let net_session = net_session_copy();
    let fixture = Fixture::of(
        tempfile::tempdir().unwrap(),
        net_session.path().canonicalize().unwrap(),
        "session.scene.json",
    );
    let outside = fixture.output("outside.txt");
    fs::write(&outside, b"outside").unwrap();
    fs::write(fixture.project.join(".hidden"), b"secret").unwrap();
    let plain = tree(&fixture.build("plain").unwrap());
    let own = plain
        .keys()
        .map(|path| path.to_str().unwrap().replace('\\', "/"))
        .find(|path| path.contains('/'))
        .expect("a build has a file in a folder");
    let (folder, _) = own.split_once('/').unwrap();
    let mut refused = vec![
        ("build.write_file('../up.txt', 'x')".to_owned(), ".."),
        ("build.write_file('a/../../up.txt', 'x')".into(), ".."),
        ("build.write_file('/up.txt', 'x')".into(), "relative"),
        ("build.write_file('C:/up.txt', 'x')".into(), "relative"),
        ("build.write_file('a\\\\up.txt', 'x')".into(), "with /"),
        ("build.write_file('.env', 'x')".into(), "hidden"),
        ("build.write_file('con.txt', 'x')".into(), "Windows"),
        ("build.write_file('a/LPT1', 'x')".into(), "Windows"),
        ("build.write_file('a.', 'x')".into(), "ends in a dot"),
        ("build.write_file('', 'x')".into(), "needs a path"),
        ("build.write_file('1/2/3/4/5/6/7/x', 'x')".into(), "deep"),
        ("build.write_file('LICENSE-MIT', 'x')".into(), "already in"),
        (
            format!("build.write_file('{APPLICATION}', 'x')"),
            "already in",
        ),
        (
            "build.write_file('license-mit', 'x')".into(),
            "only by case",
        ),
        (
            "build.write_file('LICENSE-MIT/x', 'x')".into(),
            "not a folder",
        ),
        (format!("build.write_file('{own}', 'x')"), "already in"),
        (format!("build.write_file('{folder}', 'x')"), "already in"),
        (
            format!("build.write_file('{}/x', 'x')", folder.to_uppercase()),
            "only by case",
        ),
        // The scripts' own files are the build's too.
        ("build.write_file('Mine/a.txt', 'x')".into(), "already in"),
        ("build.write_file('mine/b.txt', 'x')".into(), "only by case"),
        (
            "build.write_file('big', ('x'):rep(1024 * 1024 + 1))".into(),
            "over 1 MiB",
        ),
        ("build.copy_file('../outside.txt', 'x')".into(), ".."),
        ("build.copy_file('.hidden', 'x')".into(), "hidden"),
        ("build.copy_file('Legal', 'x')".into(), "a folder"),
        (
            "build.copy_file('Legal/none.txt', 'x')".into(),
            "does not exist",
        ),
        (
            "build.copy_file('Legal/licence.txt', 'LICENSE-MIT')".into(),
            "already in",
        ),
    ];
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink(&outside, fixture.project.join("Legal/link.txt")).unwrap();
        symlink(fixture.scratch.path(), fixture.project.join("Around")).unwrap();
        refused.push(("build.copy_file('Legal/link.txt', 'x')".into(), "symlink"));
        refused.push((
            "build.copy_file('Around/outside.txt', 'x')".into(),
            "symlink",
        ));
    }
    let mut body = String::from("build.write_file('Mine/a.txt', 'kept')\n");
    for (call, expected) in &refused {
        body.push_str(&format!(
            "do local ok, message = pcall(function() {call} end)
             if ok or not tostring(message):find([[{expected}]], 1, true) then
               print([[{call}]], ok, message) end end\n"
        ));
    }
    fixture.after(&body);
    let mut built = tree(&fixture.build("scripted").unwrap());
    assert_eq!(take_lines(&fixture.log), Vec::<String>::new());
    let (mine, _) = built.remove(Path::new("Mine/a.txt")).unwrap();
    assert_eq!(mine, b"kept");
    assert!(built == plain, "a refused call left something behind");
    assert!(!fixture.output("up.txt").exists());
    assert_eq!(fs::read(outside).unwrap(), b"outside");
    // Without pcall the same refusal ends the build.
    fixture.after("\nbuild.write_file('../up.txt', 'x')");
    assert!(stopped(fixture.build("refused")).contains("Editor/rules.lua:3:"));
}

#[test]
fn build_scripts_add_so_many_files_and_no_more() {
    let fixture = Fixture::new();
    fixture.after("for i = 1, 256 do build.write_file(i .. '.txt', '') end");
    let built = tree(&fixture.build("most").unwrap());
    assert!(built.contains_key(Path::new("256.txt")));
    // The limit is the build's, however many scripts share it.
    fixture.script(
        "second.lua",
        "return { name = \"Second\", build = { after = function(build) build.write_file(\"x\", \"\") end } }",
    );
    assert!(stopped(fixture.build("over")).contains("at most 256 files"));
}

#[test]
fn play_with_players_runs_no_build_hook() {
    let project = net_session_copy();
    let root = project.path().canonicalize().unwrap();
    fs::create_dir_all(root.join("Editor")).unwrap();
    fs::write(
        root.join("Editor/rules.lua"),
        "return { name = \"Rules\", build = {
            before = function(build) build.stop(\"before ran\") end,
            after = function(build) build.write_file(\"after.txt\", \"\") end } }",
    )
    .unwrap();
    assert_eq!(
        ProjectScripts::read(&root).build.len(),
        1,
        "an export would run it"
    );
    let directory = ProjectDirectory::capture(&root).unwrap();
    let (assets, _) = AssetStore::open_project(&root).unwrap();
    let file = "session.scene.json";
    let session = ComponentSession::open(root.join(file)).unwrap();
    let cooked = PlayCook::capture(&directory, &session, file, Some(&assets))
        .unwrap()
        .run(&AtomicBool::new(false))
        .unwrap();
    assert!(cooked.descriptor.is_file());
    assert!(!cooked.descriptor.with_file_name("after.txt").exists());
}

/// The command line, with what it wrote to standard error.
fn command_line(
    fixture: &Fixture,
    name: &str,
    scripts: Option<bool>,
) -> (Result<ProjectBuild, ProjectBuildError>, String) {
    let run = BuildRun {
        cancel: fixture.cancel.clone(),
        scripts,
    };
    let mut lines = String::new();
    let destination = fixture.output(name);
    let built = build_project_with(
        &fixture.project,
        &destination,
        false,
        false,
        &fixture.player,
        &run,
        |line| lines.push_str(&format!("{line}\n")),
    );
    (built, lines)
}

const LABELS: &str = "return { name = \"Labels\", import = function(asset)
    print(\"asked\", asset.name) return { labels = { \"scripted\" } } end }";

#[test]
fn cli_build_with_hooks_needs_scripts_flag() {
    let fixture = Fixture::new();
    let sidecar = |name: &str| {
        let file = fixture.project.join(format!("Assets/{name}.lua.rotmeta"));
        fs::read(file)
            .ok()
            .map(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).unwrap())
    };
    let add = |name: &str| {
        let file = fixture.project.join(format!("Assets/{name}.lua"));
        fs::write(file, "return {}").unwrap();
    };
    // Without such functions no flag is needed, and one changes nothing.
    let (built, _) = command_line(&fixture, "plain", None);
    assert_eq!(built.unwrap().warnings(), Vec::<String>::new());
    let (built, _) = command_line(&fixture, "plain-run", Some(true));
    assert_eq!(built.unwrap().warnings(), Vec::<String>::new());
    assert!(tree(&fixture.output("plain")) == tree(&fixture.output("plain-run")));

    // Import scripts alone need it as well, and nothing is written first.
    add("one");
    let before = tree(&fixture.project);
    for (file, text) in [("labels.lua", LABELS), ("broken.lua", "return { build = {")] {
        fixture.script(file, text);
        let (built, _) = command_line(&fixture, "asked", None);
        let error = built.unwrap_err();
        assert_eq!((error.exit, error.code), (2, "scripts_flag_missing"));
        assert!(error.message.contains(&format!("Editor/{file}")));
        assert!(error.message.contains("--scripts run"), "{}", error.message);
        let script = fixture.project.join("Editor").join(file);
        fs::remove_file(script).unwrap();
        assert!(tree(&fixture.project) == before);
        assert!(!fixture.output("asked").exists());
    }

    // skip builds without them, and says so.
    fixture.script("labels.lua", LABELS);
    fixture.after("print(build.configuration) build.write_file('version.txt', '1')");
    let (built, lines) = command_line(&fixture, "skipped", Some(false));
    assert_eq!(
        built.unwrap().warnings(),
        [Text::BuildScriptsSkipped.plain()]
    );
    assert!(!lines.contains("asked"), "{lines}");
    assert!(!fixture.output("skipped/version.txt").exists());
    assert!(sidecar("one").unwrap().get("labels").is_none());

    // run covers the imports of this build too.
    add("two");
    let (built, lines) = command_line(&fixture, "run", Some(true));
    assert_eq!(built.unwrap().warnings(), Vec::<String>::new());
    assert!(lines.contains("Editor/labels.lua: asked\ttwo\n"), "{lines}");
    assert!(lines.contains("Editor/rules.lua: Default\n"), "{lines}");
    assert!(fixture.output("run/version.txt").is_file());
    assert_eq!(sidecar("two").unwrap()["labels"][0], "scripted");
    assert!(!lines.contains("asked\tone"), "only new files ask");

    // What a script printed before it stopped the build is not lost.
    fixture.after("print('looking') build.stop('no licence')");
    let (built, lines) = command_line(&fixture, "stopped", Some(true));
    let error = built.unwrap_err();
    assert_eq!((error.exit, error.code), (1, "build_script"));
    assert!(error.message.contains("Editor/rules.lua:2: no licence"));
    assert!(lines.contains("Editor/rules.lua: looking\n"), "{lines}");
    assert!(!fixture.output("stopped").exists());
}

#[test]
fn a_named_configuration_needs_the_flag_too() {
    let fixture = Fixture::new();
    fixture.after("print(build.configuration)");
    let build = |scripts| {
        ConfiguredProject::open(&fixture.project, "Default")
            .unwrap()
            .build(
                &fixture.output("configured"),
                false,
                false,
                &fixture.player,
                &BuildRun {
                    cancel: Arc::default(),
                    scripts,
                },
                |_| {},
            )
    };
    assert_eq!(build(None).unwrap_err().exit, 2);
    assert!(build(Some(true)).is_ok());
}

#[test]
fn a_cancelled_command_line_build_imports_nothing() {
    let fixture = Fixture::new();
    fs::write(fixture.project.join("Assets/new.lua"), "return {}").unwrap();
    fixture.script(
        "loop.lua",
        "return { name = \"Loop\", import = function() while true do end end }",
    );
    fixture.cancel.store(true, Ordering::Relaxed);
    let (built, _) = command_line(&fixture, "cancelled", Some(true));
    assert_eq!(built.unwrap_err().code, "cancelled");
    assert!(!fixture.project.join("Assets/new.lua.rotmeta").exists());
    assert!(!fixture.output("cancelled").exists());
}

/// A file the editor cannot read may hold a check, so the build names it.
#[test]
fn a_command_line_build_names_scripts_it_could_not_read() {
    let fixture = Fixture::new();
    fs::write(fixture.project.join("Editor/latin.lua"), b"-- caf\xe9\n").unwrap();
    fixture.script("large.lua", &"-".repeat(64 * 1024 + 1));
    // Its error is the Console's concern: it was read and declares neither.
    fixture.script("tool.lua", "return {");
    let (built, _) = command_line(&fixture, "built", None);
    let warnings = built.unwrap().warnings();
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert!(warnings.iter().any(|line| line.contains("latin.lua")));
    assert!(warnings.iter().any(|line| line.contains("large.lua")));
}

/// The steps of the sample's README, on a copy.
#[test]
fn the_project_scripts_sample_imports_refuses_and_builds() {
    let sample =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/project-scripts");
    let scratch = tempfile::tempdir().unwrap();
    let project = scratch.path().join("Project Scripts");
    copy_dir(&sample, &project);
    let barrel = project.join("Incoming/Barrel.png");
    let pixel = project.join("Assets/Pixel");
    fs::copy(&barrel, pixel.join("Barrel.png")).unwrap();
    fs::copy(&barrel, pixel.join("old barrel.png")).unwrap();
    let player = player_fixture(scratch.path());
    let build = |name: &str| {
        let mut lines = String::new();
        let built = build_project_with(
            &project,
            &scratch.path().join(name),
            false,
            false,
            &player,
            &BuildRun {
                cancel: Arc::default(),
                scripts: Some(true),
            },
            |line| lines.push_str(&format!("{line}\n")),
        );
        (built, lines)
    };
    let (built, lines) = build("built");
    let built = built.unwrap();
    assert_eq!(built.warnings(), Vec::<String>::new());
    let sidecar = |name: &str| -> serde_json::Value {
        serde_json::from_slice(&fs::read(pixel.join(name)).unwrap()).unwrap()
    };
    // The bundled picture has what the script chooses for a new one.
    for name in ["Barrel.png.rotmeta", "Crate.png.rotmeta"] {
        assert_eq!(sidecar(name)["texture_filter"], "pixel", "{name}");
        assert_eq!(sidecar(name)["labels"][0], "Pixel Art", "{name}");
    }
    assert!(!pixel.join("old barrel.png.rotmeta").exists());
    assert!(lines.contains("Use a name without spaces"), "{lines}");
    let version = fs::read_to_string(built.path.join("version.txt")).unwrap();
    assert!(version.starts_with("1.0.0\nDefault\n20"), "{version}");
    assert_eq!(
        fs::read(built.path.join("licence.txt")).unwrap(),
        fs::read(sample.join("Legal/LICENCE.txt")).unwrap()
    );

    let settings = project.join(".rot-project.json");
    let mut json: serde_json::Value =
        serde_json::from_slice(&fs::read(&settings).unwrap()).unwrap();
    json["player"]
        .as_object_mut()
        .unwrap()
        .remove("product_version")
        .unwrap();
    fs::write(&settings, serde_json::to_vec(&json).unwrap()).unwrap();
    let error = build("unnamed").0.unwrap_err();
    assert_eq!(error.code, "build_script");
    assert!(error.message.contains("Set a Product Version"));
}

/// Whichever way a file declares its check, one that does not load stops the
/// build instead of being left out.
#[test]
fn a_build_script_that_does_not_load_counts_in_every_style() {
    let large = format!("return {{ build = {{}} }}{}", "-".repeat(64 * 1024));
    for text in [
        "return { name = 'R', build = { before = function( } }",
        "local M = { name = 'R' }\nM.build = { before = function( }\nreturn M",
        "local M = { name = 'R' }\nM[\"build\"] = { before = function( }\nreturn M",
        "local M = { name = 'R' }\nfunction M.build(\nreturn M",
        large.as_str(),
    ] {
        let fixture = Fixture::new();
        fixture.script("rules.lua", text);
        let start = &text[..text.len().min(70)];
        let (built, _) = command_line(&fixture, "asked", None);
        assert_eq!(built.expect_err(start).code, "scripts_flag_missing");
        let (built, _) = command_line(&fixture, "run", Some(true));
        let error = built.expect_err(start);
        assert_eq!(error.code, "build_script", "{start}");
        assert!(error.message.contains("Editor/rules.lua"), "{start}");
        assert!(!fixture.output("run").exists());
    }
    // A broken tool that only has such a name, or calls one, is no check.
    let fixture = Fixture::new();
    for text in [
        "local build = 4 return {",
        "editor.build(1) return {",
        "if build == 2 then",
        "rebuild = 1 return {",
    ] {
        fixture.script("tool.lua", text);
        let found = ProjectScripts::read(&fixture.project);
        assert!(found.files().is_empty(), "{text}");
    }
}

/// With `--scripts run`, a file the system refuses to read keeps new files
/// out, as in the editor. It asks for no flag, as it may be any tool.
#[cfg(target_os = "linux")]
#[test]
fn a_command_line_build_keeps_new_files_out_while_a_script_cannot_be_read() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = Fixture::new();
    fixture.script("locked.lua", LABELS);
    let locked = fixture.project.join("Editor/locked.lua");
    fs::set_permissions(&locked, PermissionsExt::from_mode(0o000)).unwrap();
    assert!(
        fs::read(&locked).is_err(),
        "this test needs a user the file system can refuse"
    );
    assert!(ProjectScripts::read(&fixture.project).files().is_empty());

    fixture.script("labels.lua", LABELS);
    fs::write(fixture.project.join("Assets/new.lua"), "return {}").unwrap();
    let (_, lines) = command_line(&fixture, "built", Some(true));
    assert!(!fixture.project.join("Assets/new.lua.rotmeta").exists());
    assert!(lines.contains("Editor/locked.lua"), "{lines}");
}
