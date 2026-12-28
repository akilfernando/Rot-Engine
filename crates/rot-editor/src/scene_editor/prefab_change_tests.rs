//! Change Prefab on a copy of `examples/content/nested-prefabs`.
use super::*;
use crate::scene_editor::component_workspace::prefab_marks::tests::{
    child_named, index_of, sample_editor, LANTERN, STALL,
};
use crate::workspace::Action;
use rot_scene::component_scene::{Component, ComponentSession, ObjectNode};

const BRAZIER: &str = "prefab-nested-brazier";
const BLUE: &str = "prefab-nested-blue-stall";

fn put(editor: &mut ComponentWorkspace, object: ObjectNode) {
    let revision = editor.session.revision();
    editor.session.put_object(revision, object).unwrap();
    editor.refresh();
}

fn console(editor: &ComponentWorkspace) -> Vec<String> {
    let entries = editor.console.entries();
    entries.map(|entry| entry.summary().to_owned()).collect()
}

/// Lift the square Lantern's Flame, and join a chain to it.
fn hang_a_chain(editor: &mut ComponentWorkspace) -> String {
    let flame = child_named(editor, "square-lantern", "Flame");
    let mut object = editor.session.scene().objects[flame].clone();
    object.transform.translation[1] = 1.9;
    let id = object.id.clone();
    put(editor, object);
    let mut chain = editor.session.scene().objects[index_of(editor, "ground")].clone();
    chain.id = "chain".into();
    chain.name = "Chain".into();
    chain.components = serde_json::from_value(serde_json::json!([
        {"id": "chain-body", "enabled": true, "type": "rigid_body", "body_type": "dynamic",
         "mass": 1.0},
        {"id": "chain-joint", "enabled": true, "type": "joint", "connected_body": id}]))
    .unwrap();
    put(editor, chain);
    id
}

fn texts(
    ctx: &egui::Context,
    editor: &mut ComponentWorkspace,
    events: Vec<egui::Event>,
) -> Vec<String> {
    let mut output = ctx.run_ui(
        egui::RawInput {
            focused: true,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1600., 1400.),
            )),
            events,
            ..Default::default()
        },
        |ui| {
            editor.show_workspace(ui, false);
        },
    );
    output.textures_delta.clear();
    output
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Text(text) => Some(text.galley.job.text.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_lantern_becomes_a_brazier_after_the_losses_are_shown() {
    let (_folder, mut editor) = sample_editor();
    let flame = hang_a_chain(&mut editor);
    editor.select(Some("square-lantern".into()));
    let before = editor.session.scene().clone();
    let steps = editor.session.history_position().0;
    let ctx = egui::Context::default();
    crate::editor_theme::configure(&ctx);

    editor.begin_prefab_change(&["square-lantern".into()], BRAZIER);
    assert_eq!(editor.session.scene(), &before, "asks first");
    let lost = [
        "Flame · Position: this change is dropped.",
        "Chain · Joint Connected Body: emptied, its target goes.",
    ];
    texts(&ctx, &mut editor, vec![]);
    let shown = texts(&ctx, &mut editor, vec![]);
    for line in [
        "Change Prefab",
        "Lantern becomes Brazier.",
        lost[0],
        lost[1],
    ] {
        assert!(shown.iter().any(|text| text == line), "{line}: {shown:?}");
    }
    // Escape keeps everything as it is.
    texts(
        &ctx,
        &mut editor,
        crate::scene_editor::project_scenes::tests::key(egui::Key::Escape),
    );
    assert!(editor.prefab_change.is_none());
    assert_eq!(editor.session.scene(), &before);

    let planned = editor
        .plan_prefab_change(&["square-lantern"], BRAZIER)
        .unwrap();
    editor.commit_prefab_change(planned).unwrap();
    let said = console(&editor);
    for line in lost {
        assert!(said.iter().any(|text| text == line), "{line}: {said:?}");
    }
    assert_eq!(editor.session.history_position().0, steps + 1);
    assert_eq!(editor.session.history_label(true), Some("Change Prefab"));
    let scene = editor.session.scene();
    let root = &scene.objects[index_of(&editor, "square-lantern")];
    assert_eq!(root.name, "Lantern");
    assert_eq!(scene.prefabs["square-lantern"].asset, BRAZIER);
    assert!(scene.objects.iter().all(|object| object.id != flame));
    child_named(&editor, "square-lantern", "Bowl");

    // The saved scene opens as it was left.
    let after = editor.session.scene().clone();
    editor.session.save(&editor.path).unwrap();
    let opened = ComponentSession::open(&editor.path).unwrap();
    assert_eq!(opened.scene(), &after);
    editor.command(Action::Undo);
    assert_eq!(editor.session.scene(), &before);
    editor.command(Action::Redo);
    assert_eq!(editor.session.scene(), &after);
}

#[test]
fn two_stalls_become_the_variant_at_once_and_keep_their_changes() {
    let (_folder, mut editor) = sample_editor();
    let lantern = child_named(&editor, "east-stall", "Lantern");
    let lantern = editor.session.scene().objects[lantern].id.clone();
    let flame = child_named(&editor, &lantern, "Flame");
    let mut object = editor.session.scene().objects[flame].clone();
    object.transform.scale = [0.6, 0.6, 0.6];
    let flame = object.id.clone();
    put(&mut editor, object);
    let steps = editor.session.history_position().0;
    // Nothing is lost, so nothing is asked.
    editor.begin_prefab_change(&["east-stall".into(), "west-stall".into()], BLUE);
    assert!(editor.prefab_change.is_none());
    assert!(editor.prefab_feedback.is_none());
    assert_eq!(editor.session.history_position().0, steps + 1);
    let scene = editor.session.scene();
    assert_eq!(scene.prefabs["east-stall"].asset, BLUE);
    assert_eq!(scene.prefabs["west-stall"].asset, BLUE);
    assert_eq!(
        scene.objects[index_of(&editor, &flame)].transform.scale,
        [0.6, 0.6, 0.6]
    );
    // The awning now has the variant's colour.
    let tint = |root: &str| {
        let awning = child_named(&editor, root, "Awning");
        match editor.session.scene().objects[awning].components[0].kind {
            Component::MeshRenderer { tint, .. } => tint,
            _ => unreachable!(),
        }
    };
    assert_eq!(tint("east-stall"), tint("north-stall"));
}

#[test]
fn the_prefab_row_shows_for_instances_and_refuses_what_cannot_change() {
    let (_folder, mut editor) = sample_editor();
    let ctx = egui::Context::default();
    crate::editor_theme::configure(&ctx);
    let row = |editor: &mut ComponentWorkspace, ids: &[&str]| {
        editor.selection = ids.iter().map(|id| (*id).to_owned()).collect();
        editor.rebuild_draft();
        let mut drawn = None;
        let mut output = ctx.run_ui(Default::default(), |ui| {
            drawn = Some(editor.prefab_change_row(ui, false));
        });
        output.textures_delta.clear();
        drawn.unwrap()
    };
    let part = child_named(&editor, "square-lantern", "Flame");
    let part = editor.session.scene().objects[part].id.clone();
    assert!(row(&mut editor, &["square-lantern"]));
    assert!(row(&mut editor, &["square-lantern", "east-stall"]));
    assert!(!row(&mut editor, &["ground"]));
    assert!(!row(&mut editor, &["square-lantern", "ground"]));
    assert!(!row(&mut editor, &[&part]));

    // An object the outer prefab owns names the prefab to open.
    let inner = child_named(&editor, "east-stall", "Lantern");
    let inner = editor.session.scene().objects[inner].id.clone();
    let error = editor.plan_prefab_change(&[&inner], BRAZIER).err().unwrap();
    assert!(error
        .to_string()
        .ends_with("Lantern belongs to Market Stall. Open Market Stall to change its prefab."));

    // Inside the open Market Stall its Lantern can change, but not into a
    // prefab that holds a Market Stall.
    editor.open_prefab_stage(STALL).unwrap();
    assert!(row(&mut editor, &["stall-lantern"]));
    let error = editor
        .plan_prefab_change(&["stall-lantern"], BLUE)
        .err()
        .unwrap();
    assert!(error.to_string().contains("Blue Stall"), "{error}");
    let planned = editor
        .plan_prefab_change(&["stall-lantern"], BRAZIER)
        .unwrap();
    editor.commit_prefab_change(planned).unwrap();
    child_named(&editor, "stall-lantern", "Bowl");
    // The Blue Stall changes the Flame that goes, so saving is refused by
    // name and the draft stays open.
    let error = editor.save_prefab_stage().unwrap_err();
    assert!(error.to_string().contains("Blue Stall"), "{error}");
    editor.command(Action::Undo);
    child_named(&editor, "stall-lantern", "Flame");
    editor.leave_prefab_stage().unwrap();

    // The root of an open Prefab Variant keeps its base.
    editor.open_prefab_stage(BLUE).unwrap();
    let root = editor.session.prefab_root().unwrap().to_owned();
    assert!(!row(&mut editor, &[&root]));
    assert!(editor.plan_prefab_change(&[&root], LANTERN).is_err());
}
