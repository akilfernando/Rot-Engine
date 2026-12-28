use super::*;

fn open_graph(ctx: &egui::Context, source: &str) -> Editor {
    let mut editor = Editor::open(
        "test".into(),
        "Assets/Test.vscript".into(),
        Ok(source.into()),
    );
    frame(ctx, &mut editor, vec![]);
    frame(ctx, &mut editor, vec![]);
    assert!(!editor.graph.active);
    click(ctx, &mut editor, "Graph");
    assert!(editor.graph.active);
    editor
}

#[test]
fn automatic_log_before_positioned_run_function_is_clickable_after_save_and_reopen() {
    // Button Counter after adding Log in List and moving it above Run Function.
    let sample =
        include_str!("../../../../../examples/content/button-counter/Assets/Counter.vscript");
    let mut source: serde_json::Value = serde_json::from_str(sample).unwrap();
    source["events"][0]["actions"]
        .as_array_mut()
        .unwrap()
        .insert(
            0,
            serde_json::json!({"do":"log","message":"Before the call"}),
        );
    let mut text = source.to_string();
    let lua = compile(&text).unwrap();
    for _ in 0..2 {
        let ctx = egui::Context::default();
        let mut editor = open_graph(&ctx, &text);
        click(&ctx, &mut editor, "graph-1");
        assert!(drawn(&ctx, "events[0].actions[0].message"));
        click(&ctx, &mut editor, "graph-2");
        assert!(drawn(&ctx, "events[0].actions[1].function"));
        assert!(!editor.dirty());
        assert!(editor.history.undo.is_empty());
        let Some(Outcome::Save(saved)) = click(&ctx, &mut editor, "save") else {
            panic!("Counter should save");
        };
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&saved).unwrap(),
            source
        );
        assert_eq!(compile(&saved).unwrap(), lua);
        text = saved;
    }
}

#[test]
fn inspecting_a_nested_action_and_returning_to_list_does_not_edit_the_script() {
    let ctx = egui::Context::default();
    let sample =
        include_str!("../../../../../examples/content/button-counter/Assets/Counter.vscript");
    let mut editor = open_graph(&ctx, sample);
    click(&ctx, &mut editor, "graph-7");
    let message = control(&ctx, "events[1].actions[3].then[0].message");
    assert!(ctx
        .read_response(message)
        .unwrap()
        .interact_rect
        .is_positive());
    click(&ctx, &mut editor, "graph-9");
    let x = control(&ctx, "events[1].actions[3].then[1].actions[0].by[0]");
    assert!(ctx.read_response(x).unwrap().interact_rect.is_positive());
    click(&ctx, &mut editor, "graph-14");
    assert!(drawn(&ctx, "functions[0].actions[0].value[1]"));
    click(&ctx, &mut editor, "List");
    assert!(!editor.graph.active);
    assert!(drawn(&ctx, "variables[0].name"));
    assert!(!editor.dirty());
    assert!(editor.history.undo.is_empty());
    assert_eq!(compile(sample).unwrap(), draft(&editor).compile().unwrap());
}

#[test]
fn graph_fields_share_the_draft_save_and_undo_with_list() {
    let ctx = egui::Context::default();
    let source = r#"{"events":[{"on":"update","actions":[{"do":"move","by":[0,1,2]}]}]}"#;
    let mut editor = open_graph(&ctx, source);
    click(&ctx, &mut editor, "graph-1");
    type_into(&ctx, &mut editor, "events[0].actions[0].by[0]", "7");
    let edited = draft(&editor).to_json();
    assert!(edited.contains("[7, 1, 2]"), "{edited}");
    assert_eq!(
        compile(&edited).unwrap(),
        compile(&source.replace("[0,1,2]", "[7,1,2]")).unwrap()
    );
    click(&ctx, &mut editor, "List");
    assert_eq!(draft(&editor).to_json(), edited);
    frame(
        &ctx,
        &mut editor,
        vec![key(egui::Key::Z, egui::Modifiers::CTRL)],
    );
    assert!(!editor.dirty());
    frame(
        &ctx,
        &mut editor,
        vec![key(
            egui::Key::Z,
            egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
        )],
    );
    assert_eq!(draft(&editor).to_json(), edited);
    click(&ctx, &mut editor, "Graph");
    assert_eq!(
        click(&ctx, &mut editor, "save"),
        Some(Outcome::Save(edited))
    );
}

#[test]
fn clicking_another_box_commits_the_old_inspector_and_arrow_keys_follow_the_chain() {
    let ctx = egui::Context::default();
    let source = r#"{"events":[{"on":"start","actions":[{"do":"log","message":"first"},{"do":"wait","seconds":1}]}]}"#;
    let mut editor = open_graph(&ctx, source);
    click(&ctx, &mut editor, "graph-1");
    let id = control(&ctx, "events[0].actions[0].message");
    ctx.memory_mut(|memory| memory.request_focus(id));
    frame(&ctx, &mut editor, Vec::new());
    frame(
        &ctx,
        &mut editor,
        vec![
            key(egui::Key::A, egui::Modifiers::COMMAND),
            egui::Event::Text("edited".into()),
        ],
    );
    assert!(!editor.dirty());
    click(&ctx, &mut editor, "graph-2");
    assert!(draft(&editor).to_json().contains(r#""message": "edited""#));
    assert!(drawn(&ctx, "events[0].actions[1].seconds"));
    frame(&ctx, &mut editor, vec![press(egui::Key::ArrowUp)]);
    frame(&ctx, &mut editor, vec![]);
    assert!(drawn(&ctx, "events[0].actions[0].message"));
    assert_eq!(editor.history.undo.len(), 1);
}

const BRANCHES: &str = r#"{
  "functions": [{"name":"flash","inputs":[],"actions":[{"do":"log","message":"inside"}]}],
  "events": [{"on":"button_pressed","action":"press","actions":[
    {"do":"if","condition":true,"then":[
      {"do":"repeat","times":2,"actions":[{"do":"log","message":"body"}]},
      {"do":"wait","seconds":1}
    ]},
    {"do":"log","message":"after"}
  ]}]
}"#;

fn point(ctx: &egui::Context, key: &str) -> egui::Pos2 {
    ctx.read_response(control(ctx, key)).unwrap().rect.center()
}

fn button_at(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

fn drag_from(ctx: &egui::Context, editor: &mut Editor, control_name: &str, to: egui::Pos2) {
    // A short List opens a smaller dialog. Let Graph settle at its full height.
    frame(ctx, editor, vec![]);
    frame(ctx, editor, vec![]);
    let start = point(ctx, control_name);
    frame(ctx, editor, vec![egui::Event::PointerMoved(start)]);
    frame(ctx, editor, vec![button_at(start, true)]);
    frame(ctx, editor, vec![egui::Event::PointerMoved(to)]);
    frame(ctx, editor, vec![button_at(to, false)]);
    frame(ctx, editor, vec![]);
}

#[test]
fn dropped_outputs_insert_at_the_nested_slot_and_undo_as_one_edit() {
    for (pin, list, index) in [
        ("pin-0-Next", "/events/0/actions", 0),
        ("pin-1-Next", "/events/0/actions", 1),
        ("pin-1-Then", "/events/0/actions/0/then", 0),
        ("pin-1-Else", "/events/0/actions/0/else", 0),
        ("pin-2-Body", "/events/0/actions/0/then/0/actions", 0),
        ("pin-2-Next", "/events/0/actions/0/then", 1),
        ("pin-3-Next", "/events/0/actions/0/then/0/actions", 1),
        ("pin-6-Next", "/functions/0/actions", 0),
        ("pin-7-Next", "/functions/0/actions", 1),
    ] {
        let ctx = egui::Context::default();
        let mut editor = open_graph(&ctx, BRANCHES);
        let before = draft(&editor).to_json();
        let drop_at = egui::pos2(220.0, 140.0);
        drag_from(&ctx, &mut editor, pin, drop_at);
        assert!(egui::Popup::is_any_open(&ctx), "{pin}");
        assert!(!editor.dirty());
        click(&ctx, &mut editor, "graph+move");
        assert_eq!(editor.history.undo.len(), 1, "{pin}");
        frame(&ctx, &mut editor, vec![]);
        let center = point(&ctx, "graph-selected");
        assert!(
            center.distance(drop_at) < 1.0,
            "{pin}: {center:?} vs {drop_at:?}"
        );
        let edited = draft(&editor).to_json();
        let mut actual: serde_json::Value = serde_json::from_str(&edited).unwrap();
        let mut expected: serde_json::Value = serde_json::from_str(&before).unwrap();
        if expected.pointer(list).is_none() {
            assert_eq!(pin, "pin-1-Else");
            expected["events"][0]["actions"][0]["else"] = serde_json::json!([]);
        }
        let added = &mut actual.pointer_mut(list).unwrap()[index];
        assert!(added
            .as_object_mut()
            .unwrap()
            .remove("canvas_position")
            .is_some());
        expected
            .pointer_mut(list)
            .unwrap()
            .as_array_mut()
            .unwrap()
            .insert(index, serde_json::json!({"do":"move","by":[0,0,0]}));
        assert_eq!(actual, expected, "{pin}");
        assert_eq!(
            compile(&edited).unwrap(),
            compile(&expected.to_string()).unwrap()
        );
        let saved = VisualScript::parse(&edited).unwrap();
        assert_eq!(saved.to_json(), edited);
        frame(
            &ctx,
            &mut editor,
            vec![key(egui::Key::Z, egui::Modifiers::CTRL)],
        );
        assert_eq!(draft(&editor).to_json(), before, "{pin}");
        assert!(editor.history.undo.is_empty());
        frame(
            &ctx,
            &mut editor,
            vec![key(
                egui::Key::Z,
                egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
            )],
        );
        assert_eq!(draft(&editor).to_json(), edited, "{pin}");
    }
}

#[test]
fn cancelling_a_wire_or_dropping_outside_does_not_create_an_else() {
    let ctx = egui::Context::default();
    let mut editor = open_graph(&ctx, BRANCHES);
    let pin = "pin-1-Else";
    let start = point(&ctx, pin);
    let end = egui::pos2(220.0, 140.0);
    frame(
        &ctx,
        &mut editor,
        vec![egui::Event::PointerMoved(start), button_at(start, true)],
    );
    frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(end)]);
    assert_eq!(
        frame(&ctx, &mut editor, vec![press(egui::Key::Escape)]),
        None
    );
    frame(&ctx, &mut editor, vec![button_at(end, false)]);
    assert!(!egui::Popup::is_any_open(&ctx));
    for pos in [start, egui::pos2(3.0, 3.0)] {
        drag_from(&ctx, &mut editor, pin, pos);
        assert!(!egui::Popup::is_any_open(&ctx));
    }
    drag_from(&ctx, &mut editor, pin, end);
    assert!(egui::Popup::is_any_open(&ctx));
    assert_eq!(
        frame(&ctx, &mut editor, vec![press(egui::Key::Escape)]),
        None
    );
    frame(&ctx, &mut editor, vec![]);
    assert!(!egui::Popup::is_any_open(&ctx));
    assert!(!editor.dirty());
    assert!(editor.history.undo.is_empty());
}

#[test]
fn empty_loop_bodies_take_the_new_action_without_changing_the_outer_chain() {
    for fields in [
        r#""do":"repeat","times":2"#,
        r#""do":"while","condition":false"#,
        r#""do":"for_each_tagged","tag":"door""#,
    ] {
        let source =
            format!(r#"{{"events":[{{"on":"start","actions":[{{{fields},"actions":[]}}]}}]}}"#);
        let ctx = egui::Context::default();
        let mut editor = open_graph(&ctx, &source);
        drag_from(&ctx, &mut editor, "pin-1-Body", egui::pos2(680.0, 430.0));
        assert!(
            egui::Popup::is_any_open(&ctx),
            "{fields} at {:?}",
            point(&ctx, "pin-1-Body")
        );
        click(&ctx, &mut editor, "graph+move");
        let json: serde_json::Value = serde_json::from_str(&draft(&editor).to_json()).unwrap();
        let actions = json["events"][0]["actions"].as_array().unwrap();
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0]["actions"][0]["do"], "move");
        assert_eq!(editor.history.undo.len(), 1);
    }
}

fn rewire_once(source: &str, pin: &str, first: &str, expected: &str) {
    let ctx = egui::Context::default();
    let mut editor = open_graph(&ctx, source);
    let before = draft(&editor).to_json();
    frame(&ctx, &mut editor, vec![]);
    frame(&ctx, &mut editor, vec![]);
    let start = point(&ctx, pin);
    let end = point(&ctx, first);
    frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(start)]);
    frame(&ctx, &mut editor, vec![button_at(start, true)]);
    frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(end)]);
    assert_eq!(draft(&editor).to_json(), before);
    assert!(editor.history.undo.is_empty());
    frame(&ctx, &mut editor, vec![button_at(end, false)]);
    frame(&ctx, &mut editor, vec![]);
    let after = VisualScript::parse(expected).unwrap().to_json();
    assert_eq!(draft(&editor).to_json(), after, "{pin} to {first}");
    assert_eq!(
        draft(&editor).compile().unwrap(),
        compile(expected).unwrap()
    );
    assert_eq!(editor.history.undo.len(), 1);
    assert!(!egui::Popup::is_any_open(&ctx));

    click(&ctx, &mut editor, "List");
    frame(
        &ctx,
        &mut editor,
        vec![key(egui::Key::Z, egui::Modifiers::CTRL)],
    );
    assert_eq!(draft(&editor).to_json(), before);
    assert!(editor.history.undo.is_empty());
    assert_eq!(draft(&editor).compile().unwrap(), compile(source).unwrap());
    frame(
        &ctx,
        &mut editor,
        vec![key(
            egui::Key::Z,
            egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
        )],
    );
    assert_eq!(draft(&editor).to_json(), after);
    click(&ctx, &mut editor, "Graph");
    assert_eq!(click(&ctx, &mut editor, "save"), Some(Outcome::Save(after)));
}

#[test]
fn rewiring_a_later_suffix_before_the_old_successor_keeps_positions_and_order() {
    let source = r#"{"events":[{"on":"start","actions":[
        {"do":"log","message":"a"},
        {"do":"log","message":"b"},
        {"do":"log","message":"c","canvas_position":[268.5,240]},
        {"do":"log","message":"d"}
    ]}]}"#;
    let expected = r#"{"events":[{"on":"start","actions":[
        {"do":"log","message":"a"},
        {"do":"log","message":"c","canvas_position":[268.5,240]},
        {"do":"log","message":"d"},
        {"do":"log","message":"b"}
    ]}]}"#;
    rewire_once(source, "pin-1-Next", "graph-3", expected);
}

#[test]
fn rewiring_a_branch_moves_the_loop_with_its_body_and_the_following_wait() {
    let mut expected: serde_json::Value = serde_json::from_str(BRANCHES).unwrap();
    let branch = &mut expected["events"][0]["actions"][0];
    branch["else"] = branch["then"].take();
    branch["then"] = serde_json::json!([]);
    rewire_once(BRANCHES, "pin-1-Else", "graph-2", &expected.to_string());
}

#[test]
fn rewiring_between_function_and_event_preserves_the_previous_body() {
    let mut expected: serde_json::Value = serde_json::from_str(BRANCHES).unwrap();
    let first = expected["functions"][0]["actions"]
        .as_array_mut()
        .unwrap()
        .remove(0);
    expected["events"][0]["actions"][0]["then"][0]["actions"]
        .as_array_mut()
        .unwrap()
        .insert(0, first);
    rewire_once(BRANCHES, "pin-2-Body", "graph-7", &expected.to_string());
}

#[test]
fn rewiring_refuses_cycles_and_headers_without_mutating_the_draft_or_history() {
    for (pin, first, reason) in [
        ("pin-1-Else", "graph-1", Text::VisualScriptMoveIntoSelf),
        ("pin-3-Next", "graph-1", Text::VisualScriptMoveIntoSelf),
        // Wait is also part of the suffix starting at Repeat.
        ("pin-4-Next", "graph-2", Text::VisualScriptMoveIntoSelf),
        ("pin-7-Next", "graph-7", Text::VisualScriptMoveIntoSelf),
        ("pin-1-Then", "graph-0", Text::VisualScriptMoveActionOnly),
        ("pin-1-Then", "graph-6", Text::VisualScriptMoveActionOnly),
    ] {
        let ctx = egui::Context::default();
        let mut editor = open_graph(&ctx, BRANCHES);
        frame(&ctx, &mut editor, vec![]);
        frame(&ctx, &mut editor, vec![]);
        let before = draft(&editor).to_json();
        drag_from(&ctx, &mut editor, pin, point(&ctx, first));
        assert!(drawn(&ctx, reason.plain()), "{pin} to {first}");
        assert!(!egui::Popup::is_any_open(&ctx));
        assert_eq!(draft(&editor).to_json(), before);
        assert_eq!(
            draft(&editor).compile().unwrap(),
            compile(BRANCHES).unwrap()
        );
        assert!(editor.history.undo.is_empty());
    }
}

#[test]
fn reconnecting_the_existing_successor_is_a_no_op() {
    let ctx = egui::Context::default();
    let mut editor = open_graph(&ctx, BRANCHES);
    frame(&ctx, &mut editor, vec![]);
    frame(&ctx, &mut editor, vec![]);
    drag_from(&ctx, &mut editor, "pin-1-Then", point(&ctx, "graph-2"));
    assert!(!drawn(&ctx, Text::VisualScriptMoveIntoSelf.plain()));
    assert!(!editor.dirty());
    assert!(editor.history.undo.is_empty());
}

fn select_boxes(ctx: &egui::Context, editor: &mut Editor, boxes: &[usize]) {
    click(ctx, editor, &format!("graph-{}", boxes[0]));
    for index in &boxes[1..] {
        let pos = point(ctx, &format!("graph-{index}"));
        frame(ctx, editor, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            frame(
                ctx,
                editor,
                vec![
                    egui::Event::ModifiersChanged(egui::Modifiers::SHIFT),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::SHIFT,
                    },
                ],
            );
        }
    }
    frame(
        ctx,
        editor,
        vec![egui::Event::ModifiersChanged(egui::Modifiers::NONE)],
    );
}

fn check_deletion(source: &str, boxes: &[usize], expected: &str) {
    let ctx = egui::Context::default();
    let mut editor = open_graph(&ctx, source);
    let before = draft(&editor).to_json();
    let after = VisualScript::parse(expected).unwrap().to_json();
    select_boxes(&ctx, &mut editor, boxes);
    frame(&ctx, &mut editor, vec![press(egui::Key::Delete)]);
    frame(&ctx, &mut editor, vec![]);
    assert_eq!(draft(&editor).to_json(), after);
    assert_eq!(editor.history.undo.len(), 1);

    // A repeat must not delete the action now occupying the same index.
    frame(&ctx, &mut editor, vec![press(egui::Key::Delete)]);
    assert_eq!(draft(&editor).to_json(), after);
    click(&ctx, &mut editor, "List");
    frame(
        &ctx,
        &mut editor,
        vec![key(egui::Key::Z, egui::Modifiers::CTRL)],
    );
    assert_eq!(draft(&editor).to_json(), before);
    assert!(!editor.dirty());
    assert!(editor.history.undo.is_empty());
    frame(
        &ctx,
        &mut editor,
        vec![key(
            egui::Key::Z,
            egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
        )],
    );
    assert_eq!(
        draft(&editor).compile().unwrap(),
        compile(expected).unwrap()
    );
    assert_eq!(click(&ctx, &mut editor, "save"), Some(Outcome::Save(after)));
}

#[test]
fn delete_skips_headers_and_removes_a_selected_subtree_only_once() {
    // Select the child before its Repeat, a later outer sibling, the
    // function action, and both headers. Wait stays inside Then.
    let expected = r#"{
      "functions":[{"name":"flash","inputs":[],"actions":[]}],
      "events":[{"on":"button_pressed","action":"press","actions":[
        {"do":"if","condition":true,"then":[{"do":"wait","seconds":1}]}
      ]}]
    }"#;
    check_deletion(BRANCHES, &[3, 5, 2, 0, 7, 6], expected);
}

#[test]
fn delete_keeps_unselected_siblings_and_their_positions() {
    let source = r#"{"events":[{"on":"start","actions":[
        {"do":"log","message":"first"},
        {"do":"log","message":"keep","canvas_position":[256,160]},
        {"do":"log","message":"third"},
        {"do":"log","message":"last"}
    ]}]}"#;
    let expected = r#"{"events":[{"on":"start","actions":[
        {"do":"log","message":"keep","canvas_position":[256,160]},
        {"do":"log","message":"last"}
    ]}]}"#;
    check_deletion(source, &[3, 1], expected);
}

#[test]
fn delete_ignores_headers_and_the_add_action_menu() {
    let ctx = egui::Context::default();
    let mut editor = open_graph(&ctx, BRANCHES);
    select_boxes(&ctx, &mut editor, &[0, 6]);
    frame(&ctx, &mut editor, vec![press(egui::Key::Delete)]);
    assert!(!editor.dirty());
    click(&ctx, &mut editor, "graph-3");
    drag_from(&ctx, &mut editor, "pin-1-Else", egui::pos2(220.0, 140.0));
    assert!(egui::Popup::is_any_open(&ctx));
    frame(&ctx, &mut editor, vec![press(egui::Key::Delete)]);
    assert!(egui::Popup::is_any_open(&ctx));
    assert!(!editor.dirty());
    assert!(editor.history.undo.is_empty());
}

#[test]
fn delete_in_the_inspector_edits_text_instead_of_removing_the_box() {
    let ctx = egui::Context::default();
    let mut editor = open_graph(&ctx, BRANCHES);
    click(&ctx, &mut editor, "graph-3");
    let field = control(&ctx, "events[0].actions[0].then[0].actions[0].message");
    ctx.memory_mut(|m| m.request_focus(field));
    frame(&ctx, &mut editor, vec![]);
    for key in [egui::Key::Home, egui::Key::Delete, egui::Key::Enter] {
        frame(&ctx, &mut editor, vec![press(key)]);
    }
    frame(&ctx, &mut editor, vec![]);
    assert_eq!(
        draft(&editor).to_json(),
        VisualScript::parse(&BRANCHES.replace("body", "ody"))
            .unwrap()
            .to_json()
    );
    assert_eq!(editor.history.undo.len(), 1);
}

#[test]
fn dragging_selected_boxes_previews_before_one_undoable_layout_edit() {
    let ctx = egui::Context::default();
    let mut editor = open_graph(&ctx, BRANCHES);
    select_boxes(&ctx, &mut editor, &[0, 3, 6, 7]);
    let before = draft(&editor).to_json();
    let start = point(&ctx, "graph-3");
    let event = point(&ctx, "graph-0");
    let pin = point(&ctx, "pin-0-Next");
    let stationary = point(&ctx, "graph-1");
    let by = egui::vec2(24.0, 12.0);
    frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(start)]);
    frame(&ctx, &mut editor, vec![button_at(start, true)]);
    for offset in [by * 0.5, by] {
        frame(
            &ctx,
            &mut editor,
            vec![egui::Event::PointerMoved(start + offset)],
        );
        // After a pass, read_response sees the preceding widget bounds.
        // Hold the pointer down for another frame before sampling them.
        frame(&ctx, &mut editor, vec![]);
        assert!(point(&ctx, "graph-3").distance(start + offset) < 0.5);
        assert!(point(&ctx, "graph-0").distance(event + offset) < 0.5);
        assert!(point(&ctx, "pin-0-Next").distance(pin + offset) < 0.5);
        assert_eq!(point(&ctx, "graph-1"), stationary);
        assert!(!editor.dirty());
        assert!(editor.history.undo.is_empty());
    }
    frame(&ctx, &mut editor, vec![button_at(start + by, false)]);
    frame(&ctx, &mut editor, vec![]);
    assert_eq!(editor.history.undo.len(), 1);
    assert!(point(&ctx, "graph-3").distance(start + by) < 0.5);
    let after = draft(&editor).to_json();
    assert_eq!(VisualScript::parse(&after).unwrap(), *draft(&editor));
    assert_eq!(compile(&after).unwrap(), compile(BRANCHES).unwrap());

    // Stripping exactly the selected positions recovers every original list.
    let mut json: serde_json::Value = serde_json::from_str(&after).unwrap();
    for path in [
        "/events/0",
        "/events/0/actions/0/then/0/actions/0",
        "/functions/0",
        "/functions/0/actions/0",
    ] {
        assert!(json
            .pointer_mut(path)
            .unwrap()
            .as_object_mut()
            .unwrap()
            .remove("canvas_position")
            .is_some());
    }
    assert_eq!(
        json,
        serde_json::from_str::<serde_json::Value>(&before).unwrap()
    );
    click(&ctx, &mut editor, "List");
    frame(
        &ctx,
        &mut editor,
        vec![key(egui::Key::Z, egui::Modifiers::CTRL)],
    );
    assert_eq!(draft(&editor).to_json(), before);
    assert!(editor.history.undo.is_empty());
    frame(
        &ctx,
        &mut editor,
        vec![key(
            egui::Key::Z,
            egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
        )],
    );
    click(&ctx, &mut editor, "Graph");
    assert_eq!(click(&ctx, &mut editor, "save"), Some(Outcome::Save(after)));
}

#[test]
fn a_single_box_moves_from_its_saved_position_at_the_current_zoom() {
    let ctx = egui::Context::default();
    let source = r#"{"events":[{"on":"start","actions":[
        {"do":"log","message":"far","canvas_position":[960,80]}
    ]}]}"#;
    let mut editor = open_graph(&ctx, source);
    click(&ctx, &mut editor, "graph-1");
    let start = point(&ctx, "graph-1");
    let zoom = (start.x - point(&ctx, "graph-0").x) / 960.0;
    assert!(zoom < 1.0);
    let by = egui::vec2(-60.0, 15.0);
    drag_from(&ctx, &mut editor, "graph-1", start + by);
    let position = event_actions(&editor, 0)[0].position.unwrap();
    assert!(egui::Pos2::from(position).distance(egui::pos2(960.0, 80.0) + by / zoom) < 0.5);
    assert_eq!(draft(&editor).events[0].position, None);
    assert_eq!(editor.history.undo.len(), 1);
    assert_eq!(draft(&editor).compile().unwrap(), compile(source).unwrap());
}

#[test]
fn escape_and_returning_to_the_press_leave_automatic_layout_untouched() {
    let ctx = egui::Context::default();
    let mut editor = open_graph(&ctx, BRANCHES);
    select_boxes(&ctx, &mut editor, &[1, 2]);
    let start = point(&ctx, "graph-1");
    let end = start + egui::vec2(47.0, 25.0);
    for cancel in [true, false] {
        frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(start)]);
        frame(&ctx, &mut editor, vec![button_at(start, true)]);
        frame(&ctx, &mut editor, vec![egui::Event::PointerMoved(end)]);
        frame(&ctx, &mut editor, vec![]);
        assert!(point(&ctx, "graph-1").distance(end) < 0.5);
        let event = if cancel {
            press(egui::Key::Escape)
        } else {
            egui::Event::PointerMoved(start)
        };
        assert_eq!(frame(&ctx, &mut editor, vec![event]), None);
        frame(&ctx, &mut editor, vec![]);
        assert_eq!(point(&ctx, "graph-1"), start);
        frame(
            &ctx,
            &mut editor,
            vec![button_at(if cancel { end } else { start }, false)],
        );
        frame(&ctx, &mut editor, vec![]);
        assert!(!editor.dirty());
        assert!(editor.history.undo.is_empty());
        assert!(!editor.confirm);
    }
}
