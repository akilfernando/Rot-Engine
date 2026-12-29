//! The project string table: seeding a session, the saved language choice.
use super::*;
use crate::SceneSession;
use rot_scene::game_ui::{UiCanvas, UiRect, UiText};
use rot_scene::localization::StringTable;
use rot_support::save_data::SaveStore;
use std::sync::Arc;

fn table() -> Arc<StringTable> {
    Arc::new(
        StringTable::parse("key,English,Français\nmenu.play,Play,Jouer\nmenu.quit,Quit,\n")
            .unwrap(),
    )
}

/// A Canvas with one Text keyed `menu.play`, and an optional script on it.
fn menu(script: Option<&str>) -> ComponentScene {
    let mut scene = empty_component_scene("locale-table");
    scene.objects.extend([
        simple_object("canvas", None),
        simple_object("play", Some("canvas")),
    ]);
    scene.objects[0].components.push(ComponentInstance {
        id: "canvas-component".into(),
        enabled: true,
        kind: Component::UiCanvas(UiCanvas::default()),
    });
    scene.objects[1].components.extend([
        ComponentInstance {
            id: "play-rect".into(),
            enabled: true,
            kind: Component::UiRect(UiRect::default()),
        },
        ComponentInstance {
            id: "play-text".into(),
            enabled: true,
            kind: Component::UiText(UiText {
                text: "Authored".into(),
                key: "menu.play".into(),
                ..UiText::default()
            }),
        },
    ]);
    if let Some(code) = script {
        attach_file_script(
            &mut scene,
            "play",
            "language",
            "language-file",
            "Assets/Language.lua",
            code,
            BTreeMap::new(),
        );
    }
    scene
}

fn shown(runtime: &crate::Runtime) -> String {
    let ui = runtime.draw_frame().ui().unwrap();
    ui.plan
        .layers
        .iter()
        .flat_map(|layer| &layer.rows)
        .flat_map(|row| &row.elements)
        .find_map(|element| match element {
            rot_scene::game_ui::UiElement::Text { id, value } if id == "play-text" => {
                Some(ui.text(id, value).into_owned())
            }
            _ => None,
        })
        .unwrap()
}

fn start(scene: &ComponentScene, session: SceneSession) -> crate::Runtime {
    Engine::new(Limits::default())
        .unwrap()
        .reset_component_with_session(scene, 0, false, session)
        .unwrap()
}

fn session(store: Option<&SaveStore>) -> SceneSession {
    let session = SceneSession::new(Vec::new(), "locale-table".into()).with_string_table(table());
    match store {
        Some(store) => session.with_save_store(store.clone()),
        None => session,
    }
}

#[test]
fn a_string_table_shows_its_first_language_with_no_script() {
    let runtime = start(&menu(None), session(None));
    assert_eq!(shown(&runtime), "Play");
}

#[test]
fn a_script_switches_the_table_language_and_missing_cells_keep_authored_text() {
    let scene = menu(Some(
        r#"return { on_update = function(_, _, _, host)
            assert(host.locale.language() == "English")
            host.locale.set("Français")
            assert(host.locale.text("menu.play") == "Jouer" and host.locale.text("menu.quit") == nil)
        end }"#,
    ));
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine
        .reset_component_with_session(&scene, 0, false, session(None))
        .unwrap();
    assert_eq!(shown(&runtime), "Play");
    engine.step(&mut runtime).unwrap();
    assert_eq!(shown(&runtime), "Jouer");
}

#[test]
fn host_locale_add_merges_over_the_table() {
    let scene = menu(Some(
        r#"return { on_start = function(_, _, host)
            host.locale.add("English", { ["menu.play"] = "Start" })
        end }"#,
    ));
    assert_eq!(shown(&start(&scene, session(None))), "Start");
}

#[test]
fn the_chosen_language_is_restored_in_a_new_session_with_the_same_store() {
    let temp = tempfile::tempdir().unwrap();
    let store = SaveStore::for_game(&temp.path().canonicalize().unwrap(), "Locale").unwrap();
    let chooser = menu(Some(
        r#"return { on_start = function(_, _, host) host.locale.set("Français") end }"#,
    ));
    let first = start(&chooser, session(Some(&store)));
    assert_eq!(shown(&first), "Jouer");
    assert!(first.flush_saves().is_empty());
    assert_eq!(
        store.load("default").unwrap().data["rot.settings"]["language"],
        "Français"
    );
    // A later launch has no script at all.
    let second = start(&menu(None), session(Some(&store)));
    assert_eq!(shown(&second), "Jouer");
    // Without the store the first language shows again.
    assert_eq!(shown(&start(&menu(None), session(None))), "Play");
}

#[test]
fn an_unknown_saved_language_is_ignored() {
    let temp = tempfile::tempdir().unwrap();
    let store = SaveStore::for_game(&temp.path().canonicalize().unwrap(), "Locale").unwrap();
    let wide =
        Arc::new(StringTable::parse("key,English,Klingon\nmenu.play,Play,Heghlu\n").unwrap());
    let chooser = menu(Some(
        r#"return { on_start = function(_, _, host) host.locale.set("Klingon") end }"#,
    ));
    let first = start(
        &chooser,
        SceneSession::new(Vec::new(), "locale-table".into())
            .with_string_table(wide)
            .with_save_store(store.clone()),
    );
    assert!(first.flush_saves().is_empty());
    let second = start(&menu(None), session(Some(&store)));
    assert_eq!(shown(&second), "Play");
}

#[test]
fn a_language_chosen_in_a_tick_that_errors_is_not_saved() {
    let temp = tempfile::tempdir().unwrap();
    let store = SaveStore::for_game(&temp.path().canonicalize().unwrap(), "Locale").unwrap();
    let scene = menu(Some(
        r#"return { on_update = function(_, _, _, host)
            host.locale.set("Français")
            error("later")
        end }"#,
    ));
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine
        .reset_component_with_session(&scene, 0, false, session(Some(&store)))
        .unwrap();
    assert!(engine.step(&mut runtime).is_err());
    assert!(runtime.flush_saves().is_empty());
    let next = start(&menu(None), session(Some(&store)));
    assert_eq!(shown(&next), "Play");
}

fn tagged() -> Arc<StringTable> {
    Arc::new(
        StringTable::parse("key,en,fr,ja\nmenu.play,Play,Jouer,プレイ\nmenu.quit,Quit,,\n")
            .unwrap(),
    )
}

fn settings(default: Option<&str>, fallback: Option<&str>) -> LocalizationSettings {
    LocalizationSettings {
        default_language: default.map(Into::into),
        fallback_language: fallback.map(Into::into),
        ..Default::default()
    }
}

/// A session over the tagged table with the project's settings and the
/// system's languages passed in as data.
fn localized(settings: &LocalizationSettings, system: &[&str]) -> SceneSession {
    let table = tagged();
    let columns = table.languages.clone();
    SceneSession::new(Vec::new(), "locale-table".into())
        .with_string_table(table)
        .with_localization(
            settings,
            &columns,
            system.iter().map(|name| (*name).to_owned()).collect(),
        )
}

#[test]
fn a_game_starts_in_the_matching_system_language_then_the_default() {
    let unset = settings(None, None);
    assert_eq!(shown(&start(&menu(None), localized(&unset, &[]))), "Play");
    assert_eq!(
        shown(&start(&menu(None), localized(&unset, &["fr_CA.UTF-8"]))),
        "Jouer"
    );
    assert_eq!(
        shown(&start(&menu(None), localized(&unset, &["de", "ja_JP"]))),
        "プレイ"
    );
    let french = settings(Some("fr"), None);
    assert_eq!(shown(&start(&menu(None), localized(&french, &[]))), "Jouer");
    assert_eq!(
        shown(&start(&menu(None), localized(&french, &["de"]))),
        "Jouer"
    );
    assert_eq!(
        shown(&start(&menu(None), localized(&french, &["en-GB"]))),
        "Play"
    );
    // A default that is not a column starts in the first column.
    let missing = settings(Some("de"), Some("de"));
    assert_eq!(shown(&start(&menu(None), localized(&missing, &[]))), "Play");
}

#[test]
fn a_saved_choice_wins_over_the_system_and_the_default() {
    let temp = tempfile::tempdir().unwrap();
    let store = SaveStore::for_game(&temp.path().canonicalize().unwrap(), "Locale").unwrap();
    let chooser = menu(Some(
        r#"return { on_start = function(_, _, host) host.locale.set("en") end }"#,
    ));
    let french = settings(Some("fr"), None);
    let first = start(
        &chooser,
        localized(&french, &["ja"]).with_save_store(store.clone()),
    );
    assert!(first.flush_saves().is_empty());
    for system in [&[][..], &["ja"], &["fr"]] {
        let next = start(
            &menu(None),
            localized(&french, system).with_save_store(store.clone()),
        );
        assert_eq!(shown(&next), "Play", "{system:?}");
    }
    // A language kept across Reset also wins over the system.
    let kept = start(&menu(None), localized(&french, &["ja"]).with_language("en"));
    assert_eq!(shown(&kept), "Play");
}

#[test]
fn a_preview_language_wins_over_a_saved_choice_and_saves_nothing() {
    let temp = tempfile::tempdir().unwrap();
    let store = SaveStore::for_game(&temp.path().canonicalize().unwrap(), "Locale").unwrap();
    let chooser = menu(Some(
        r#"return { on_start = function(_, _, host) host.locale.set("en") end }"#,
    ));
    let unset = settings(None, None);
    let first = start(
        &chooser,
        localized(&unset, &[]).with_save_store(store.clone()),
    );
    assert!(first.flush_saves().is_empty());
    let saved = || store.load("default").unwrap().data;
    let before = saved();
    assert_eq!(before["rot.settings"]["language"], "en");
    // The preview starts in French over the saved English and writes nothing.
    let previewed = start(
        &menu(None),
        localized(&unset, &["ja"])
            .with_save_store(store.clone())
            .with_preview_language("fr"),
    );
    assert_eq!(shown(&previewed), "Jouer");
    assert!(previewed.flush_saves().is_empty());
    assert_eq!(saved(), before);
    // A column the table lacks leaves the normal start.
    let unknown = start(
        &menu(None),
        localized(&unset, &[])
            .with_save_store(store.clone())
            .with_preview_language("de"),
    );
    assert_eq!(shown(&unknown), "Play");
    // A script's own choice still applies and is still saved.
    let japanese = menu(Some(
        r#"return { on_start = function(_, _, host) host.locale.set("ja") end }"#,
    ));
    let chosen = start(
        &japanese,
        localized(&unset, &[])
            .with_save_store(store.clone())
            .with_preview_language("fr"),
    );
    assert_eq!(shown(&chosen), "プレイ");
    assert!(chosen.flush_saves().is_empty());
    assert_eq!(saved()["rot.settings"]["language"], "ja");
}

#[test]
fn the_fallback_language_fills_keys_the_shown_language_lacks() {
    let scene = menu(Some(
        r#"return { on_start = function(_, _, host)
            host.log(tostring(host.locale.text("menu.quit")))
            host.locale.add("en", { ["menu.help"] = "Help" })
            host.log(tostring(host.locale.text("menu.help")))
            host.locale.set("")
            host.log(tostring(host.locale.text("menu.quit")))
        end }"#,
    ));
    let logs = |runtime: &crate::Runtime| {
        runtime
            .script_logs()
            .iter()
            .map(|log| log.message.clone())
            .collect::<Vec<_>>()
    };
    let with = start(&scene, localized(&settings(Some("fr"), Some("en")), &[]));
    assert_eq!(logs(&with), ["Quit", "Help", "nil"]);
    let without = start(&scene, localized(&settings(Some("fr"), None), &[]));
    assert_eq!(logs(&without), ["nil", "nil", "nil"]);
    // The Canvas shows the fallback's string for a key the language lacks.
    let quit = |runtime: &crate::Runtime| {
        runtime
            .draw_frame()
            .ui()
            .unwrap()
            .strings
            .get("menu.quit")
            .cloned()
    };
    let with = start(
        &menu(None),
        localized(&settings(Some("fr"), Some("en")), &[]),
    );
    assert_eq!(quit(&with).as_deref(), Some("Quit"));
    assert_eq!(shown(&with), "Jouer");
    let without = start(&menu(None), localized(&settings(Some("fr"), None), &[]));
    assert_eq!(quit(&without), None);
}

#[test]
fn host_locale_system_returns_what_the_host_read_and_nothing_otherwise() {
    let scene = menu(Some(
        r#"return { on_start = function(_, _, host)
            host.log(table.concat(host.locale.system(), " ") .. "|" .. #host.locale.system())
        end }"#,
    ));
    let read = |session| start(&scene, session).script_logs()[0].message.clone();
    assert_eq!(
        read(localized(&settings(None, None), &["pt_BR", "en"])),
        "pt_BR en|2"
    );
    assert_eq!(read(localized(&settings(None, None), &[])), "|0");
    // A run whose host passes no system languages, such as a Play Check or
    // the Build's check run, never sees the machine's.
    assert_eq!(read(session(None)), "|0");
}

use rot_scene::localization::LocalizationSettings;

fn valued() -> SceneSession {
    let table = Arc::new(
        StringTable::parse(
            "key,en,fr\nmenu.play,Play {name},Jouer {name}\nbroken,Hello {name,Salut\n",
        )
        .unwrap(),
    );
    SceneSession::new(Vec::new(), "locale-table".into()).with_string_table(table)
}

fn messages(runtime: &crate::Runtime) -> Vec<(crate::ScriptLogLevel, String)> {
    runtime
        .script_logs()
        .iter()
        .map(|log| (log.level, log.message.clone()))
        .collect()
}

#[test]
fn host_locale_format_fills_places_and_reports_each_problem_once() {
    use crate::ScriptLogLevel::{Info, Warning};
    let scene = menu(Some(
        r#"return { on_start = function(_, _, host)
            host.log(host.locale.format("menu.play", { name = "Ada" }))
            host.log(host.locale.format("menu.play", {}))
            host.log(host.locale.format("menu.play"))
            host.log(host.locale.format("broken", { name = "Ada" }))
            host.log(host.locale.format("broken", { name = "Ada" }))
            host.log(tostring(host.locale.format("menu.none", {})))
            host.locale.set("fr")
            host.log(host.locale.format("menu.play", { name = 7 }))
        end }"#,
    ));
    let logs = messages(&start(&scene, valued()));
    let info = |text: &str| (Info, text.to_owned());
    assert_eq!(
        logs,
        [
            info("Play Ada"),
            (Warning, "String menu.play (en): no value for {name}".into()),
            info("Play {name}"),
            info("Play {name}"),
            (Warning, "String broken (en): a { is not closed".into()),
            info("Hello {name"),
            info("Hello {name"),
            info("nil"),
            info("Jouer 7"),
        ]
    );
    // Values a script gives wrongly are the script's error.
    for (values, error) in [
        (r#"{ [1] = "x" }"#, "Value names must be strings"),
        (r#"{ name = {} }"#, "Value name: A date needs"),
        (r#"{ ["a b"] = 1 }"#, "must be 1 to 64 letters"),
        (
            "{ name = 0/0 }",
            "must be a string, a finite number or date parts",
        ),
    ] {
        let scene = menu(Some(&format!(
            r#"return {{ on_start = function(_, _, host)
                host.locale.format("menu.play", {values})
            end }}"#
        )));
        let failure = Engine::new(Limits::default())
            .unwrap()
            .reset_component_with_session(&scene, 0, false, valued())
            .map(|_| ())
            .expect_err("bad values fail");
        assert!(failure.to_string().contains(error), "{failure}");
    }
}

#[test]
fn a_keyed_text_shows_its_string_with_values_in_each_language() {
    let scene = menu(Some(
        r#"local step = 0
        return {
            on_start = function(_, _, host)
                host.self:component("UiText"):set_values({ name = "Ada" })
            end,
            on_update = function(_, _, _, host)
                step = step + 1
                local text = host.self:component("UiText")
                if step == 1 then host.locale.set("fr")
                elseif step == 2 then text:set_text("Own")
                elseif step == 3 then text:set_values({ name = 3 })
                elseif step == 4 then text:set_values(nil) end
            end,
        }"#,
    ));
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine
        .reset_component_with_session(&scene, 0, false, valued())
        .unwrap();
    assert_eq!(shown(&runtime), "Play Ada");
    let mut seen = Vec::new();
    for _ in 0..4 {
        engine.step(&mut runtime).unwrap();
        seen.push(shown(&runtime));
    }
    assert_eq!(seen, ["Jouer Ada", "Own", "Jouer 3", "Jouer {name}"]);
}

/// An Inspector edit of the Text during Play must not drop the values a
/// script gave it: they are the only thing its override entry holds.
#[test]
fn an_authored_edit_in_play_keeps_a_keyed_texts_values() {
    let first = menu(Some(
        r#"return {
            on_start = function(_, _, host)
                host.self:component("UiText"):set_values({ name = "Ada" })
            end,
        }"#,
    ));
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine
        .reset_component_with_session(&first, 0, false, valued())
        .unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(shown(&runtime), "Play Ada");

    let mut edited = first.clone();
    for component in &mut edited.objects[1].components {
        if let Component::UiText(text) = &mut component.kind {
            text.wrap = !text.wrap;
        }
    }
    let patch = LiveComponentPatch::from_scene_diff(&first, &edited).unwrap();
    engine.apply_live_patch(&mut runtime, &patch).unwrap();
    assert_eq!(shown(&runtime), "Play Ada");
    engine.step(&mut runtime).unwrap();
    assert_eq!(shown(&runtime), "Play Ada");
}

#[test]
fn set_values_needs_a_text_with_a_key() {
    let mut scene = menu(Some(
        r#"return { on_start = function(_, _, host)
            host.self:component("UiText"):set_values({ name = "Ada" })
        end }"#,
    ));
    let Component::UiText(text) = &mut scene.objects[1].components[1].kind else {
        unreachable!()
    };
    text.key.clear();
    let error = Engine::new(Limits::default())
        .unwrap()
        .reset_component_with_session(&scene, 0, false, valued())
        .map(|_| ())
        .expect_err("set_values on a Text without a key fails");
    assert!(error.to_string().contains("Localization Key"), "{error}");
}

#[test]
fn plural_forms_follow_the_shown_language_in_scripts_and_on_the_canvas() {
    let table = Arc::new(
        StringTable::parse(concat!(
            "key,en,fr,ru\n",
            "menu.play,\"{n, plural, one {# coin} other {# coins}}\",",
            "\"{n, plural, one {# pièce} other {# pièces}}\",",
            "\"{n, plural, one {# монета} few {# монеты} many {# монет} other {# монеты}}\"\n",
        ))
        .unwrap(),
    );
    let scene = menu(Some(
        r#"local step = 0
        return {
            on_start = function(_, _, host)
                host.self:component("UiText"):set_values({ n = 0 })
                local said = {}
                for _, language in ipairs({ "en", "fr", "ru" }) do
                    host.locale.set(language)
                    for _, n in ipairs({ 0, 1, 2, 5, 21 }) do
                        said[#said + 1] = host.locale.format("menu.play", { n = n })
                    end
                end
                host.log(table.concat(said, "|"))
                host.locale.set("en")
            end,
            on_update = function(_, _, _, host)
                step = step + 1
                if step == 1 then host.locale.set("fr")
                elseif step == 2 then host.locale.set("ru")
                elseif step == 3 then host.self:component("UiText"):set_values({ n = 22 }) end
            end,
        }"#,
    ));
    let session = SceneSession::new(Vec::new(), "locale-table".into()).with_string_table(table);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine
        .reset_component_with_session(&scene, 0, false, session)
        .unwrap();
    assert_eq!(
        runtime.script_logs()[0].message,
        "0 coins|1 coin|2 coins|5 coins|21 coins|\
         0 pièce|1 pièce|2 pièces|5 pièces|21 pièces|\
         0 монет|1 монета|2 монеты|5 монет|21 монета"
    );
    let mut seen = vec![shown(&runtime)];
    for _ in 0..3 {
        engine.step(&mut runtime).unwrap();
        seen.push(shown(&runtime));
    }
    assert_eq!(seen, ["0 coins", "0 pièce", "0 монет", "22 монеты"]);
}

/// A Rich Text's string with a value: the script reads and sets Rich Text,
/// and a player's name in a value is drawn as typed, never as tags.
#[test]
fn set_rich_text_switches_tags_and_a_value_is_never_read_as_a_tag() {
    let mut scene = menu(Some(
        r#"local ticks = 0
        return { on_update = function(_, _, _, host)
            ticks = ticks + 1
            local text = host.self:component("UiText")
            if ticks == 1 then
                assert(text.rich_text == false)
                text:set_rich_text(true)
                assert(text.rich_text == false, "staged until the tick ends")
                text:set_values({ name = "<b>Ada</b>" })
            elseif ticks == 2 then
                assert(text.rich_text == true)
                text:set_rich_text(false)
            end
        end }"#,
    ));
    let table = Arc::new(
        StringTable::parse("key,English\nmenu.play,<color=red>Hi</color> {name}\n").unwrap(),
    );
    let session = SceneSession::new(Vec::new(), "locale-table".into()).with_string_table(table);
    if let Component::UiText(text) = &mut scene.objects[1].components[1].kind {
        text.text = "Authored".into();
    }
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine
        .reset_component_with_session(&scene, 0, false, session)
        .unwrap();
    engine.step(&mut runtime).unwrap();
    // On: the string's tags style it, the value's brackets are escaped.
    let drawn = shown(&runtime);
    assert_eq!(drawn, "<color=red>Hi</color> &lt;b>Ada&lt;/b>");
    let runs = rot_scene::game_ui::rich::parse(&drawn).unwrap();
    assert_eq!(runs[1].text, " <b>Ada</b>");
    assert!(!runs[1].bold);
    engine.step(&mut runtime).unwrap();
    // Off again: every bracket is a character, nothing escaped.
    assert_eq!(shown(&runtime), "<color=red>Hi</color> <b>Ada</b>");
}

fn numbered() -> SceneSession {
    let table = Arc::new(
        StringTable::parse(
            "key,en,fr\nscore,\"{name}: {score, number} ({share, percent})\",\"{name} : {score, number} ({share, percent})\"\nold,{score} {count},{score} {count}\n",
        )
        .unwrap(),
    );
    SceneSession::new(Vec::new(), "locale-table".into()).with_string_table(table)
}

#[test]
fn host_locale_number_and_styled_places_follow_the_language() {
    use crate::ScriptLogLevel::Info;
    let scene = menu(Some(
        r#"return { on_start = function(_, _, host)
            host.log(host.locale.number(1234.5))
            host.log(host.locale.number(-1234567))
            host.log(host.locale.number(0.456, { style = "percent" }))
            host.log(host.locale.number(0.12345, { style = "percent", decimals = 1 }))
            host.log(host.locale.number(2, { decimals = 2 }))
            host.log(host.locale.number(65.9, { style = "duration" }))
            host.log(host.locale.number(1/0))
            host.log(host.locale.format("score", { name = "Ada", score = 1234.5, share = 0.25 }))
            host.log(host.locale.format("old", { score = 1234.5, count = 1000000 }))
            host.locale.set("fr")
            host.log(host.locale.number(1234.5))
            host.log(host.locale.format("score", { name = "Ada", score = 1234.5, share = 0.25 }))
            host.log(host.locale.format("old", { score = 1234.5, count = 1000000 }))
        end }"#,
    ));
    let logs = messages(&start(&scene, numbered()));
    let info = |text: &str| (Info, text.replace('_', "\u{a0}"));
    assert_eq!(
        logs,
        [
            info("1,234.5"),
            info("-1,234,567"),
            info("46%"),
            info("12.3%"),
            info("2.00"),
            info("1:05"),
            info("∞"),
            info("Ada: 1,234.5 (25%)"),
            info("1234.5 1000000"),
            info("1_234,5"),
            info("Ada : 1_234,5 (25_%)"),
            info("1234.5 1000000"),
        ]
    );
    for (call, error) in [
        (r#"host.locale.number("12")"#, "needs a number"),
        (
            r#"host.locale.number(1, { style = "numbr" })"#,
            "style must be",
        ),
        ("host.locale.number(1, { decimals = 10 })", "0 to 9"),
        ("host.locale.number(1, { decimals = 1.5 })", "0 to 9"),
        ("host.locale.number(1, { colour = 1 })", "Unknown option"),
        (
            r#"host.locale.number(1, { style = "duration", decimals = 1 })"#,
            "does not apply",
        ),
    ] {
        let scene = menu(Some(&format!(
            "return {{ on_start = function(_, _, host) {call} end }}"
        )));
        let failure = Engine::new(Limits::default())
            .unwrap()
            .reset_component_with_session(&scene, 0, false, numbered())
            .map(|_| ())
            .expect_err("bad options fail");
        assert!(failure.to_string().contains(error), "{call}: {failure}");
    }
}

#[test]
fn host_locale_escape_keeps_a_value_plain_on_a_rich_text() {
    let mut scene = menu(Some(
        r#"return { on_start = function(_, _, host)
            local name = host.locale.escape("<b>Ada</b> & Bo")
            host.log(name)
            host.self:component("UiText"):set_text(host.locale.format("score", { name = name, score = 1, share = 1 }))
        end }"#,
    ));
    let Component::UiText(text) = &mut scene.objects[1].components[1].kind else {
        unreachable!()
    };
    text.rich_text = true;
    let runtime = start(&scene, numbered());
    assert_eq!(
        messages(&runtime),
        [(
            crate::ScriptLogLevel::Info,
            "&lt;b>Ada&lt;/b> &amp; Bo".into()
        )]
    );
    let runs = rot_scene::game_ui::rich::parse(&shown(&runtime)).unwrap();
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert!(!runs[0].bold);
    assert_eq!(runs[0].text, "<b>Ada</b> & Bo: 1 (100%)");
}
