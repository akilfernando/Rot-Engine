//! Save files as a game writes and reads them: files from before Save
//! Version, upgrades, edited files and the writer thread.
use std::collections::BTreeMap;
use std::path::PathBuf;

use rot_scene::component_scene::ComponentScene;
use rot_support::save_data::{SaveSettings, SaveStore};

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::{Diagnostic, Engine, Limits, Runtime, SceneSession};

/// Writes one of everything a game saves: every kind of value, a named
/// slot, an engine setting and an object save, over two ticks so each file
/// has a backup.
const EVERYTHING: &str = r#"
local tick = 0
return {
  on_start = function(_, _, h)
    h.audio.set_bus_volume("Music", 0.25)
    h.save.set("name", "世界 \"quoted\" \\ \n")
    h.save.set("numbers", { 0, -7, 9007199254740993, 0.1, 1e300, -2.5e-9, 1 / 3 })
    h.save.set("nested", { flags = { true, false }, empty = {}, deep = { { { x = 1.5 } } } })
    h.save.slot("Profile-2").set("best_time", 61.25)
  end,
  on_update = function(_, _, _, h)
    tick = tick + 1
    h.save.set("tick", tick)
    if tick == 2 then
      h.save.objects("level", { h.self })
      h.save.slot("profile-2").set("best_time", 58)
    end
  end,
  on_save = function() return { tick = tick } end,
}"#;

fn scene(script: &str) -> ComponentScene {
    let mut scene = empty_component_scene("saves");
    scene.objects.push(simple_object("driver", None));
    attach_file_script(
        &mut scene,
        "driver",
        "save",
        "save-file",
        "Assets/Save.lua",
        script,
        BTreeMap::new(),
    );
    scene
}

/// A game's save folder in a temporary place.
struct Saves {
    _temp: tempfile::TempDir,
    base: PathBuf,
    settings: SaveSettings,
}

impl Saves {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        Self {
            _temp: temp,
            base,
            settings: SaveSettings::default(),
        }
    }

    fn version(version: u32) -> Self {
        let mut saves = Self::new();
        saves.settings.version = version;
        saves
    }

    fn path(&self, file: &str) -> PathBuf {
        self.base.join("Game/saves").join(file)
    }

    fn read(&self, file: &str) -> String {
        String::from_utf8(std::fs::read(self.path(file)).unwrap()).unwrap()
    }

    fn put(&self, file: &str, bytes: impl AsRef<[u8]>) {
        std::fs::create_dir_all(self.path("")).unwrap();
        std::fs::write(self.path(file), bytes).unwrap();
    }

    fn session(&self) -> SceneSession {
        let store = SaveStore::for_game(&self.base, "Game")
            .unwrap()
            .with_rules(self.settings.rules("Game"));
        SceneSession::new(vec![("saves".into(), "saves".into())], "saves".into())
            .with_save_store(store)
    }

    fn start(&self, script: &str) -> Result<Play, Diagnostic> {
        let mut engine = Engine::new(Limits::default()).unwrap();
        let runtime =
            engine.reset_component_with_session(&scene(script), 0, false, self.session())?;
        Ok(Play { engine, runtime })
    }
}

/// A run of one script.
struct Play {
    engine: Engine,
    runtime: Runtime,
}

impl Play {
    fn step(&mut self) -> Result<(), Diagnostic> {
        self.engine.step(&mut self.runtime).map(drop)
    }

    /// Publish what changed and return what the Console would show.
    fn flush(&self) -> Vec<String> {
        self.runtime.flush_saves()
    }

    fn messages(&self) -> Vec<String> {
        self.runtime
            .script_logs()
            .iter()
            .map(|log| log.message.clone())
            .collect()
    }
}

const OLD: &str = include_str!("../../rot-support/tests/saves/default.json");
const OLD_BACKUP: &str = include_str!("../../rot-support/tests/saves/default.bak.json");
const OLD_PROFILE: &str = include_str!("../../rot-support/tests/saves/profile-2.json");
const OLD_PROFILE_BACKUP: &str = include_str!("../../rot-support/tests/saves/profile-2.bak.json");

#[test]
fn a_project_that_sets_nothing_writes_the_files_an_earlier_editor_wrote() {
    let saves = Saves::new();
    let mut play = saves.start(EVERYTHING).unwrap();
    assert!(play.flush().is_empty());
    for _ in 0..2 {
        play.step().unwrap();
        assert!(play.flush().is_empty());
    }
    assert_eq!(saves.read("default.json"), OLD);
    assert_eq!(saves.read("default.json.bak"), OLD_BACKUP);
    assert_eq!(saves.read("profile-2.json"), OLD_PROFILE);
    assert_eq!(saves.read("profile-2.json.bak"), OLD_PROFILE_BACKUP);
}

#[test]
fn an_earlier_editors_file_reads_the_same_and_is_not_rewritten_by_reading() {
    for version in [1, 3] {
        let saves = Saves::version(version);
        saves.put("default.json", OLD);
        saves.put("profile-2.json", OLD_PROFILE);
        let play = saves
            .start(
                r#"return { on_start = function(_, _, h)
                    local s = h.save
                    assert(s.get("name") == "世界 \"quoted\" \\ \n")
                    local n = s.get("numbers")
                    assert(#n == 7 and n[2] == -7 and n[3] == 9007199254740993)
                    assert(tostring(n[3]) == "9007199254740993" and n[4] == 0.1 and n[7] == 1 / 3)
                    assert(s.get("nested").deep[1][1].x == 1.5)
                    assert(s.get("tick") == 2 and s.version() == 1)
                    assert(s.slot("profile-2").get("best_time") == 58)
                    assert(h.audio.bus_volume("Music") == 0.25)
                end }"#,
            )
            .unwrap();
        let warnings = play.flush();
        assert_eq!(warnings.len(), if version == 1 { 0 } else { 2 });
        assert_eq!(saves.read("default.json"), OLD);
        assert_eq!(saves.read("profile-2.json"), OLD_PROFILE);
        assert!(!saves.path("default.json.bak").exists());
    }
}

/// Upgrades by renaming a key, and logs each call.
const UPGRADE: &str = r#"
return {
  on_start = function(_, _, h)
    h.save.on_upgrade(function(slot, from)
      h.log("upgrade " .. slot .. " " .. from)
      local save = h.save.slot(slot)
      -- Reading the slot here does not start another upgrade.
      save.set("time", save.get("best_time", 0) * 1000)
      save.delete("best_time")
      save.set("from", from)
    end)
  end,
  on_update = function(_, _, _, h)
    local save = h.save.slot("profile-2")
    h.log("time " .. save.get("time") .. " version " .. h.save.version("profile-2"))
  end,
}"#;

#[test]
fn an_old_slot_is_upgraded_once_and_written_at_the_projects_version() {
    let saves = Saves::version(3);
    saves.put("profile-2.json", OLD_PROFILE);
    let mut play = saves.start(UPGRADE).unwrap();
    play.step().unwrap();
    assert_eq!(
        play.messages(),
        ["upgrade profile-2 1", "time 58000 version 3"]
    );
    assert!(play.flush().is_empty());
    let upgraded =
        r#"{"format":"rot-save","version":2,"save_version":3,"data":{"from":1,"time":58000}}"#;
    assert_eq!(saves.read("profile-2.json"), upgraded);
    // The file from before the upgrade is the backup.
    assert_eq!(saves.read("profile-2.json.bak"), OLD_PROFILE);
    play.step().unwrap();
    assert_eq!(play.messages(), ["time 58000 version 3"]);
    // The next run reads an up to date slot.
    let mut again = saves.start(UPGRADE).unwrap();
    again.step().unwrap();
    assert_eq!(again.messages(), ["time 58000 version 3"]);
    assert!(again.flush().is_empty());
    assert_eq!(saves.read("profile-2.json"), upgraded);
}

#[test]
fn two_slots_upgrade_on_their_own_and_one_may_read_the_other() {
    let saves = Saves::version(2);
    saves.put(
        "a.json",
        r#"{"format":"rot-save","version":1,"data":{"n":1}}"#,
    );
    saves.put(
        "b.json",
        r#"{"format":"rot-save","version":1,"data":{"n":2}}"#,
    );
    let mut play = saves
        .start(
            r#"return {
              on_start = function(_, _, h)
                h.save.on_upgrade(function(slot, from)
                  h.log(slot .. " begins at " .. h.save.version(slot))
                  local other = slot == "a" and "b" or "a"
                  local sum = h.save.slot(slot).get("n") + h.save.slot(other).get("n")
                  h.save.slot(slot).set("sum", sum)
                  h.log(slot .. " ends")
                end)
              end,
              on_update = function(_, _, _, h)
                h.log("sums " .. h.save.slot("a").get("sum") .. " " .. h.save.slot("b").get("sum"))
              end,
            }"#,
        )
        .unwrap();
    play.step().unwrap();
    assert_eq!(
        play.messages(),
        [
            "a begins at 1",
            "b begins at 1",
            "b ends",
            "a ends",
            "sums 3 3"
        ]
    );
    assert!(play.flush().is_empty());
    for (slot, n) in [("a", 1), ("b", 2)] {
        assert_eq!(
            saves.read(&format!("{slot}.json")),
            format!(
                r#"{{"format":"rot-save","version":2,"save_version":2,"data":{{"n":{n},"sum":3}}}}"#
            )
        );
    }
}

#[test]
fn an_error_in_an_upgrade_leaves_the_file_and_the_slot_as_they_were() {
    let failing = |read: &str| {
        format!(
            r#"local tries = 0
            return {{
              on_start = function(_, _, h)
                h.save.on_upgrade(function(slot)
                  tries = tries + 1
                  h.save.slot(slot).set("best_time", "lost")
                  h.save.slot("other").set("made", true)
                  if tries < 3 then error("bad upgrade") end
                  h.save.slot(slot).set("best_time", tries)
                end)
              end,
              on_update = function(_, _, _, h)
                local save = h.save.slot("profile-2")
                {read}
              end,
            }}"#
        )
    };
    // The error is raised by the read, so the tick is refused.
    let saves = Saves::version(2);
    saves.put("profile-2.json", OLD_PROFILE);
    let mut play = saves.start(&failing(r#"save.get("best_time")"#)).unwrap();
    let error = play.step().unwrap_err();
    assert!(error.message.contains("bad upgrade"), "{}", error.message);
    assert_eq!(
        play.flush(),
        [r#"Save slot "profile-2" was not upgraded: its on_upgrade function failed."#]
    );
    assert_eq!(saves.read("profile-2.json"), OLD_PROFILE);
    assert!(!saves.path("profile-2.json.bak").exists());
    assert!(!saves.path("other.json").exists());

    // A script that catches it finds the slot as it was, and the next read
    // tries again.
    let mut play = saves
        .start(&failing(
            r#"local ok = pcall(save.get, "best_time")
               h.log(tostring(ok) .. " " .. h.save.version("profile-2"))"#,
        ))
        .unwrap();
    play.step().unwrap();
    assert_eq!(play.messages(), ["false 1"]);
    assert_eq!(play.flush().len(), 1);
    play.step().unwrap();
    assert!(play.flush().is_empty(), "said once");
    assert_eq!(saves.read("profile-2.json"), OLD_PROFILE);
    assert!(!saves.path("other.json").exists());
    play.step().unwrap();
    assert_eq!(play.messages(), ["true 2"]);
    assert!(play.flush().is_empty());
    assert!(saves.read("profile-2.json").contains(r#""best_time":3"#));
    assert!(saves.path("other.json").exists());
}

#[test]
fn a_slot_from_a_newer_game_is_read_and_keeps_its_number() {
    let saves = Saves::version(2);
    let newer = r#"{"format":"rot-save","version":2,"save_version":7,"data":{"n":1}}"#;
    saves.put("default.json", newer);
    let script = |update: &str| {
        format!(
            r#"return {{
              on_start = function(_, _, h)
                h.save.on_upgrade(function() error("not for a newer save") end)
              end,
              on_update = function(_, _, _, h)
                assert(h.save.version() == 7 and h.save.get("n") == 1)
                {update}
              end,
            }}"#
        )
    };
    let mut play = saves.start(&script("")).unwrap();
    play.step().unwrap();
    assert!(play.flush().is_empty());
    assert_eq!(saves.read("default.json"), newer);
    // A change is still the game's to make; the number stays.
    let mut play = saves.start(&script(r#"h.save.set("m", 2)"#)).unwrap();
    play.step().unwrap();
    assert!(play.flush().is_empty());
    assert_eq!(
        saves.read("default.json"),
        r#"{"format":"rot-save","version":2,"save_version":7,"data":{"m":2,"n":1}}"#
    );
    // Clearing it starts over at this game's version.
    let mut play = saves.start(&script("h.save.clear()")).unwrap();
    play.step().unwrap();
    assert!(play.flush().is_empty());
    assert_eq!(
        saves.read("default.json"),
        r#"{"format":"rot-save","version":2,"save_version":2,"data":{}}"#
    );
}

#[test]
fn engine_settings_do_not_pass_an_old_slot_off_as_upgraded() {
    let saves = Saves::version(2);
    saves.put("default.json", OLD);
    let mut play = saves
        .start(
            r#"return { on_update = function(_, _, _, h) h.audio.set_bus_volume("Music", 0.5) end }"#,
        )
        .unwrap();
    play.step().unwrap();
    assert!(play.flush().is_empty());
    assert_eq!(
        saves.read("default.json"),
        OLD.replace(r#""music":0.25"#, r#""music":0.5"#)
    );
    // Clearing needs no upgrade and keeps the engine's settings.
    let mut play = saves
        .start(
            r#"return {
              on_start = function(_, _, h) h.save.on_upgrade(function() error("not needed") end) end,
              on_update = function(_, _, _, h) h.save.clear() h.save.set("n", 1) end,
            }"#,
        )
        .unwrap();
    play.step().unwrap();
    assert!(play.flush().is_empty());
    assert_eq!(
        saves.read("default.json"),
        r#"{"format":"rot-save","version":2,"save_version":2,"data":{"n":1,"rot.settings":{"volumes":{"music":0.5}}}}"#
    );
}

#[test]
fn an_old_slot_read_with_no_upgrade_function_is_reported_once_and_keeps_its_version() {
    let saves = Saves::version(2);
    saves.put("profile-2.json", OLD_PROFILE);
    let mut play = saves
        .start(
            r#"return { on_update = function(_, _, _, h)
                h.save.slot("profile-2").set("n", h.save.slot("profile-2").get("n", 0) + 1)
            end }"#,
        )
        .unwrap();
    play.step().unwrap();
    assert_eq!(
        play.flush(),
        [r#"Save slot "profile-2" (version 1) was read with no on_upgrade function."#]
    );
    play.step().unwrap();
    assert!(play.flush().is_empty());
    assert_eq!(
        saves.read("profile-2.json"),
        r#"{"format":"rot-save","version":1,"data":{"best_time":58,"n":2}}"#
    );
}

#[test]
fn without_a_save_folder_nothing_is_old() {
    // Play Checks and recorded checks run this way.
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine
        .reset_component_with_session(
            &scene(
                UPGRADE
                    .replace("save.get(\"time\")", "save.get(\"time\", 0)")
                    .as_str(),
            ),
            0,
            false,
            SceneSession::new(Vec::new(), "saves".into()),
        )
        .unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.script_logs()[0].message, "time 0 version 1");
    assert_eq!(runtime.script_logs().len(), 1);
}

/// Logs what each script callback and `host.save.edited` say.
const LISTENING: &str = r#"
return {
  on_save_edited = function(slot, h)
    h.log("edited " .. slot .. " " .. tostring(h.save.edited(slot)))
  end,
  on_update = function(_, _, _, h)
    h.log("coins " .. h.save.get("coins") .. " " .. tostring(h.save.edited()))
  end,
}"#;

fn noticing_with_a_save() -> Saves {
    let mut saves = Saves::new();
    saves.settings.notice_edits = true;
    saves.settings.key = "blue door".into();
    let play = saves
        .start(r#"return { on_start = function(_, _, h) h.save.set("coins", 10) end }"#)
        .unwrap();
    assert!(play.flush().is_empty());
    saves
}

#[test]
fn an_edited_save_loads_and_the_scripts_are_told_once() {
    let saves = noticing_with_a_save();
    let mut play = saves.start(LISTENING).unwrap();
    play.step().unwrap();
    assert_eq!(play.messages(), ["coins 10 false"]);

    let written = saves.read("default.json");
    saves.put(
        "default.json",
        written.replace("\"coins\":10", "\"coins\":99"),
    );
    let mut play = saves.start(LISTENING).unwrap();
    play.step().unwrap();
    assert_eq!(play.messages(), ["edited default true", "coins 99 true"]);
    play.step().unwrap();
    assert_eq!(play.messages(), ["coins 99 true"]);
    assert!(play.flush().is_empty());

    // The next scene of the same run is not told again.
    let session = play.runtime.scene_session_for("saves".into());
    let runtime = play
        .engine
        .reset_component_with_session(&scene(LISTENING), 0, false, session)
        .unwrap();
    play.runtime = runtime;
    play.step().unwrap();
    assert_eq!(play.messages(), ["coins 99 true"]);
}

#[test]
fn an_edit_waits_for_a_script_that_asks_to_hear_of_it() {
    let saves = noticing_with_a_save();
    let written = saves.read("default.json");
    saves.put("default.json", written.replace("10", "11"));
    let quiet = r#"return { on_update = function(_, _, _, h) h.save.get("coins") end }"#;
    let mut play = saves.start(quiet).unwrap();
    play.step().unwrap();
    let session = play.runtime.scene_session_for("saves".into());
    play.runtime = play
        .engine
        .reset_component_with_session(&scene(LISTENING), 0, false, session)
        .unwrap();
    play.step().unwrap();
    assert_eq!(play.messages(), ["edited default true", "coins 11 true"]);
    // An error in the callback is the script's, as in any other.
    let mut play = saves
        .start(r#"return { on_save_edited = function(slot) error("no " .. slot) end }"#)
        .unwrap();
    let error = play.step().unwrap_err();
    assert!(error.message.contains("no default"), "{}", error.message);
}

#[test]
fn a_save_with_no_check_value_is_not_edited_and_gets_one_when_written() {
    let mut saves = Saves::new();
    saves.settings.notice_edits = true;
    saves.put(
        "default.json",
        r#"{"format":"rot-save","version":1,"data":{"coins":3}}"#,
    );
    let mut play = saves
        .start(&LISTENING.replace("h.log(\"coins", "h.save.set(\"n\", 1) h.log(\"coins"))
        .unwrap();
    play.step().unwrap();
    assert_eq!(play.messages(), ["coins 3 false"]);
    assert!(play.flush().is_empty());
    assert!(saves
        .read("default.json")
        .starts_with(r#"{"format":"rot-save","version":2,"check":""#));
    // A changed Save Key makes it one from elsewhere.
    saves.settings.key = "new".into();
    let mut play = saves.start(LISTENING).unwrap();
    play.step().unwrap();
    assert_eq!(play.messages(), ["edited default true", "coins 3 true"]);
}

/// Holds the lock every write takes, as a disk that does not answer would.
#[cfg(unix)]
fn hold(saves: &Saves) -> std::fs::File {
    std::fs::create_dir_all(saves.path("")).unwrap();
    let lock = std::fs::File::open(saves.path("")).unwrap();
    lock.lock().unwrap();
    lock
}

const COUNTING: &str = r#"
local tick = 0
return { on_update = function(_, _, _, h)
    tick = tick + 1
    h.save.set("n", tick)
    h.save.slot("b").set("n", tick * 2)
end }"#;

#[cfg(unix)]
#[test]
fn ticks_go_on_while_the_disk_is_busy_and_the_last_value_lands() {
    let saves = Saves::new();
    let held = hold(&saves);
    let mut play = saves.start(COUNTING).unwrap();
    for _ in 0..50 {
        play.step().unwrap();
        assert!(play.runtime.queue_saves().is_empty());
    }
    // Every tick is done and nothing is written.
    assert!(!saves.path("default.json").exists());
    drop(held);
    assert!(play.flush().is_empty());
    assert_eq!(
        saves.read("default.json"),
        r#"{"format":"rot-save","version":1,"data":{"n":50}}"#
    );
    assert_eq!(
        saves.read("b.json"),
        r#"{"format":"rot-save","version":1,"data":{"n":100}}"#
    );
}

#[cfg(unix)]
#[test]
fn a_run_that_ends_with_writes_queued_loses_nothing() {
    for end_with_drop in [false, true] {
        let saves = Saves::new();
        let held = hold(&saves);
        let mut play = saves.start(COUNTING).unwrap();
        for _ in 0..3 {
            play.step().unwrap();
            play.runtime.queue_saves();
        }
        std::thread::scope(|scope| {
            scope.spawn(move || drop(held));
            if end_with_drop {
                drop(play);
            } else {
                // A run whose last tick was refused writes what came before.
                play.runtime.settle_saves(|warning| panic!("{warning}"));
                assert!(saves.read("default.json").contains(r#""n":3"#));
                drop(play);
            }
        });
        assert!(saves.read("default.json").contains(r#""n":3"#));
        assert!(saves.read("b.json").contains(r#""n":6"#));
    }
}

#[test]
fn a_scene_change_carries_the_queue_on_in_order() {
    let saves = Saves::new();
    let mut play = saves.start(COUNTING).unwrap();
    for round in 0..4 {
        for _ in 0..3 {
            play.step().unwrap();
            assert!(play.runtime.queue_saves().is_empty());
        }
        let session = play.runtime.scene_session_for("saves".into());
        let script = COUNTING.replace("local tick = 0", &format!("local tick = {}", round * 10));
        play.runtime = play
            .engine
            .reset_component_with_session(&scene(&script), 0, false, session)
            .unwrap();
    }
    play.step().unwrap();
    assert!(play.flush().is_empty());
    assert!(saves.read("default.json").contains(r#""n":31"#));
    assert!(saves.read("b.json").contains(r#""n":62"#));
}

#[test]
fn a_failed_write_is_reported_on_a_later_tick_and_tried_again_on_the_next_change() {
    let saves = Saves::new();
    let mut play = saves
        .start(
            r#"local tick = 0
            return { on_update = function(_, _, _, h)
                tick = tick + 1
                if tick ~= 2 then h.save.set("n", tick) end
                h.log(tostring(h.save.flush()))
            end }"#,
        )
        .unwrap();
    // A file stands where the game's folder should be.
    std::fs::write(saves.base.join("Game"), "in the way").unwrap();
    play.step().unwrap();
    // Nothing was saved before this tick, and its own save is not in yet.
    assert_eq!(play.messages(), ["true"]);
    assert!(play.runtime.queue_saves().is_empty());
    play.step().unwrap();
    assert_eq!(play.messages(), ["false"]);
    let warnings = play.runtime.queue_saves();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(
        warnings[0].starts_with(r#"Could not publish save slot "default": "#),
        "{warnings:?}"
    );
    std::fs::remove_file(saves.base.join("Game")).unwrap();
    play.step().unwrap();
    assert!(play.runtime.queue_saves().is_empty());
    play.step().unwrap();
    assert_eq!(play.messages(), ["true"]);
    // `flush` waited: tick 3's change is on disk before tick 4 is accepted.
    assert_eq!(
        saves.read("default.json"),
        r#"{"format":"rot-save","version":1,"data":{"n":3}}"#
    );
    assert!(play.flush().is_empty());
    assert!(saves.read("default.json").contains(r#""n":4"#));
}

#[test]
fn a_failed_slot_nothing_changes_is_tried_again_at_the_end() {
    let saves = Saves::new();
    let mut play = saves
        .start(r#"return { on_start = function(_, _, h) h.save.set("n", 1) end }"#)
        .unwrap();
    std::fs::write(saves.base.join("Game"), "in the way").unwrap();
    assert_eq!(play.flush().len(), 1);
    assert!(play.flush().is_empty(), "the same failure is said once");
    std::fs::remove_file(saves.base.join("Game")).unwrap();
    play.step().unwrap();
    assert!(play.flush().is_empty());
    assert!(saves.read("default.json").contains(r#""n":1"#));
}

#[test]
fn a_damaged_slot_is_set_aside_by_the_writer_and_then_written() {
    let saves = Saves::new();
    saves.put("default.json", "{ damaged");
    let mut play = saves.start(COUNTING).unwrap();
    let warnings = play.flush();
    assert_eq!(
        warnings,
        [r#"Save slot "default" started empty and retained the damaged files."#]
    );
    assert!(!saves.path("default.json").exists());
    play.step().unwrap();
    assert!(play.flush().is_empty());
    assert!(saves.read("default.json").contains(r#""n":1"#));
    let kept = std::fs::read_dir(saves.path(""))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.to_string_lossy().contains(".rot-save-damaged-"))
        .unwrap();
    assert_eq!(std::fs::read(kept).unwrap(), b"{ damaged");
}

/// Tick time with a 4 MiB slot changed every tick. Figures only: run with
/// `--ignored --nocapture`.
#[test]
#[ignore = "prints timings"]
fn bench_tick_with_a_large_save() {
    let temp =
        tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR").to_owned() + "/../../target/tmp").unwrap();
    let store = SaveStore::for_game(&temp.path().canonicalize().unwrap(), "Large").unwrap();
    let script = r#"
        local tick = 0
        return {
          on_start = function(_, _, h)
            for part = 1, 64 do
              local rows = {}
              for row = 1, 512 do
                rows[row] = { id = row, name = string.rep("x", 88), at = { row * 0.5, part, 0 } }
              end
              h.save.slot("large").set("part" .. part, rows)
            end
          end,
          on_update = function(_, _, _, h)
            tick = tick + 1
            h.save.slot("large").set("tick", tick)
          end,
        }"#;
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine
        .reset_component_with_session(
            &scene(script),
            0,
            false,
            SceneSession::new(Vec::new(), "saves".into()).with_save_store(store.clone()),
        )
        .unwrap();
    assert!(runtime.flush_saves().is_empty());
    let (mut step, mut publish) = (Vec::new(), Vec::new());
    for _ in 0..40 {
        let started = std::time::Instant::now();
        engine.step(&mut runtime).unwrap();
        let stepped = std::time::Instant::now();
        assert!(runtime.queue_saves().is_empty());
        step.push(stepped - started);
        publish.push(stepped.elapsed());
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(runtime.flush_saves().is_empty());
    let bytes = std::fs::metadata(temp.path().join("Large/saves/large.json"))
        .unwrap()
        .len();
    let show = |name: &str, mut times: Vec<std::time::Duration>| {
        times.sort();
        eprintln!(
            "{name}: median {:?}, worst {:?}",
            times[times.len() / 2],
            times[times.len() - 1]
        );
    };
    eprintln!("slot {bytes} bytes");
    show("step", step);
    show("publish", publish);
}
