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
                Some(ui.text(id, value).to_owned())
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
