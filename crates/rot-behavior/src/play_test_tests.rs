//! Play tests against a small game: the waits, the input and how a test ends.
use std::collections::BTreeMap;
use std::sync::{atomic::AtomicBool, Arc};
use std::time::Duration;

use rot_scene::input::ActionDefinition;
use serde_json::json;

use super::*;
use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};

const FILE: &str = "Tests/doors.lua";

/// The door goes up when "open" is pressed, 0.1 a tick, up to 2.
const DOOR: &str = r#"
local opening = false
return {on_update = function(transform, _, _, host)
    if host.button("open").pressed then opening = true end
    if opening and transform.translation[2] < 1.95 then
        transform.translation[2] = transform.translation[2] + 0.1
    end
end}"#;

fn start(game: &str) -> PlayTestStart {
    let mut scene = empty_component_scene("level");
    scene.objects.push(simple_object("door", None));
    let action = |kind| ActionDefinition {
        kind: serde_json::from_value(kind).unwrap(),
        ..Default::default()
    };
    scene.actions = BTreeMap::from([
        (
            "open".into(),
            action(json!({"type": "button", "keys": ["e"]})),
        ),
        (
            "move".into(),
            action(json!({"type": "axis1d", "negative": ["a"], "positive": ["d"]})),
        ),
        (
            "aim".into(),
            action(
                json!({"type": "axis2d", "up": ["w"], "down": ["s"], "left": ["a"], "right": ["d"]}),
            ),
        ),
    ]);
    attach_file_script(
        &mut scene,
        "door",
        "door-script",
        "door-file",
        "Assets/Door.lua",
        game,
        BTreeMap::new(),
    );
    PlayTestStart {
        scene: Arc::new(scene),
        assets: PlayTestAssets::default(),
        session: SceneSession::new(
            vec![("level.scene.json".into(), "level".into())],
            "level.scene.json".into(),
        ),
        addressed: None,
        start_button: None,
        tick_nanos: 16_666_667,
    }
}

/// A file with one test, `body`, whose first line is line 2.
fn file(body: &str) -> String {
    format!(
        "return {{ scene = \"level.scene.json\", tests = {{ one = function(t)\n{body}\nend }} }}"
    )
}

fn within(
    game: &str,
    body: &str,
    cancel: &Arc<AtomicBool>,
    budget: Budget,
) -> (PlayTestReport, Option<Runtime>) {
    let run = Run {
        start: &start(game),
        load: &mut no_scene,
        cancel,
        budget,
    };
    run_within(FILE, &file(body), "one", run)
}

fn no_scene(file: &str) -> Result<(Arc<ComponentScene>, PlayTestAssets), String> {
    panic!("no test here loads {file}")
}

const LONG: Budget = Budget {
    ticks: MAX_PLAY_TEST_TICKS,
    // Clock time must not decide a test of the tests.
    time: Duration::from_secs(1_000_000),
};

/// Play `body` from `start`, with ticks as its only limit.
pub(super) fn run_at(start: &PlayTestStart, body: &str) -> PlayTestReport {
    run_through(start, &mut no_scene, body)
}

/// [`run_at`], for a game that loads scenes.
pub(super) fn run_through(
    start: &PlayTestStart,
    load: &mut LoadScene<'_>,
    body: &str,
) -> PlayTestReport {
    let run = Run {
        start,
        load,
        cancel: &Arc::default(),
        budget: LONG,
    };
    run_within(FILE, &file(body), "one", run).0
}

fn run(game: &str, body: &str) -> PlayTestReport {
    within(game, body, &Arc::default(), LONG).0
}

pub(super) fn message(report: &PlayTestReport) -> &str {
    report.message.as_deref().unwrap_or_default()
}

#[test]
fn a_test_presses_waits_and_leaves_the_game_where_its_ticks_end() {
    let body = "t:wait_ticks(5)\nt:press('open')\nt:wait(0.5)\nprint('at', t:tick())";
    let (report, game) = within(DOOR, body, &Arc::default(), LONG);
    assert_eq!(report.status, PlayTestStatus::Passed, "{report:?}");
    assert_eq!((report.tick, report.line), (35, None));
    assert_eq!(report.output, ["at\t35"]);
    let door = game.unwrap().object_translation("door").unwrap();
    assert!((door[1] - 2.0).abs() < 1e-4, "{door:?}");

    // Without the press the same ticks leave the door shut.
    let (_, game) = within(DOOR, "t:wait_ticks(35)", &Arc::default(), LONG);
    assert_eq!(game.unwrap().object_translation("door").unwrap()[1], 0.0);
}

#[test]
fn a_test_without_a_wait_passes_at_tick_zero_with_the_scene_started() {
    let (report, game) = within(DOOR, "local a = 1", &Arc::default(), LONG);
    assert_eq!((report.status, report.tick), (PlayTestStatus::Passed, 0));
    assert_eq!(game.unwrap().tick(), 0);
}

#[test]
fn the_game_sees_each_press_tap_and_axis_in_its_own_ticks() {
    let game = r#"
    local seen = {}
    return {on_update = function(_, _, _, host)
        local open = host.button("open")
        local x, y = host.axis2d("aim")
        seen[#seen + 1] = (open.pressed and "P" or "-") .. (open.held and "H" or "-")
            .. (open.released and "R" or "-") .. string.format("%.0f,%.0f,%.0f", host.axis("move"), x, y)
        if #seen == 9 then error("saw " .. table.concat(seen, " ")) end
    end}"#;
    let report = run(
        game,
        "t:tap('open') t:press('move', -1) t:tap('aim', {0, 1}) t:wait_ticks(3)
         t:press('open') t:press('open') t:release('move') t:release('move') t:wait_ticks(2)
         t:release('open') t:wait_ticks(2)
         t:press('open') t:release('open') t:wait_ticks(9)",
    );
    assert_eq!(report.status, PlayTestStatus::ScriptError, "{report:?}");
    assert!(
        message(&report).contains(
            "saw PH--1,0,1 --R-1,0,0 ----1,0,0 PH-0,0,0 -H-0,0,0 --R0,0,0 ---0,0,0 P-R0,0,0 ---0,0,0"
        ),
        "{report:?}"
    );
}

#[test]
fn wait_until_ends_at_the_tick_it_is_true_or_fails_naming_its_line() {
    let report = run(
        DOOR,
        "local at = t:wait_until(function() return t:tick() >= 7 and t:tick() end, 1)\nprint(at)",
    );
    assert_eq!((report.status, report.tick), (PlayTestStatus::Passed, 7));
    assert_eq!(report.output, ["7"]);

    let report = run(
        DOOR,
        "t:wait_ticks(3)\nt:wait_until(function() return false end, 0.5)\nerror('not here')",
    );
    assert_eq!(report.status, PlayTestStatus::Failed, "{report:?}");
    assert_eq!((report.tick, report.line), (33, Some(3)));
    assert_eq!(
        message(&report),
        "t:wait_until was not true within 0.5 seconds"
    );
}

#[test]
fn a_door_opens_at_the_same_tick_ten_times_and_a_broken_one_fails_as_often() {
    let body = "t:wait_ticks(math.random(1, 9))
        t:press('open')
        local door = t:object('door')
        t:wait_until(function() return door.position[2] > 1.9 end, 1)
        print(t:tick())";
    // This door sticks halfway.
    let broken = DOOR.replace("1.95", "0.95");
    assert_ne!(broken, DOOR);
    let (passed, stuck) = (run(DOOR, body), run(&broken, body));
    assert_eq!(passed.status, PlayTestStatus::Passed, "{passed:?}");
    assert_eq!(passed.output, [passed.tick.to_string()]);
    assert_eq!(stuck.status, PlayTestStatus::Failed, "{stuck:?}");
    assert_eq!(
        message(&stuck),
        "t:wait_until was not true within 1 seconds"
    );
    // The same ticks before the press, then 20 to open or the whole second.
    assert_eq!(stuck.tick - passed.tick, 40);
    for _ in 1..10 {
        assert_eq!(run(DOOR, body), passed);
        assert_eq!(run(&broken, body), stuck);
    }
}

#[test]
fn a_test_over_its_time_does_not_pass() {
    let no_time = Budget {
        time: Duration::ZERO,
        ..LONG
    };
    // Without a wait, no tick looks at the clock.
    let (report, _) = within(DOOR, "print('ran')", &Arc::default(), no_time);
    assert_eq!(report.status, PlayTestStatus::TimedOut, "{report:?}");
    assert_eq!(
        message(&report),
        "Took too long and ended at tick 0. A test takes at most 0 seconds."
    );
}

#[test]
fn the_function_of_wait_until_cannot_wait() {
    for (inside, name) in [
        ("t:wait_ticks(9)", "wait_ticks"),
        ("t:wait(1)", "wait"),
        ("t:wait_until(function() return true end, 1)", "wait_until"),
    ] {
        let report = run(
            DOOR,
            &format!("t:wait_until(function()\n{inside}\nreturn true end, 0.05)"),
        );
        assert_eq!(report.status, PlayTestStatus::ScriptError, "{report:?}");
        assert_eq!((report.tick, report.line), (0, Some(3)), "{report:?}");
        assert_eq!(
            message(&report),
            format!("t:{name} cannot run inside the function of t:wait_until")
        );
    }
    // The next wait of the test itself is one of its own again.
    let report = run(
        DOOR,
        "t:wait_until(function() return t:tick() == 2 end, 1)\nt:wait_ticks(3)",
    );
    assert_eq!((report.status, report.tick), (PlayTestStatus::Passed, 5));
    // Caught by `pcall`, an error in the function would leave the wait open.
    let report = run(
        DOOR,
        "pcall(t.wait_until, t, function() error('no') end, 1)\nt:wait_ticks(1)",
    );
    assert_eq!(
        (report.status, report.line),
        (PlayTestStatus::ScriptError, Some(2))
    );
    assert_eq!(message(&report), "t:wait_until cannot run inside pcall");
}

#[test]
fn a_cancelled_look_at_a_file_stops_its_code() {
    let cancel = Arc::new(AtomicBool::new(true));
    let error = inspect_play_tests(FILE, "while true do end", &cancel).unwrap_err();
    assert_eq!(error.message, "The test was cancelled.");
}

#[test]
fn a_paused_game_is_not_stepped_and_the_wait_says_so() {
    // Paused as it starts, the door never opens for a player.
    let game = "return {
        on_start = function(_, _, host) host.ui.pause(true) end,
        on_update = function(transform) transform.translation[2] = 2 end}";
    let (report, game) = within(game, "\nt:wait_ticks(1)", &Arc::default(), LONG);
    assert_eq!(report.status, PlayTestStatus::Failed, "{report:?}");
    assert_eq!((report.tick, report.line), (0, Some(3)));
    assert_eq!(
        message(&report),
        "The game is paused, so t:wait_ticks(1) cannot go on at tick 0. A test cannot use a menu."
    );
    assert_eq!(game.unwrap().object_translation("door").unwrap()[1], 0.0);

    // The tick that pauses is a whole one, and the test can look at it.
    let game = "return {on_update = function(transform, _, _, host)
        transform.translation[2] = transform.translation[2] + 1
        if host.button('open').pressed then host.ui.pause(true) end
    end}";
    let body = "t:wait_ticks(2)
        t:press('open')
        t:wait_until(function() return t:object('door').position[2] > 2.5 end, 1)
        print('looked')
        t:wait(1)";
    let report = run(game, body);
    assert_eq!(report.status, PlayTestStatus::Failed, "{report:?}");
    assert_eq!((report.tick, report.line), (3, Some(6)), "{report:?}");
    assert_eq!(report.output, ["looked"]);
}

#[test]
fn a_scene_name_is_read_as_written() {
    let read = |scene: &str| {
        let source = format!("return {{ scene = {scene:?}, tests = {{}} }}");
        inspect_play_tests(FILE, &source, &Arc::default())
    };
    // Such a file can be there, and Create → Play Test writes its name.
    let scene = " Hall.scene.json";
    assert_eq!(read(scene).unwrap().scene, scene);
    assert!(read("  ").unwrap_err().message.contains("scene needs"));
}

#[test]
fn misuse_names_the_line_and_what_to_write() {
    for (body, line, expected) in [
        (
            "\nt:press('jump')",
            3,
            "no action \"jump\": this scene has aim, move, open",
        ),
        ("t:release('jump')", 2, "no action \"jump\""),
        ("t:press('open', 1)", 2, "is a button and takes no value"),
        ("t:press('aim')", 2, "takes a value such as {1, 0}"),
        ("t:press('move', {1, 0})", 2, "takes one number"),
        ("t:press('move', 0.5)", 2, "must be -1, 0 or 1"),
        ("t:press('move', 'left')", 2, "takes a number or {x, y}"),
        ("t:press('open')\nt:tap('open')", 3, "already pressed"),
        ("t.wait(1)", 2, "write t:wait(...) with a colon"),
        ("t.press('open')", 2, "write t:press(...) with a colon"),
        ("t:wait('long')", 2, "t:wait needs a number of seconds"),
        ("t:wait(0/0)", 2, "t:wait needs a number of seconds"),
        ("t:wait_ticks(0)", 2, "needs a whole number, 1 or more"),
        ("t:wait_until(1, 1)", 2, "t:wait_until needs a function"),
        (
            "pcall(function()\nt:wait(1) end)",
            3,
            "cannot run inside pcall",
        ),
        (
            "coroutine.wrap(function()\nt:wait(1) end)()",
            3,
            "cannot run inside a coroutine",
        ),
        ("local a = nil\nprint(a.b)", 3, "attempt to index"),
        ("host.quit()", 2, "'host'"),
    ] {
        let report = run(DOOR, body);
        assert_eq!(
            report.status,
            PlayTestStatus::ScriptError,
            "{body}: {report:?}"
        );
        assert_eq!(report.line, Some(line), "{body}: {report:?}");
        assert!(message(&report).contains(expected), "{body}: {report:?}");
        assert!(!message(&report).contains("rot/"), "{body}: {report:?}");
        assert!(
            !message(&report).contains("traceback"),
            "{body}: {report:?}"
        );
    }
    let report = run(DOOR, "coroutine.yield()");
    assert_eq!(report.status, PlayTestStatus::ScriptError, "{report:?}");
    assert!(message(&report).contains("coroutine.yield"), "{report:?}");
}

#[test]
fn pcall_cannot_carry_a_test_past_its_failure() {
    let report = run(
        DOOR,
        "pcall(function()\nt:press('jump') end)\nt:wait_ticks(9)",
    );
    assert_eq!((report.tick, report.line), (0, Some(3)), "{report:?}");
    assert!(message(&report).contains("no action"), "{report:?}");
    // An ordinary error is caught as in a game script.
    let report = run(DOOR, "pcall(error, 'mine')\nt:wait_ticks(2)");
    assert_eq!((report.status, report.tick), (PlayTestStatus::Passed, 2));
}

#[test]
fn a_game_script_error_names_the_script_its_line_and_the_wait() {
    let game = "return {on_update = function(_, _, _, host)\nif host.frame() == 4 then\nerror('stuck hinge') end\nend}";
    let report = run(game, "\n\nt:wait(1)");
    assert_eq!(report.status, PlayTestStatus::ScriptError, "{report:?}");
    assert_eq!((report.tick, report.line), (3, Some(4)));
    assert!(message(&report).contains("stuck hinge"), "{report:?}");
    let script = report.script.unwrap();
    assert_eq!(
        (script.source_id.as_str(), script.line),
        ("door-file", Some(3))
    );

    let report = run("return {on_start = function() error('no hinge') end}", "");
    assert_eq!(report.status, PlayTestStatus::ScriptError, "{report:?}");
    assert_eq!((report.tick, report.line), (0, None));
    assert_eq!(report.script.unwrap().source_id, "door-file");
}

#[test]
fn a_test_that_goes_on_too_long_names_the_wait_it_was_in() {
    let ticks = Budget { ticks: 50, ..LONG };
    let (report, _) = within(
        DOOR,
        "t:wait_ticks(20)\nt:wait(700)",
        &Arc::default(),
        ticks,
    );
    assert_eq!(report.status, PlayTestStatus::TimedOut, "{report:?}");
    assert_eq!((report.tick, report.line), (50, Some(3)));
    assert_eq!(
        message(&report),
        "Still in t:wait(700) at tick 50. A test takes at most 50 ticks."
    );
    // Exactly the limit is allowed.
    let (report, _) = within(DOOR, "t:wait_ticks(50)", &Arc::default(), ticks);
    assert_eq!((report.status, report.tick), (PlayTestStatus::Passed, 50));

    let no_time = Budget {
        time: Duration::ZERO,
        ..LONG
    };
    let (report, _) = within(
        DOOR,
        "t:wait_until(function() return false end, 9)",
        &Arc::default(),
        no_time,
    );
    assert_eq!(report.status, PlayTestStatus::TimedOut, "{report:?}");
    assert!(
        message(&report).contains("t:wait_until(..., 9)"),
        "{report:?}"
    );
    assert!(message(&report).contains("seconds"), "{report:?}");
}

#[test]
fn a_loop_without_a_wait_is_stopped_and_many_waits_are_not() {
    let report = run(DOOR, "t:wait_ticks(1)\nwhile true do end");
    assert_eq!(report.status, PlayTestStatus::TimedOut, "{report:?}");
    assert_eq!((report.tick, report.line), (1, Some(3)));
    assert!(message(&report).contains("without a wait"), "{report:?}");
    // Each part between two waits has the instructions of a whole script:
    // these parts together take three times as many.
    let report = run(
        DOOR,
        "for _ = 1, 10 do for _ = 1, 3000000 do end t:wait_ticks(1) end",
    );
    assert_eq!((report.status, report.tick), (PlayTestStatus::Passed, 10));
}

#[test]
fn cancel_ends_a_test_in_its_game_and_in_its_own_code() {
    let cancelled = Arc::new(AtomicBool::new(true));
    let (report, _) = within(DOOR, "t:wait(600)", &cancelled, LONG);
    assert_eq!((report.status, report.tick), (PlayTestStatus::Cancelled, 0));

    // Cancelled while it runs. Without the cancel neither ends for hours.
    for body in ["t:wait(1e9)", "while true do t:wait_ticks(1) end"] {
        let cancel = Arc::new(AtomicBool::new(false));
        let endless = Budget {
            ticks: u64::MAX,
            ..LONG
        };
        let other = Arc::clone(&cancel);
        let canceller = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            other.store(true, Ordering::Release);
        });
        let (report, _) = within(DOOR, body, &cancel, endless);
        canceller.join().unwrap();
        assert_eq!(report.status, PlayTestStatus::Cancelled, "{report:?}");
    }
}

#[test]
fn a_test_file_lists_its_scene_and_its_tests_in_name_order() {
    let source = r#"return { scene = "level.scene.json", tests = {
        ["The guard comes"] = function(t) end, ["A door opens"] = function(t) end,
        half = 3, [" space "] = function(t) end, function(t) end } }"#;
    let file = inspect_play_tests(FILE, source, &Arc::default()).unwrap();
    assert_eq!(file.scene, "level.scene.json");
    assert_eq!(file.tests, ["A door opens", "The guard comes"]);
    assert_eq!(file.problems.len(), 3, "{file:?}");
    assert!(
        file.problems[1].contains("\"half\" needs a function"),
        "{file:?}"
    );

    for (source, line, expected) in [
        ("return {\nscene = = }", Some(2), "unexpected symbol"),
        ("return 4", None, "a test file returns"),
        ("return { tests = {} }", None, "scene needs"),
        ("return { scene = 'a.scene.json' }", None, "tests needs"),
        ("\n\nlocal a = b.c", Some(3), "attempt to index"),
        ("while true do end", Some(1), "without a wait"),
    ] {
        let error = inspect_play_tests(FILE, source, &Arc::default()).unwrap_err();
        assert_eq!(error.line, line, "{source}: {error:?}");
        assert!(error.message.contains(expected), "{source}: {error:?}");
    }
    // Running a test of a file that does not parse says the same.
    let report = run_play_test(
        FILE,
        "return {\nscene = = }",
        "one",
        &start(DOOR),
        &mut no_scene,
        &Arc::default(),
    );
    assert_eq!(report.status, PlayTestStatus::ScriptError);
    assert_eq!(report.line, Some(2), "{report:?}");
}

#[test]
fn a_long_file_name_keeps_the_line() {
    let chunk = format!("Tests/{}/doors.lua", "a-long-folder-name".repeat(6));
    let report = run_play_test(
        &chunk,
        &file("\nlocal a = b.c"),
        "one",
        &start(DOOR),
        &mut no_scene,
        &Arc::default(),
    );
    assert_eq!(report.line, Some(3), "{report:?}");
    assert!(
        message(&report).starts_with("attempt to index"),
        "{report:?}"
    );
}

#[test]
fn one_test_leaves_nothing_for_the_next() {
    let source = r#"
    local count = 0
    local function once(t) count = count + 1 t:press("open") t:wait_ticks(3) print(count, t:tick()) end
    return { scene = "level.scene.json", tests = { a = once, b = once } }"#;
    let start = start(DOOR);
    for name in ["a", "b"] {
        let report = run_play_test(FILE, source, name, &start, &mut no_scene, &Arc::default());
        assert_eq!(report.status, PlayTestStatus::Passed, "{report:?}");
        assert_eq!(report.output, ["1\t3"]);
    }
}
