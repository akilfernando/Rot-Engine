use super::super::tests::{click, control, draft, event_actions, frame, type_into};
use super::*;

const DOOR: &str = r#"
-- functions = { not_this = 1 }
local note = [[ functions = { nor_this = 1 } ]]
local function helper() end
return {
    properties = { speed = 1 },
    functions = {
        open = function(properties, host, by)
            local x, y = 1, 2
            if x == y then y = { 1, inner = 2 } end
            for i = 1, 3 do x = x + i end
            repeat y = 1, 2 until true
        end,
        close = helper; ["take damage"] = helper,
        ['end'] = helper,
        ["a\tb"] = helper,
    },
    on_start = function() local late, also = 1, 2 end,
}
"#;

#[test]
fn a_scripts_functions_are_read_from_its_text() {
    assert_eq!(
        offered_functions(DOOR),
        ["open", "close", "take damage", "end"]
    );
    for none in [
        "",
        "return { functions = make() }",
        "functions == { a = 1 }",
        "return { functions = {} }",
        "return { functions = { function() end, 3 } }",
        "--[==[ functions = { a = 1 } ]==]",
        "functions = {",
        "\"unended",
        "[[unended",
        "é = \"é\\é",
    ] {
        assert_eq!(offered_functions(none), [""; 0], "{none}");
    }
    assert_eq!(
        offered_functions("return { functions = { a = f }"),
        ["a"],
        "a file being typed"
    );
}

fn open_with(events: &str) -> (egui::Context, Editor) {
    let mut editor = Editor::open(
        "caller".into(),
        "Assets/Caller.vscript".into(),
        Ok(format!(
            r#"{{ "variables": [{{ "name": "door", "type": "object" }}, {{ "name": "health", "value": 0 }}, {{ "name": "hit", "type": "sound" }}],
                "events": [{events}] }}"#
        )),
    );
    editor.offers = Offers {
        read_at: None,
        own: Some(vec!["own".into()]),
        variables: vec![("door".into(), vec!["open".into(), "take_damage".into()])],
    };
    let ctx = egui::Context::default();
    frame(&ctx, &mut editor, Vec::new());
    (ctx, editor)
}

#[test]
fn a_call_is_authored_from_the_menus() {
    let (ctx, mut editor) = open_with(r#"{ "on": "start", "actions": [] }"#);
    let path = "events[0].actions[0]";
    click(&ctx, &mut editor, "events[0].actions+");
    click(&ctx, &mut editor, "events[0].actions+call_script_function");
    // The new action names no function yet, so it cannot be saved.
    let (_, error) = editor.check().unwrap();
    assert_eq!(
        error.unwrap(),
        "On Start › Call Script Function › Function: names are 1 to 128 bytes"
    );
    // The script's own object is known, so its functions are offered.
    click(&ctx, &mut editor, &format!("{path}.function?"));
    click(&ctx, &mut editor, &format!("{path}.function?own"));
    assert_eq!(
        node_name(&event_actions(&editor, 0)[0], "function").as_deref(),
        Some("own")
    );
    // A name can always be typed.
    type_into(&ctx, &mut editor, &format!("{path}.function"), "typed");
    click(&ctx, &mut editor, &format!("{path}.args+"));
    type_into(&ctx, &mut editor, &format!("{path}.args[0]"), "10");
    click(&ctx, &mut editor, &format!("{path}.args+"));
    click(&ctx, &mut editor, &format!("{path}.args[0]-"));
    click(&ctx, &mut editor, &format!("{path}.args+"));
    type_into(&ctx, &mut editor, &format!("{path}.args[1]"), "4");
    click(&ctx, &mut editor, &format!("{path}.result"));
    click(&ctx, &mut editor, &format!("{path}.result=health"));
    assert!(draft(&editor).to_json().contains(
        r#"{ "do": "call_script_function", "function": "typed", "args": [0, 4], "result": "health" }"#
    ));
    assert_eq!(editor.check().unwrap().1, None);
}

#[test]
fn the_function_menu_follows_the_target_and_is_absent_when_it_is_unknown() {
    let shown = |target: &str| {
        let (ctx, editor) = open_with(&format!(
            r#"{{ "on": "trigger_enter", "actions": [{{ "do": "call_script_function", {target}"function": "a" }}] }}"#
        ));
        drop(editor);
        ctx.data(|data| {
            data.get_temp::<egui::Id>(
                egui::Id::unique("visual-script-test").with("events[0].actions[0].function?"),
            )
        })
        .is_some()
    };
    assert!(shown(""));
    assert!(shown(r#""target": "door", "#));
    assert!(!shown(r#""target": "other", "#));
    let (ctx, mut editor) = open_with(
        r#"{ "on": "start", "actions": [{ "do": "call_script_function", "target": "door", "function": "a", "args": [1, 2, 3, 4, 5, 6, 7, 8] }] }"#,
    );
    click(&ctx, &mut editor, "events[0].actions[0].function?");
    control(&ctx, "events[0].actions[0].function?open");
    click(
        &ctx,
        &mut editor,
        "events[0].actions[0].function?take_damage",
    );
    assert_eq!(
        node_name(&event_actions(&editor, 0)[0], "function").as_deref(),
        Some("take_damage")
    );
    // Eight arguments are the most there can be.
    assert!(ctx
        .data(|data| data.get_temp::<egui::Id>(
            egui::Id::unique("visual-script-test").with("events[0].actions[0].args+")
        ))
        .is_none());
    let mistake = draft(&editor)
        .to_json()
        .replacen('1', r#"{ "var": "hit" }"#, 1);
    let script = VisualScript::parse(&mistake).unwrap();
    let error = script.compile().unwrap_err().to_string();
    assert_eq!(
        describe(&script, &error),
        "On Start › Call Script Function › Argument 1: a sound cannot be passed to a script function"
    );
}

#[test]
fn offers_come_from_the_scripts_objects_and_their_object_variables() {
    use crate::scene_editor::component_inspector::AddComponent;
    let mut scene =
        ComponentScene::from_legacy(&rot_scene::Session::new(rot_scene::Scene::demo()).unwrap())
            .unwrap();
    let door = scene.objects[1].id.clone();
    let mut attach = |object: usize, source: &str| {
        let owner = scene.objects[object].id.clone();
        let script = AddComponent::Script {
            source: source.into(),
            owner,
        }
        .instance(format!("script-{object}-{source}"));
        scene.objects[object].components.push(script);
    };
    attach(0, "caller");
    attach(0, "own");
    attach(1, "other-visual");
    attach(1, "door");
    for component in &mut scene.objects[0].components {
        if let Component::Script { binding, .. } = &mut component.kind {
            for (name, value) in [("door", Some(door.clone())), ("unset", None)] {
                binding
                    .properties
                    .insert(name.into(), PropertyValue::ObjectRef(value));
            }
        }
    }
    let text = |id: &str| match id {
        "own" => Some("return { functions = { beep = f } }"),
        "door" => Some(DOOR),
        // A Visual Script gives no Lua here.
        _ => None,
    };
    let mut offers = Offers::default();
    assert_eq!(offers.names(None), None);
    offers.refresh((1, None), &scene, "caller", text);
    assert_eq!(offers.names(None), Some(&["beep".to_owned()][..]));
    assert_eq!(offers.names(Some("self")), offers.names(None));
    assert_eq!(offers.names(Some("door")).unwrap().len(), 4);
    for unknown in ["unset", "other", "$current"] {
        assert_eq!(offers.names(Some(unknown)), None, "{unknown}");
    }
    // The names are read again when the scene or the assets changed.
    offers.refresh((1, None), &scene, "caller", |_| None);
    assert_eq!(offers.names(Some("door")).unwrap().len(), 4);
    offers.refresh((1, Some(2)), &scene, "caller", |_| None);
    assert_eq!(offers.names(Some("door")), Some(&[][..]));
    // A script on no object in the scene has no known target.
    offers.refresh((2, Some(2)), &scene, "nobody", text);
    assert_eq!(offers.names(None), None);
}
