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
