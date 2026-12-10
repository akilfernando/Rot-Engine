use super::*;
use crate::workspace::Action;
use rot_scene::component_scene::{ComponentInstance, ComponentScene, ComponentSession};
use rot_scene::timeline::{TimelineKey, TimelineTrack};
use rot_scene::{Scene, Session, Transform};

fn call(editor: &mut ComponentWorkspace, op: &str, args: Value) -> Value {
    editor.ai_command("session", op, &args)
}

fn guarded(mut args: Value, guards: &Value) -> Value {
    args["expected_session_token"] = guards["session_token"].clone();
    args["expected_revision"] = guards["revision"].clone();
    args
}

fn timeline_of<'a>(editor: &'a ComponentWorkspace, owner: &str) -> (String, &'a Timeline) {
    editor
        .session
        .scene()
        .objects
        .iter()
        .find(|object| object.id == owner)
        .unwrap()
        .components
        .iter()
        .find_map(|part| match &part.kind {
            Component::Timeline(timeline) => Some((part.id.clone(), timeline)),
            _ => None,
        })
        .unwrap()
}

/// The demo scene with a Timeline on its first object that raises the
/// second object, opened from a project in `dir`.
fn lift_project(dir: &std::path::Path) -> (ComponentWorkspace, String) {
    std::fs::create_dir(dir.join("Assets")).unwrap();
    let path = dir.join("scene.scene.json");
    let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    let director = scene.objects[0].id.clone();
    let target = scene.objects[1].id.clone();
    let start = scene.objects[1].transform.clone();
    let mut up = start.clone();
    up.translation[1] += 3.0;
    scene.objects[0].components.push(ComponentInstance {
        id: "director-timeline".into(),
        enabled: true,
        kind: Component::Timeline(Timeline {
            duration: 2.0,
            tracks: vec![TimelineTrack {
                target,
                keys: vec![TimelineKey::at(0.0, &start), TimelineKey::at(2.0, &up)],
            }],
            ..Timeline::default()
        }),
    });
    scene.save_new(&path).unwrap();
    let editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    (editor, director)
}

#[test]
fn save_as_timeline_file_is_one_undo_step_and_undo_removes_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let (mut editor, director) = lift_project(dir.path());
    let before = editor.session.scene().clone();
    let (component, inline) = timeline_of(&editor, &director);
    let inline = inline.clone();
    let history = editor.session.history_position();

    let source = editor.save_timeline_as_file(&director, &component).unwrap();
    assert!(source.starts_with("Assets/") && source.ends_with(".timeline.json"));
    assert!(dir.path().join(&source).is_file());
    assert!(dir.path().join(format!("{source}.rotmeta")).is_file());
    assert_eq!(
        editor.session.history_position().0,
        history.0 + 1,
        "the file and the switch are one step"
    );
    let (_, saved) = timeline_of(&editor, &director);
    assert!(!saved.sequence.is_empty() && !saved.has_own_lists());
    assert_eq!(saved.bindings.len(), 1);
    // The Timeline plays as it did.
    let resolved = resolve_timeline(
        saved,
        &editor.timeline_sequences,
        &editor.session.scene().objects,
        &director,
    );
    assert!(resolved.warnings.is_empty(), "{:?}", resolved.warnings);
    assert_eq!(resolved.timeline, inline);
    // A second save of a file-backed Timeline is refused.
    assert!(editor.save_timeline_as_file(&director, &component).is_err());

    editor.command(Action::Undo);
    assert_eq!(editor.session.scene(), &before, "Undo restores the scene");
    assert!(!dir.path().join(&source).exists(), "and removes the file");
    assert!(!dir.path().join(format!("{source}.rotmeta")).exists());
    assert!(editor.timeline_files.is_empty());
    editor.command(Action::Redo);
    assert!(dir.path().join(&source).is_file(), "Redo writes it again");
    let (_, again) = timeline_of(&editor, &director);
    assert!(editor.timeline_files.contains_key(&again.sequence));
}

#[test]
fn binding_a_slot_through_scene_components_edit_is_one_undo_step() {
    let dir = tempfile::tempdir().unwrap();
    let (mut editor, director) = lift_project(dir.path());
    let (component, _) = timeline_of(&editor, &director);
    editor.save_timeline_as_file(&director, &component).unwrap();
    let (_, saved) = timeline_of(&editor, &director);
    let saved = saved.clone();
    let slot = saved.bindings.keys().next().unwrap().clone();
    let other = editor.session.scene().objects[2].id.clone();
    let history = editor.session.history_position();
    let guards = call(&mut editor, INSPECT, json!({}))["result"]["guards"].clone();
    let mut wire = serde_json::to_value(ComponentInstance {
        id: component.clone(),
        enabled: true,
        kind: Component::Timeline(saved.clone()),
    })
    .unwrap();
    wire["bindings"][&slot] = json!(other);
    let edited = call(
        &mut editor,
        "scene_components_edit",
        guarded(
            json!({"edits": [{"operation": "replace", "object_id": director, "component": wire}]}),
            &guards,
        ),
    );
    assert_eq!(edited["ok"], true, "{edited}");
    assert_eq!(editor.session.history_position().0, history.0 + 1);
    let (_, bound) = timeline_of(&editor, &director);
    assert_eq!(bound.bindings[&slot], other);
    let resolved = resolve_timeline(
        bound,
        &editor.timeline_sequences,
        &editor.session.scene().objects,
        &director,
    );
    assert_eq!(resolved.timeline.tracks[0].target, other);
    editor.command(Action::Undo);
    let (_, restored) = timeline_of(&editor, &director);
    assert_eq!(restored, &saved, "one Undo restores the binding");

    // A binding to a missing object is refused.
    let guards = call(&mut editor, INSPECT, json!({}))["result"]["guards"].clone();
    wire["bindings"][&slot] = json!("nowhere");
    let refused = call(
        &mut editor,
        "scene_components_edit",
        guarded(
            json!({"edits": [{"operation": "replace", "object_id": director, "component": wire}]}),
            &guards,
        ),
    );
    assert_eq!(refused["ok"], false, "{refused}");
}

#[test]
fn stopped_preview_poses_equal_play_poses_for_a_timeline_file() {
    use rot_scene::timeline_preview::TimelinePreview;
    let dir = tempfile::tempdir().unwrap();
    let (mut editor, director) = lift_project(dir.path());
    let (component, _) = timeline_of(&editor, &director);
    editor.save_timeline_as_file(&director, &component).unwrap();
    let scene = editor.session.scene().clone();
    let (_, timeline) = timeline_of(&editor, &director);
    let target = timeline.bindings.values().next().unwrap().clone();
    // The preview resolves the file as the Timeline pane and the
    // Inspector do; Play gets the file baked into its scene.
    let shown = resolve_timeline(
        timeline,
        &editor.timeline_sequences,
        &scene.objects,
        &director,
    );
    let tick = rot_behavior::DEFAULT_FIXED_TICK.as_secs_f64();
    let mut preview = TimelinePreview::new(&scene, &shown.timeline, tick).unwrap();
    let mut baked = scene.clone();
    baked.timeline_sequences = editor.timeline_sequences.clone();
    let mut engine = rot_behavior::Engine::new(rot_behavior::Limits {
        fixed_dt: tick,
        ..Default::default()
    })
    .unwrap();
    let mut runtime = engine.reset_component(&baked, 0).unwrap();
    let height = |frame: &rot_scene::SceneDrawFrame| {
        let row = frame
            .scene()
            .objects
            .iter()
            .position(|object| object.id == target)?;
        Some(frame.hierarchy()?.matrices()[row].w_axis.y)
    };
    let mut moved = false;
    for index in 0..=150 {
        engine.step(&mut runtime).unwrap();
        if index % 25 != 0 {
            continue;
        }
        let time = f64::from(index) * tick;
        let evaluated = preview.sample(time).unwrap();
        let (shown, played) = (height(&evaluated.frame), height(runtime.draw_frame()));
        assert!(shown.is_some());
        assert_eq!(shown, played, "at {time} s");
        moved |= index > 0 && shown != height(&preview.sample(0.0).unwrap().frame);
    }
    assert!(moved, "the bound object moves");
    let _ = Transform::default();
}

#[test]
fn an_ai_app_inspects_creates_and_edits_a_timeline_file_with_a_digest_guard() {
    let dir = tempfile::tempdir().unwrap();
    let (mut editor, _) = lift_project(dir.path());
    let listed = call(&mut editor, INSPECT, json!({}));
    assert_eq!(listed["ok"], true, "{listed}");
    assert_eq!(listed["result"]["timelines"], json!([]));
    let guards = listed["result"]["guards"].clone();
    let content = json!({"duration": 2.0, "tracks": [{"target": "Door",
        "keys": [
            {"time": 0.0, "translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0],
             "scale": [1.0, 1.0, 1.0]},
            {"time": 1.0, "translation": [0.0, 2.0, 0.0], "rotation": [0.0, 0.0, 0.0],
             "scale": [1.0, 1.0, 1.0]}]}]});
    let created = call(
        &mut editor,
        CREATE,
        guarded(
            json!({"name": "Gate", "folder": "Assets/Seq", "timeline": content}),
            &guards,
        ),
    );
    assert_eq!(created["ok"], true, "{created}");
    assert_eq!(created["result"]["path"], "Assets/Seq/Gate.timeline.json");
    assert_eq!(created["result"]["slots"], json!(["Door"]));
    let id = created["result"]["timeline_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let bad = call(
        &mut editor,
        CREATE,
        guarded(json!({"name": "Bad", "timeline": {"speed": 2.0}}), &guards),
    );
    assert_eq!(bad["error"]["code"], "invalid_arguments", "{bad}");

    let read = call(&mut editor, INSPECT, json!({"timeline_id": id}));
    assert_eq!(read["result"]["timeline"], content);
    assert_eq!(read["result"]["slots"], json!(["Door"]));
    let digest = read["result"]["digest"].clone();
    let mut higher = content.clone();
    higher["tracks"][0]["keys"][1]["translation"][1] = json!(4.0);
    let edit =
        |digest: &Value| json!({"timeline_id": id, "expected_digest": digest, "timeline": higher});
    let edited = call(&mut editor, EDIT, guarded(edit(&digest), &guards));
    assert_eq!(edited["ok"], true, "{edited}");
    let on_disk = std::fs::read(dir.path().join("Assets/Seq/Gate.timeline.json")).unwrap();
    assert_eq!(
        TimelineSequence::read_json(&on_disk).unwrap().tracks[0].keys[1].translation[1],
        4.0
    );
    // The old digest is stale now.
    let guards = call(&mut editor, INSPECT, json!({}))["result"]["guards"].clone();
    let stale = call(&mut editor, EDIT, guarded(edit(&digest), &guards));
    assert_eq!(stale["error"]["code"], "stale_timeline", "{stale}");
    // Undo restores the file.
    editor.command(Action::Undo);
    let restored = std::fs::read(dir.path().join("Assets/Seq/Gate.timeline.json")).unwrap();
    assert_eq!(
        TimelineSequence::read_json(&restored).unwrap().tracks[0].keys[1].translation[1],
        2.0
    );
}
