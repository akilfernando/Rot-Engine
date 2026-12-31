//! Play tests of games that load scenes and quit.
use std::collections::BTreeMap;

use rot_scene::game_variables::{GameValue, GameVariable, GameVariableType};
use rot_scene::input::ActionDefinition;
use serde_json::json;

use super::tests::{message, run_through};
use super::*;
use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::visual_script_runtime_fields_tests::{clip, CLIP};

/// A scene `id` whose object "{id}-lead" runs `code`.
fn level(id: &str, code: &str) -> ComponentScene {
    let mut scene = empty_component_scene(id);
    let lead = format!("{id}-lead");
    scene.objects.push(simple_object(&lead, None));
    scene.actions = BTreeMap::from([(
        "go".into(),
        ActionDefinition {
            kind: serde_json::from_value(json!({"type": "button", "keys": ["e"]})).unwrap(),
            ..Default::default()
        },
    )]);
    let (component, source) = (format!("{id}-script"), format!("{id}-file"));
    let path = format!("Assets/{id}.lua");
    attach_file_script(
        &mut scene,
        &lead,
        &component,
        &source,
        &path,
        code,
        BTreeMap::new(),
    );
    scene
}

/// Play `body` in a project of these scenes, from the first. Also gives the
/// files the runner asked for.
fn play_levels(levels: &[ComponentScene], body: &str) -> (PlayTestReport, Vec<String>) {
    let start = started_in(levels);
    let mut asked = Vec::new();
    let mut load = |name: &str| {
        asked.push(name.to_owned());
        let scene = levels.iter().skip(1).find(|scene| file(scene) == name);
        let scene = scene.filter(|scene| scene.id != "broken");
        scene
            .map(|scene| (Arc::new(scene.clone()), PlayTestAssets::default()))
            .ok_or_else(|| "The file is damaged.".to_owned())
    };
    let report = run_through(&start, &mut load, body);
    (report, asked)
}

fn file(scene: &ComponentScene) -> String {
    format!("{}.scene.json", scene.id)
}

/// The start of a test in the first of these Scenes in Build.
fn started_in(levels: &[ComponentScene]) -> PlayTestStart {
    let variables = [GameVariable {
        name: "coins".into(),
        ty: GameVariableType::Number,
        default: GameValue::Number(0.0),
    }];
    let entries = levels.iter().map(|scene| (file(scene), scene.id.clone()));
    PlayTestStart {
        scene: Arc::new(levels[0].clone()),
        // Only the first scene brings the clip.
        assets: PlayTestAssets {
            clips: [(CLIP.to_owned(), clip())].into(),
            ..Default::default()
        },
        session: SceneSession::new(entries.collect(), file(&levels[0]))
            .with_game_variables(&variables),
        addressed: None,
        start_button: None,
        tick_nanos: 16_666_667,
    }
}

fn passes(levels: &[ComponentScene], body: &str) -> PlayTestReport {
    let (report, _) = play_levels(levels, body);
    assert_eq!(report.status, PlayTestStatus::Passed, "{report:?}");
    report
}

/// Goes to `next` in the scene's third tick, one coin, one global and one
/// save richer.
fn walks_to(next: &str) -> String {
    format!(
        r#"return {{on_update = function(_, _, _, host)
            if host.frame() ~= 3 then return end
            host.vars.set("coins", host.vars.get("coins") + 1)
            host.globals.walked = (host.globals.walked or "") .. ">{next}"
            host.save.set("walked", host.save.get("walked", 0) + 1)
            host.load_scene("{next}")
        end}}"#
    )
}

const REST: &str = "return {on_start = function() end}";

#[test]
fn a_test_follows_the_game_through_three_scene_loads() {
    let end = r#"return {on_start = function(_, _, host)
        if host.vars.get("coins") == 3 then
            assert(host.globals.walked == ">b>a>c", host.globals.walked)
            assert(host.save.get("walked") == 3)
            host.vars.set("coins", 30)
        end
    end}"#;
    // The first scene goes on to c the second time, so it starts afresh and
    // yet knows what the game carried.
    let first = r#"return {on_update = function(_, _, _, host)
        if host.frame() ~= 3 then return end
        local next = host.vars.get("coins") == 0 and "b" or "c"
        host.vars.set("coins", host.vars.get("coins") + 1)
        host.globals.walked = (host.globals.walked or "") .. ">" .. next
        host.save.set("walked", host.save.get("walked", 0) + 1)
        host.load_scene(next)
    end}"#;
    let levels = [
        level("a", first),
        level("b", &walks_to("a")),
        level("c", end),
    ];
    let body = r#"
        t:expect_equal(t:scene(), "a.scene.json")
        t:wait_ticks(2)
        t:expect_equal(t:scene(), "a.scene.json")
        t:wait_ticks(1)
        t:expect_equal(t:scene(), "b.scene.json")
        t:expect_equal(t:count("a-lead"), 0)
        t:expect(t:object("b-lead"))
        t:expect_equal(t:variable("coins"), 1)
        t:wait_ticks(3)
        t:expect_equal(t:scene(), "a.scene.json")
        -- One wait can go through a change.
        t:wait_ticks(5)
        t:expect_equal(t:scene(), "c.scene.json")
        t:expect_equal(t:variable("coins"), 30)
        t:expect_equal(t:tick(), 11)"#;
    let (report, asked) = play_levels(&levels, body);
    assert_eq!(report.status, PlayTestStatus::Passed, "{report:?}");
    assert_eq!(report.tick, 11);
    // The scene the test starts in is the one it was given.
    assert_eq!(asked, ["b.scene.json", "c.scene.json"]);
    // Saves and variables of one run are not there in the next.
    assert_eq!(play_levels(&levels, body).0, report);
}

#[test]
fn an_object_read_before_a_change_is_an_error_even_in_the_same_scene_again() {
    let levels = [level("a", &walks_to("a"))];
    let (report, _) = play_levels(
        &levels,
        "local lead = t:object('a-lead')\nt:wait_ticks(2)\nprint(lead.name)\nt:wait_ticks(1)\nprint(lead.name)",
    );
    assert_eq!(report.status, PlayTestStatus::ScriptError, "{report:?}");
    assert_eq!((report.tick, report.line), (3, Some(6)));
    assert_eq!(report.output, ["a-lead"]);
    assert!(message(&report).contains("before the game changed scenes"));
}

#[test]
fn kept_objects_come_along_and_a_refused_load_says_so() {
    let keeper = r#"return {
        on_start = function(_, _, host) host.keep(host.self) end,
        on_update = function(transform, _, _, host)
            transform.translation[1] = transform.translation[1] + 1
            if host.frame() == 3 and not host.arrived_kept then host.load_scene("b") end
        end}"#;
    let mut levels = [level("a", keeper), level("b", REST)];
    let cup = simple_object("cup", Some("a-lead"));
    levels[0].objects.push(cup);
    passes(
        &levels,
        "t:wait_ticks(5)
         t:expect_equal(t:scene(), 'b.scene.json')
         t:expect(t:object('b-lead'))
         t:expect_near(t:object('a-lead').position[1], 5, 0.001)",
    );

    // b has another object with the ID of the kept cup, so the game stays in a.
    let mut other = simple_object("cup", None);
    other.name = "Rock".into();
    levels[1].objects.push(other);
    let report = passes(
        &levels,
        "local lead = t:object('a-lead')
         t:wait_ticks(5)
         t:expect_equal(t:scene(), 'a.scene.json')
         t:expect_near(lead.position[1], 5, 0.001)",
    );
    assert_eq!(report.output.len(), 1, "{report:?}");
    assert!(report.output[0].starts_with("Scene load refused. "));
    assert!(report.output[0].contains("Rock"), "{report:?}");
}

#[test]
fn a_kept_object_brings_the_clip_it_plays() {
    let keeper = r#"return {on_start = function(_, _, host)
        host.keep(host.self)
        if not host.arrived_kept then host.load_scene("b") end
    end}"#;
    let mut levels = [level("a", keeper), level("b", REST)];
    let player = json!({"id": "a-animator", "enabled": true, "type": "animator",
        "binding": {"clip": CLIP, "looping": true, "targets": {"Rig": "rig"}}});
    levels[0].objects.push(simple_object("rig", Some("a-lead")));
    levels[0].objects[0]
        .components
        .push(serde_json::from_value(player).unwrap());
    passes(
        &levels,
        "t:wait_ticks(1)
         t:expect_equal(t:scene(), 'b.scene.json')
         local before = t:object('rig').position[2]
         t:wait_ticks(9)
         t:expect(t:object('rig').position[2] > before)",
    );
}

#[test]
fn a_load_at_the_start_takes_one_tick_and_keeps_the_first_press() {
    let boot = r#"return {on_start = function(_, _, host) host.load_scene("menu") end}"#;
    let menu = r#"return {on_update = function(_, _, _, host)
        if host.button("go").pressed then host.vars.set("coins", host.frame()) end
    end}"#;
    passes(
        &[level("boot", boot), level("menu", menu)],
        "t:expect_equal(t:scene(), 'boot.scene.json')
         t:tap('go')
         t:wait_ticks(1)
         t:expect_equal(t:scene(), 'menu.scene.json')
         t:expect_equal(t:variable('coins'), 0)
         t:wait_ticks(1)
         t:expect_equal(t:variable('coins'), 1)",
    );
}

#[test]
fn scenes_that_load_each_other_for_ever_reach_the_tick_limit() {
    let to = |next: &str| {
        format!("return {{on_start = function(_, _, host) host.load_scene('{next}') end}}")
    };
    let levels = [level("a", &to("b")), level("b", &to("a"))];
    passes(
        &levels,
        "t:wait_ticks(40)\nt:expect_equal(t:tick(), 40)\nt:expect_equal(t:scene(), 'a.scene.json')",
    );
}

#[test]
fn an_action_held_across_a_change_must_be_pressed_again() {
    let there = r#"return {on_update = function(_, _, _, host)
        local go = host.button("go")
        if go.held or go.pressed or go.released then
            host.vars.set("coins", host.vars.get("coins") + (go.pressed and 100 or 1))
        end
    end}"#;
    let levels = [level("a", &walks_to("b")), level("b", there)];
    passes(
        &levels,
        "t:press('go')
         t:wait_ticks(6)
         t:expect_equal(t:variable('coins'), 1)
         t:release('go')
         t:wait_ticks(1)
         t:expect_equal(t:variable('coins'), 1)
         t:press('go')
         t:wait_ticks(1)
         t:expect_equal(t:variable('coins'), 101)",
    );
}

#[test]
fn quit_ends_the_game_and_not_the_test() {
    let quits = "return {on_update = function(_, _, _, host)
        if host.button('go').pressed then host.quit() end
    end}";
    let levels = [level("a", quits)];
    let start = "local lead = t:object('a-lead')\nt:press('go')\n";
    let report = passes(
        &levels,
        &format!(
            "{start}t:wait_until(function() return t:scene() == nil end, 1)
             t:expect_equal(t:tick(), 1)
             t:release('go')
             t:wait_ticks(4)
             t:expect_equal(t:tick(), 5)"
        ),
    );
    assert_eq!(report.tick, 5);
    for call in [
        "lead.name",
        "t:object('a-lead')",
        "t:variable('coins')",
        "t:press('go')",
    ] {
        let (report, _) = play_levels(&levels, &format!("{start}t:wait_ticks(1)\nprint({call})"));
        assert_eq!(report.status, PlayTestStatus::ScriptError, "{report:?}");
        assert_eq!((report.tick, report.line), (1, Some(5)), "{call}");
        assert_eq!(message(&report), "the game has quit", "{call}");
    }
}

#[test]
fn a_scene_that_cannot_start_ends_the_test_with_its_name() {
    let run = |next: &str, code: &str| {
        let levels = [level("a", &walks_to(next)), level(next, code)];
        play_levels(&levels, "\nt:wait_ticks(9)").0
    };
    let report = run("broken", REST);
    assert_eq!(report.status, PlayTestStatus::ScriptError, "{report:?}");
    assert_eq!((report.tick, report.line), (3, Some(3)));
    assert_eq!(
        message(&report),
        "Couldn't load broken.scene.json. The file is damaged."
    );

    // Both while it starts and later, the script is one of the new scene.
    for (code, tick) in [
        ("return {on_start = function()\nerror('no lamp') end}", 3),
        ("return {on_update = function()\nerror('no lamp') end}", 3),
    ] {
        let report = run("b", code);
        assert_eq!(report.status, PlayTestStatus::ScriptError, "{report:?}");
        assert_eq!((report.tick, report.line), (tick, Some(3)));
        assert!(message(&report).contains("no lamp"), "{report:?}");
        let script = report.script.unwrap();
        assert_eq!(
            (script.source_id.as_str(), script.line),
            ("b-file", Some(2))
        );
        assert_eq!(script.scene_file.as_deref(), Some("b.scene.json"));
    }
}

#[test]
fn an_error_while_a_scene_closes_ends_the_test() {
    for leave in ["host.load_scene('b')", "host.quit()"] {
        let code = format!(
            "return {{on_destroy = function()\nerror('still open') end,
              on_update = function(_, _, _, host) {leave} end}}"
        );
        let levels = [level("a", &code), level("b", REST)];
        let (report, _) = play_levels(&levels, "t:wait_ticks(9)");
        assert_eq!(report.status, PlayTestStatus::ScriptError, "{report:?}");
        assert_eq!((report.tick, report.line), (1, Some(2)), "{leave}");
        assert!(message(&report).contains("still open"), "{report:?}");
        assert_eq!(report.script.unwrap().source_id, "a-file");
    }
}

#[test]
fn a_kept_script_that_fails_is_named_as_in_the_scene_it_came_from() {
    let keeper = r#"return {
  on_start = function(_, _, host)
    host.keep(host.self)
  end,
  on_update = function(_, _, _, host)
    if host.frame() ~= 2 then return end
    local rooms = host.globals.rooms or 0
    if rooms == LAST then
      error("no lamp") end
    host.globals.rooms = rooms + 1
    host.load_scene(rooms == 0 and "b" or "c")
  end}"#;
    // The other scenes name another script "a-file", so the kept one gets
    // a new ID in each.
    for (last, tick, file) in [(1, 4, "b"), (2, 6, "c")] {
        let mut levels = [
            level("a", &keeper.replace("LAST", &last.to_string())),
            level("b", REST),
            level("c", REST),
        ];
        for scene in &mut levels[1..] {
            attach_file_script(
                scene,
                &format!("{}-lead", scene.id),
                "other-script",
                "a-file",
                "Assets/other.lua",
                REST,
                BTreeMap::new(),
            );
        }
        let (report, _) = play_levels(&levels, "t:wait_ticks(20)");
        assert_eq!(report.status, PlayTestStatus::ScriptError, "{report:?}");
        assert_eq!(report.tick, tick - 1, "{report:?}");
        assert!(message(&report).contains("a-file:9"), "{file}: {report:?}");
        assert!(!message(&report).contains("file-lua"), "{report:?}");
        let script = report.script.unwrap();
        assert_eq!(
            (script.source_id.as_str(), script.line),
            ("a-file", Some(9))
        );
        assert_eq!(script.scene_file.as_deref(), Some("a.scene.json"));
    }
}

#[test]
fn a_kept_script_that_fails_as_the_next_scene_starts_is_named_too() {
    let keeper = r#"return {
  on_start = function(_, _, host)
    host.keep(host.self)
    if host.arrived_kept then error("no lamp") end
  end,
  on_update = function(_, _, _, host) host.load_scene("b") end}"#;
    let levels = [level("a", keeper), level("b", REST)];
    let (report, _) = play_levels(&levels, "t:wait_ticks(20)");
    assert_eq!(report.status, PlayTestStatus::ScriptError, "{report:?}");
    let script = report.script.unwrap();
    assert_eq!(
        (script.source_id.as_str(), script.line),
        ("a-file", Some(4))
    );
    assert_eq!(script.scene_file.as_deref(), Some("a.scene.json"));
}

#[test]
fn a_test_whose_last_tick_ends_over_its_time_does_not_pass() {
    let start = started_in(&[
        level(
            "a",
            "return {on_update = function(_, _, _, host) host.load_scene('b') end}",
        ),
        level("b", REST),
    ]);
    let time = std::time::Duration::from_millis(500);
    // The limit is behind it once the scene is there.
    let mut load = |_: &str| {
        std::thread::sleep(time);
        Ok((Arc::new(level("b", REST)), PlayTestAssets::default()))
    };
    let source = "return { scene = 'a', tests = { one = function(t)\nt:wait_ticks(1) end } }";
    let run = Run {
        start: &start,
        load: &mut load,
        cancel: &Arc::default(),
        budget: Budget { ticks: 10, time },
    };
    let (report, _) = run_within("Tests/slow.lua", source, "one", run);
    assert_eq!(report.status, PlayTestStatus::TimedOut, "{report:?}");
    assert_eq!(report.line, Some(2));
    assert!(
        message(&report).starts_with("Still in t:wait_ticks(1) at tick "),
        "{report:?}"
    );
}

#[test]
fn the_start_button_leads_to_its_scene_without_a_tick_of_the_old_one() {
    let title = r#"return {
        on_start = function(_, _, host) host.keep(host.self) end,
        on_update = function(_, _, _, host)
            if host.button("go").pressed then host.vars.set("coins", 50) end
            host.globals.seen = host.frame()
        end}"#;
    let hall = r#"return {on_update = function(_, _, _, host)
        if host.button("go").held then host.vars.set("coins", 70) end
        if host.frame() == 1 then host.vars.set("coins", host.globals.seen) end
    end}"#;
    let levels = [level("a", title), level("b", hall)];
    let mut start = started_in(&levels);
    start.start_button = Some(StartButton {
        scene: "a.scene.json".into(),
        action: "go".into(),
        destination: Ok("b.scene.json".into()),
    });
    let mut load = |file: &str| {
        assert_eq!(file, "b.scene.json");
        Ok((Arc::new(levels[1].clone()), PlayTestAssets::default()))
    };
    let body = "t:wait_ticks(2)
        t:press('go')
        t:wait_ticks(1)
        t:expect_equal(t:scene(), 'b.scene.json')
        t:expect_equal(t:tick(), 3)
        t:expect_equal(t:count('a-lead'), 0)
        t:expect_equal(t:variable('coins'), 0)
        t:wait_ticks(5)
        t:expect_equal(t:variable('coins'), 2)
        t:press('go')
        t:wait_ticks(1)
        t:expect_equal(t:scene(), 'b.scene.json')
        t:expect_equal(t:variable('coins'), 70)";
    let report = run_through(&start, &mut load, body);
    assert_eq!(report.status, PlayTestStatus::Passed, "{report:?}");

    // Another button is no way out, and without the setting neither is this.
    start.start_button = None;
    let report = run_through(
        &start,
        &mut load,
        "t:press('go')\nt:wait_ticks(3)\nt:expect_equal(t:scene(), 'a.scene.json')\nt:expect_equal(t:variable('coins'), 50)",
    );
    assert_eq!(report.status, PlayTestStatus::Passed, "{report:?}");
}

#[test]
fn a_menu_script_starts_and_quits_the_game() {
    let title = |call: &str| {
        format!(
            "return {{on_update = function(_, _, _, host)
                if host.frame() == 2 then host.ui.{call}() end
            end}}"
        )
    };
    let levels = [level("a", &title("start")), level("b", REST)];
    let mut start = started_in(&levels);
    start.start_button = Some(StartButton {
        scene: "a.scene.json".into(),
        action: "go".into(),
        destination: Ok("b.scene.json".into()),
    });
    let mut load = |_: &str| Ok((Arc::new(levels[1].clone()), PlayTestAssets::default()));
    let body = "t:wait_ticks(2)
        t:expect_equal(t:scene(), 'a.scene.json')
        t:wait_ticks(1)
        t:expect_equal(t:scene(), 'b.scene.json')";
    let report = run_through(&start, &mut load, body);
    assert_eq!(report.status, PlayTestStatus::Passed, "{report:?}");
    passes(
        &[level("a", &title("quit"))],
        "t:wait_ticks(1)
         t:expect(t:scene())
         t:wait_ticks(1)
         t:expect_equal(t:scene(), nil)",
    );
}

#[test]
fn a_paused_game_goes_to_the_scene_it_asked_for_and_does_not_start() {
    let play = |calls: &str, body: &str| {
        let code = format!(
            "return {{
                on_start = function(_, _, host) host.ui.pause(true) {calls} end,
                on_update = function(_, _, _, host) host.vars.set('coins', 9) end}}"
        );
        let levels = [level("a", &code), level("b", REST)];
        let mut start = started_in(&levels);
        start.start_button = Some(StartButton {
            scene: "a.scene.json".into(),
            action: "go".into(),
            destination: Ok("b.scene.json".into()),
        });
        let mut load = |_: &str| Ok((Arc::new(levels[1].clone()), PlayTestAssets::default()));
        run_through(&start, &mut load, body)
    };
    let report = play(
        "host.load_scene('b')",
        "t:wait_ticks(1)
         t:expect_equal(t:scene(), 'b.scene.json')
         t:wait_ticks(5)
         t:expect_equal(t:variable('coins'), 0)",
    );
    assert_eq!(report.status, PlayTestStatus::Passed, "{report:?}");
    let report = play(
        "host.ui.quit()",
        "t:wait_ticks(1)\nt:expect_equal(t:scene(), nil)",
    );
    assert_eq!(report.status, PlayTestStatus::Passed, "{report:?}");

    // A start waits for the end of the pause, which a player ends in a menu.
    // The Start Button is not read either.
    for (calls, before) in [("host.ui.start()", ""), ("", "t:press('go')")] {
        let report = play(calls, &format!("{before}\nt:wait_ticks(1)"));
        assert_eq!(report.status, PlayTestStatus::Failed, "{report:?}");
        assert_eq!((report.tick, report.line), (0, Some(3)), "{report:?}");
        assert!(
            message(&report).starts_with("The game is paused, so t:wait_ticks(1) "),
            "{report:?}"
        );
    }
    // Asked for before the pause ends in another call of the same script, it
    // is still there in the next tick.
    let report = play(
        "host.ui.start() host.ui.pause(false)",
        "t:wait_ticks(1)\nt:expect_equal(t:scene(), 'b.scene.json')",
    );
    assert_eq!(report.status, PlayTestStatus::Passed, "{report:?}");
}
