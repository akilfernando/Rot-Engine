use super::*;
use std::sync::atomic::Ordering;

#[derive(Default)]
struct Files(Vec<String>);

impl BuildScriptFiles for Files {
    fn write_file(&mut self, path: &str, text: &[u8]) -> Result<(), BuildFileError> {
        match path {
            "taken" => return Err(BuildFileError::Refused("taken is in the build".into())),
            "full" => return Err(BuildFileError::Failed("the disk is full".into())),
            _ => {}
        }
        self.0
            .push(format!("{path}={}", String::from_utf8_lossy(text)));
        Ok(())
    }

    fn copy_file(&mut self, source: &str, path: &str) -> Result<(), BuildFileError> {
        self.0.push(format!("{path}<{source}"));
        Ok(())
    }
}

fn info() -> BuildScriptInfo {
    BuildScriptInfo {
        configuration: "Demo".into(),
        development: true,
        format: "folder".into(),
        scenes: vec!["title.scene.json".into(), "cave.scene.json".into()],
        version: Some("1.2".into()),
        date: "2026-12-31".into(),
        time: "23:59:58".into(),
    }
}

fn run(name: &str, body: &str) -> (Result<(), BuildScriptError>, Vec<String>, Vec<String>) {
    let source = format!(
        "return {{ name = \"Rules\", build = {{ {name} = function(build)\n{body}\nend }} }}"
    );
    let (mut files, mut lines) = (Files::default(), Vec::new());
    let step = match name {
        "before" => BuildScriptStep::Before,
        _ => BuildScriptStep::After(&mut files),
    };
    let result = run_build_script(
        "Editor/rules.lua",
        &source,
        step,
        &info(),
        Arc::default(),
        &mut |line| lines.push(line),
    );
    (result, files.0, lines)
}

fn message(name: &str, body: &str) -> String {
    match run(name, body).0 {
        Err(BuildScriptError::Stopped(message)) => message,
        other => panic!("{body}: {other:?}"),
    }
}

const FACTS: &str = "print(build.configuration, build.development, build.format, #build.scenes,
    build.scenes[1], build.version, build.date, build.time)";

#[test]
fn both_steps_read_the_build_and_after_adds_files() {
    let expected = ["Demo\ttrue\tfolder\t2\ttitle.scene.json\t1.2\t2026-12-31\t23:59:58"];
    let (result, files, lines) = run("before", FACTS);
    assert_eq!((result, files), (Ok(()), vec![]));
    assert_eq!(lines, expected);
    let body = format!(
        "{FACTS} build.write_file('version.txt', build.version) build.copy_file('a.txt', 'b.txt')"
    );
    let (result, files, lines) = run("after", &body);
    assert_eq!(result, Ok(()));
    assert_eq!(files, ["version.txt=1.2", "b.txt<a.txt"]);
    assert_eq!(lines, expected);
}

#[test]
fn a_stop_and_a_failed_file_stand_even_when_the_script_catches_them() {
    for name in ["before", "after"] {
        for body in [
            "build.stop('add a licence')",
            "pcall(build.stop, 'add a licence')",
            "pcall(build.stop, 'add a licence') error('later')",
        ] {
            assert_eq!(message(name, body), "Editor/rules.lua:2: add a licence");
        }
    }
    assert_eq!(
        message("after", "pcall(build.write_file, 'full', 'x')"),
        "Editor/rules.lua:2: the disk is full"
    );
    // A refused file changed nothing, so the script may go on without it.
    assert!(message("after", "build.write_file('taken', 'x')").contains("taken is in the build"));
    let (result, files, _) = run(
        "after",
        "pcall(build.write_file, 'taken', 'x') build.write_file('other', 'x')",
    );
    assert_eq!((result, files), (Ok(()), vec!["other=x".to_owned()]));
}

#[test]
fn a_failure_names_the_script() {
    for (name, body, expected) in [
        ("before", "\nlocal x = nil + 1", "Editor/rules.lua:3: "),
        ("before", "return false", "build.before returns nothing"),
        ("after", "return 'done'", "build.after returns nothing"),
        ("before", "build.stop()", "build.stop needs a message"),
        // Before a build there is nothing to add a file to.
        (
            "before",
            "build.write_file('a', 'b')",
            "Editor/rules.lua:2: ",
        ),
        (
            "after",
            "build.write_file('a')",
            "build.write_file needs a path",
        ),
        (
            "after",
            "build.copy_file('a')",
            "build.copy_file needs a project file",
        ),
        (
            "after",
            "editor.call('scene_inspect')",
            "Editor/rules.lua:2: ",
        ),
        ("after", "io.open('x')", "Editor/rules.lua:2: "),
        ("after", "os.time()", "Editor/rules.lua:2: "),
    ] {
        let message = message(name, body);
        assert!(message.contains(expected), "{body}: {message}");
        assert!(message.contains("Editor/rules.lua"), "{message}");
        assert!(!message.contains("rot/"), "{message}");
    }
}

#[test]
fn an_endless_step_ends_at_its_limit_and_when_it_is_stopped() {
    assert!(message("before", "while true do end").contains("Editor/rules.lua"));
    let cancel = Arc::new(AtomicBool::new(false));
    let stop = cancel.clone();
    let result = run_build_script(
        "Editor/rules.lua",
        "return { name = 'R', build = { after = function() print('on') while true do end end } }",
        BuildScriptStep::After(&mut Files::default()),
        &info(),
        cancel,
        &mut |_| stop.store(true, Ordering::Release),
    );
    assert_eq!(result, Err(BuildScriptError::Cancelled));
}

#[test]
fn a_misspelled_step_fails_instead_of_passing() {
    let source = "return { name = 'R', build = { befor = function(build) end } }";
    let result = run_build_script(
        "Editor/rules.lua",
        source,
        BuildScriptStep::Before,
        &info(),
        Arc::default(),
        &mut |_| {},
    );
    let Err(BuildScriptError::Stopped(message)) = result else {
        panic!("{result:?}");
    };
    assert!(
        message.contains("build needs a table with before"),
        "{message}"
    );
}

#[test]
fn a_file_without_the_step_does_nothing() {
    let source = "return { name = 'R', build = { after = function(build) build.stop('x') end } }";
    let result = run_build_script(
        "Editor/rules.lua",
        source,
        BuildScriptStep::Before,
        &info(),
        Arc::default(),
        &mut |_| {},
    );
    assert_eq!(result, Ok(()));
}
