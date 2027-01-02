use super::*;
use crate::scene_editor::play_checks::suite::tests::Project;
use rot_scene::component_scene::ComponentSession;
use std::{
    fs,
    time::{Duration, Instant},
};

fn rename_object(session: &mut ComponentSession, name: &str) {
    let mut object = session.scene().objects[0].clone();
    object.name = name.into();
    session.put_object(session.revision(), object).unwrap();
}

fn fixture(lua: Option<&str>) -> (Project, ComponentWorkspace, egui::Context, PathBuf) {
    let project = Project::new();
    project.scene("room", lua);
    project.check("room", 12, 12.);
    let path = project.root.join("room.scene.json");
    let mut session = ComponentSession::open(&path).unwrap();
    rename_object(&mut session, "Edited fixture object");
    session.save(&path).unwrap();
    let sidecar = check::sidecar_path(&path);
    let ctx = egui::Context::default();
    let mut editor = ComponentWorkspace::new(path, session);
    let deadline = Instant::now() + Duration::from_secs(5);
    while editor.assets_loading() {
        assert!(Instant::now() < deadline, "project assets did not load");
        editor.poll_runtime(&ctx);
        thread::sleep(Duration::from_millis(2));
    }
    (project, editor, ctx, sidecar)
}

fn finish(editor: &mut ComponentWorkspace) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while editor.play_checks.active.is_some() {
        assert!(
            Instant::now() < deadline,
            "Play Check worker did not finish"
        );
        editor.play_checks.poll();
        thread::sleep(Duration::from_millis(2));
    }
}

fn inspect(editor: &mut ComponentWorkspace, id: u64) -> Value {
    editor
        .component_play_check_command(
            "token",
            "play_check_inspect",
            &json!({"operation_id":id.to_string()}),
        )
        .unwrap()
}

#[test]
fn play_check_refresh_prepares_passively_and_publishes_only_the_new_identity() {
    let (project, mut editor, ctx, sidecar) = fixture(None);
    let current = project.root.join("room.scene.json");
    let scene_bytes = fs::read(&current).unwrap();
    let mut baseline = fs::read(&sidecar).unwrap();
    baseline.push(b'\n');
    fs::write(&sidecar, &baseline).unwrap();
    let lock = project.root.join(".room.scene.json.rot-lock");
    fs::remove_file(&lock).unwrap();
    let before_review = project.files();

    let id = editor.start_play_check_refresh(&ctx).unwrap();
    assert!(matches!(
        editor.play_check_refresh_status(id),
        Some(RefreshStatus::Preparing)
    ));
    finish(&mut editor);
    assert_eq!(project.files(), before_review);
    assert!(!lock.exists());
    let receipt = inspect(&mut editor, id);
    assert_eq!(receipt["state"], "awaiting_review");
    assert_eq!(receipt["case_name"], "room check");
    assert_eq!(receipt["changed"], json!(["scene/source"]));
    assert!(editor.start_play_check_refresh(&ctx).is_err());
    editor.dismiss_play_check_refresh(id, "Creator dismissed the request.");
    assert_eq!(inspect(&mut editor, id)["state"], "dismissed");
    assert_eq!(project.files(), before_review);

    let id = editor.start_play_check_refresh(&ctx).unwrap();
    finish(&mut editor);
    assert!(matches!(
        editor.play_check_refresh_status(id),
        Some(RefreshStatus::Ready {
            name: "room check",
            changed: ["scene/source"]
        })
    ));
    editor.approve_play_check_refresh(id, &ctx).unwrap();
    assert!(matches!(
        editor.play_check_refresh_status(id),
        Some(RefreshStatus::Publishing)
    ));
    finish(&mut editor);
    let receipt = inspect(&mut editor, id);
    assert_eq!(receipt["operation_id"], id.to_string());
    assert_eq!(receipt["state"], "complete", "{receipt}");
    let mut expected = PlayCheck::decode(&baseline).unwrap();
    expected.identity = serde_json::from_value(receipt["identity"].clone()).unwrap();
    assert_eq!(fs::read(&sidecar).unwrap(), expected.encode().unwrap());
    assert_eq!(fs::read(&current).unwrap(), scene_bytes);
    assert_eq!(
        expected.identity.scene_sha256,
        editor
            .play_check_workspace()
            .0
            .saved_pin()
            .unwrap()
            .sha256()
    );

    let run = editor.check_snapshot(true).unwrap();
    let Completion::Ran(report) = execute(run, Work::Run, Arc::default()).unwrap() else {
        panic!("the refreshed check should run");
    };
    assert_eq!(report.status, check::Status::Passed);
    assert_eq!(report.completed_tick, 12);

    let after_publication = project.files();
    let current_id = editor.start_play_check_refresh(&ctx).unwrap();
    finish(&mut editor);
    let current = inspect(&mut editor, current_id);
    assert_eq!(current["state"], "complete");
    assert_eq!(current["changed"], json!([]));
    assert_eq!(project.files(), after_publication);
}

#[test]
fn play_check_refresh_rejects_conflicts_without_publishing() {
    let (project, mut editor, ctx, sidecar) =
        fixture(Some("return {on_update = function(o) return o end}"));
    let original = fs::read(&sidecar).unwrap();
    let id = editor.start_play_check_refresh(&ctx).unwrap();
    finish(&mut editor);
    let mut external_bytes = original.clone();
    external_bytes.push(b'\n');
    fs::write(&sidecar, &external_bytes).unwrap();
    editor.approve_play_check_refresh(id, &ctx).unwrap();
    finish(&mut editor);
    let receipt = inspect(&mut editor, id);
    assert_eq!(receipt["state"], "failed");
    assert!(receipt["diagnostic"]
        .as_str()
        .unwrap()
        .contains("changed externally"));
    assert_eq!(fs::read(&sidecar).unwrap(), external_bytes);

    let id = editor.start_play_check_refresh(&ctx).unwrap();
    finish(&mut editor);
    fs::write(
        project.root.join("Assets/room.lua"),
        "return {on_update = function(o) return o end} -- changed",
    )
    .unwrap();
    editor.approve_play_check_refresh(id, &ctx).unwrap();
    finish(&mut editor);
    assert_eq!(inspect(&mut editor, id)["state"], "failed");
    assert_eq!(fs::read(&sidecar).unwrap(), external_bytes);
}

#[test]
fn play_check_refresh_rejects_dirty_drafts_scenes_and_room_load_checks() {
    let (project, mut editor, ctx, sidecar) = fixture(None);
    let original = fs::read(&sidecar).unwrap();
    let mut case = PlayCheck::decode(&original).unwrap();
    editor.play_checks.baseline = Some(original.clone());
    editor.play_checks.draft = Some(case.clone());
    editor.play_checks.draft.as_mut().unwrap().name = "Edited locally".into();
    assert!(editor
        .start_play_check_refresh(&ctx)
        .unwrap_err()
        .contains("edited Play Check"));
    assert_eq!(fs::read(&sidecar).unwrap(), original);
    editor.play_checks.draft = None;

    case.scene_load = Some(check::ExpectedSceneLoad {
        file: "next.scene.json".into(),
        scene_id: "next".into(),
        identity: case.identity.clone(),
        build_scenes_sha256: "a".repeat(64),
    });
    let routed = case.encode().unwrap();
    fs::write(&sidecar, &routed).unwrap();
    let id = editor.start_play_check_refresh(&ctx).unwrap();
    finish(&mut editor);
    let receipt = inspect(&mut editor, id);
    assert_eq!(receipt["state"], "failed");
    assert!(receipt["diagnostic"]
        .as_str()
        .unwrap()
        .contains("room-load"));
    assert_eq!(fs::read(&sidecar).unwrap(), routed);

    let current = project.root.join("room.scene.json");
    let mut unsaved = ComponentSession::open(&current).unwrap();
    rename_object(&mut unsaved, "Unsaved name");
    let mut dirty = ComponentWorkspace::new(current, unsaved);
    assert!(dirty
        .start_play_check_refresh(&ctx)
        .unwrap_err()
        .contains("Save the scene"));
}

#[test]
fn play_check_refresh_dismisses_preparation_and_refuses_an_externally_changed_scene() {
    let (project, mut editor, ctx, sidecar) = fixture(None);
    let original = fs::read(&sidecar).unwrap();
    let snapshot = editor.check_snapshot(true).unwrap();
    let path = snapshot.path.clone();
    let late_result = execute(snapshot, Work::PrepareRefresh, Arc::default()).unwrap();
    assert!(matches!(late_result, Completion::RefreshPrepared(_)));
    let (sender, receiver) = mpsc::sync_channel(1);
    let cancel = Arc::new(AtomicBool::new(false));
    let cancelled = 1;
    editor.play_checks.next = cancelled;
    editor.play_checks.active = Some(Job {
        id: cancelled,
        kind: "refresh",
        state: "preparing",
        dismissed: false,
        trial: false,
        path,
        cancel: cancel.clone(),
        receiver,
    });
    editor.dismiss_play_check_refresh(cancelled, "Your app disconnected.");
    assert!(cancel.load(Ordering::Acquire));
    assert!(editor.play_check_refresh_status(cancelled).is_none());
    assert_eq!(inspect(&mut editor, cancelled)["state"], "dismissed");
    assert!(editor
        .start_play_check_refresh(&ctx)
        .unwrap_err()
        .contains("Finish the current Play Check"));
    sender.send(Ok(late_result)).unwrap();
    finish(&mut editor);
    assert!(editor.play_check_refresh_status(cancelled).is_none());

    let id = editor.start_play_check_refresh(&ctx).unwrap();
    finish(&mut editor);
    assert!(matches!(
        editor.play_check_refresh_status(id),
        Some(RefreshStatus::Ready { .. })
    ));
    let path = project.root.join("room.scene.json");
    let mut outside = ComponentSession::open(&path).unwrap();
    rename_object(&mut outside, "Changed after review");
    outside.save(&path).unwrap();
    editor.approve_play_check_refresh(id, &ctx).unwrap();
    finish(&mut editor);
    let receipt = inspect(&mut editor, id);
    assert_eq!(receipt["state"], "failed");
    assert_eq!(receipt["report"]["status"], "stale");
    assert_eq!(inspect(&mut editor, cancelled)["state"], "dismissed");
    assert_eq!(fs::read(&sidecar).unwrap(), original);
}
