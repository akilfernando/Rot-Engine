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
