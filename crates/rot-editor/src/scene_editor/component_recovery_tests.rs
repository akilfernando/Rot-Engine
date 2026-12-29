//! Crash recovery through the editor's own restore path. Each "crash" stops
//! the window's recovery worker without retiring its slot, as a process exit
//! would. Everything lives in a temporary project and recovery store.
use super::*;
use crate::recovery::Store;
use crate::recovery_ui::RecoveryUi;
use crate::scene_editor::{Host, SceneEditor};
use rot_scene::component_scene::ComponentScene;
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

struct Fixture {
    folder: tempfile::TempDir,
    project: PathBuf,
    scene: PathBuf,
    store: Store,
}

impl Fixture {
    fn new() -> Self {
        let temporary_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
        fs::create_dir_all(&temporary_root).unwrap();
        let folder = tempfile::Builder::new()
            .prefix("recovery-flow-")
            .tempdir_in(temporary_root.canonicalize().unwrap())
            .unwrap();
        let project = folder.path().join("Project");
        fs::create_dir(&project).unwrap();
        let scene = project.join("Workshop.scene.json");
        ComponentScene::from_legacy(&rot_scene::Session::new(rot_scene::Scene::demo()).unwrap())
            .unwrap()
            .save_new(&scene)
            .unwrap();
        let store = Store::open(folder.path().join("recovery")).unwrap();
        Self {
            folder,
            project,
            scene,
            store,
        }
    }

    fn window(&self, path: &Path) -> Host {
        let mut editor = SceneEditor::with_component_for_test(
            path.into(),
            ComponentSession::open(path).unwrap(),
        );
        editor.recovery = RecoveryUi::at(self.store.clone());
        Host {
            editor,
            input: Default::default(),
            #[cfg(any(unix, windows))]
            bridge: None,
        }
    }
}

/// Slots on disk, including ones an open window holds (Recovery lists only
/// slots no window holds).
fn slots(fixture: &Fixture) -> usize {
    fs::read_dir(fixture.folder.path().join("recovery"))
        .unwrap()
        .filter(|entry| {
            entry
                .as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with("window-")
        })
        .count()
}

fn project_entries(root: &Path) -> Vec<std::ffi::OsString> {
    let mut files: Vec<_> = fs::read_dir(root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .filter(|name| name != ".rot-assets.lock" && !name.to_string_lossy().ends_with(".rot-lock"))
        .collect();
    files.sort();
    files
}

fn workspace(host: &mut Host) -> &mut ComponentWorkspace {
    host.editor.component.as_mut().unwrap()
}

/// Commit one rename, then write the window's checkpoint as maintenance would.
fn commit_and_checkpoint(host: &mut Host, ctx: &egui::Context, name: &str) {
    let component = workspace(host);
    let mut object = component.session.scene().objects[0].clone();
    object.name = name.into();
    let revision = component.session.revision();
    component.session.put_object(revision, object).unwrap();
    let (revision, saved, dirty, drafts) = component.recovery_status(ctx);
    let capture = component.recovery_capture(ctx).unwrap();
    let recovery = &mut host.editor.recovery;
    recovery.observe_component(revision, saved, dirty, drafts, Instant::now());
    recovery.dispatch(capture).unwrap();
    recovery.wait_idle();
    assert!(recovery.warning.is_empty(), "{}", recovery.warning);
}

fn crash(mut host: Host) {
    host.editor.recovery.disconnect_wait();
    drop(host);
}

fn restore(host: &mut Host, ctx: &egui::Context, id: &str, sibling: &Path) {
    // Keep the current window's worker active so its retirement requires an
    // acknowledgement after the recovered scene has been published.
    let checkpoint = workspace(host).recovery_capture(ctx).unwrap();
    host.editor.recovery.dispatch(checkpoint).unwrap();
    host.editor.recovery.wait_idle();
    host.editor
        .recover_component_checkpoint(id.into(), false, ctx)
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while host.editor.component_recovery_worker.is_some() {
        host.editor.finish_recovered_component();
        assert!(Instant::now() < deadline, "restore did not publish");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(host.editor.recovery_transition.is_some());
    assert!(sibling.is_file());
    #[cfg(windows)]
    {
        let root = sibling.parent().unwrap();
        assert!(fs::OpenOptions::new().write(true).open(sibling).is_err());
        assert!(fs::rename(sibling, root.join("Moved scene")).is_err());
        assert!(fs::rename(root, root.with_file_name("Moved Project")).is_err());
    }
    while host.editor.recovery_transition.is_some() {
        host.input.observe(&egui::RawInput::default(), ctx);
        host.logic_tick(ctx);
        assert!(Instant::now() < deadline, "restore did not finish");
        std::thread::sleep(Duration::from_millis(1));
    }
    // The adopted clean document may request retirement on the same worker.
    host.editor.recovery.wait_idle();
    assert!(
        host.editor.recovery.warning.is_empty(),
        "{}",
        host.editor.recovery.warning
    );
}

// Unique risk: a crash after a committed edit must come back as a separate
// scene without touching the original file; the slot stays through a second
// crash until the creator accepts it; a failed publication keeps it too.
#[test]
fn committed_edit_recovers_as_a_sibling_and_the_slot_waits_for_accept() {
    let fixture = Fixture::new();
    let ctx = egui::Context::default();
    let original = fs::read(&fixture.scene).unwrap();
    let mut first = fixture.window(&fixture.scene);
    commit_and_checkpoint(&mut first, &ctx, "Committed before the crash");
    crash(first);
    assert_eq!(fs::read(&fixture.scene).unwrap(), original);
    let candidates = fixture.store.scan().unwrap();
    assert_eq!(candidates.len(), 1);
    let slot = candidates[0].id.clone();
    assert!(candidates[0].published.is_none() && candidates[0].field.is_none());

    // Failed publication: the project folder refuses the new file.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let writable = fs::metadata(&fixture.project).unwrap().permissions();
        fs::set_permissions(&fixture.project, fs::Permissions::from_mode(0o555)).unwrap();
        let refused = SceneEditor::prepare_recovered_component(&fixture.store, &slot);
        fs::set_permissions(&fixture.project, writable).unwrap();
        assert!(refused.is_err(), "a read-only project refuses the sibling");
        let candidates = fixture.store.scan().unwrap();
        assert_eq!(
            candidates.len(),
            1,
            "the slot survives a failed publication"
        );
        assert!(candidates[0].published.is_none());
        assert_eq!(fs::read(&fixture.scene).unwrap(), original);
    }

    let occupied = fixture.project.join("Workshop Recovered.scene.json");
    fs::write(&occupied, b"another recovered scene").unwrap();
    let before = project_entries(&fixture.project);
    let (send, receive) = std::sync::mpsc::sync_channel(1);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let prepared = SceneEditor::prepare_recovered_component(&fixture.store, &slot);
            assert!(prepared.is_ok());
            assert!(send.send(prepared).is_ok());
        });
    });
    let sibling = fixture.project.join("Workshop Recovered 2.scene.json");
    assert!(
        !sibling.exists(),
        "a worker only stages the recovered scene"
    );
    assert_eq!(project_entries(&fixture.project).len(), before.len() + 1);
    drop(receive);
    assert_eq!(project_entries(&fixture.project), before);
    assert_eq!(fs::read(&occupied).unwrap(), b"another recovered scene");
    assert_eq!(fs::read(&fixture.scene).unwrap(), original);
    assert!(fixture.store.scan().unwrap()[0].published.is_none());

    let mut second = fixture.window(&fixture.scene);
    restore(&mut second, &ctx, &slot, &sibling);
    {
        let component = workspace(&mut second);
        assert_eq!(component.path, sibling);
        assert_eq!(
            component.session.scene().objects[0].name,
            "Committed before the crash"
        );
        assert!(!component.session.is_dirty());
    }
    let recovered = ComponentSession::open(&sibling).unwrap();
    assert_ne!(
        recovered.scene().id,
        ComponentSession::open(&fixture.scene).unwrap().scene().id,
        "the sibling is a separate scene"
    );
    assert_eq!(fs::read(&fixture.scene).unwrap(), original);
    assert_eq!(fs::read(&occupied).unwrap(), b"another recovered scene");
    let mut expected = before;
    expected.push(sibling.file_name().unwrap().to_owned());
    expected.sort();
    assert_eq!(project_entries(&fixture.project), expected);
    let moved = fixture.project.join("Movable recovered scene");
    fs::rename(&sibling, &moved).unwrap();
    fs::rename(&moved, &sibling).unwrap();
    assert!(
        second.editor.recovery.open,
        "Recovery reopens to offer Accept"
    );
    let listed = fixture.store.scan().unwrap();
    assert_eq!(listed.len(), 1, "publication does not retire the slot");
    assert_eq!(
        listed[0].published.as_ref().unwrap().scene.as_ref(),
        Some(&sibling)
    );

    // Edit the recovered scene, then crash again.
    second.editor.recovery.open = false;
    commit_and_checkpoint(&mut second, &ctx, "Edited after recovery");
    crash(second);
    let listed = fixture.store.scan().unwrap();
    assert_eq!(listed.len(), 2, "the original slot survives a second crash");
    let later = listed
        .iter()
        .find(|candidate| candidate.id != slot)
        .unwrap();
    assert_eq!(later.origin.as_ref(), Some(&sibling));
    assert!(later.published.is_none());

    // Reopening in a fresh window lists both until the creator acts.
    let third = fixture.window(&fixture.scene);
    assert_eq!(third.editor.recovery.candidates.len(), 2);
    fixture.store.discard(&slot).unwrap(); // Accept.
    let listed = fixture.store.scan().unwrap();
    assert_eq!(listed.len(), 1);
    assert_ne!(listed[0].id, slot);
    fixture.store.discard(&listed[0].id).unwrap(); // Discard.
    assert!(fixture.store.scan().unwrap().is_empty());
    assert_eq!(fs::read(&fixture.scene).unwrap(), original);
    assert!(sibling.is_file(), "accepting keeps the recovered scene");
    drop(third);
    drop(fixture.folder);
}

/// One Recovery frame, as the window draws it, with `events`; returns the
/// accessibility tree.
fn recovery_frame(
    host: &mut Host,
    ctx: &egui::Context,
    events: Vec<egui::Event>,
) -> egui::accesskit::TreeUpdate {
    let mut output = ctx.run_ui(
        egui::RawInput {
            focused: true,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            events,
            ..Default::default()
        },
        |ui| host.editor.recovery_frame(ui.ctx()),
    );
    output.textures_delta.clear();
    output.platform_output.accesskit_update.unwrap()
}

// The dry run of 2026-12-04: after Discard on the only recovery copy the
// dialog stayed open over the editor. It closes once nothing is left
// (P5B-125).
#[test]
fn discarding_the_last_recovery_copy_closes_the_dialog() {
    use egui::accesskit::{Action, ActionRequest, Role, TreeId};
    let fixture = Fixture::new();
    let ctx = egui::Context::default();
    crate::editor_theme::configure(&ctx);
    ctx.enable_accesskit();
    let mut first = fixture.window(&fixture.scene);
    commit_and_checkpoint(&mut first, &ctx, "Committed before the crash");
    crash(first);

    let mut second = fixture.window(&fixture.scene);
    assert_eq!(second.editor.recovery.candidates.len(), 1);
    second.editor.recovery.show_picker();
    // A new window is sized on its first frame and drawn on the next.
    recovery_frame(&mut second, &ctx, Vec::new());
    let tree = recovery_frame(&mut second, &ctx, Vec::new());
    let discard = tree
        .nodes
        .iter()
        .find(|(_, node)| {
            node.role() == Role::Button && node.label() == Some(Text::RecoveryDiscard.plain())
        })
        .expect("a Discard button")
        .0;
    recovery_frame(
        &mut second,
        &ctx,
        vec![egui::Event::AccessKitActionRequest(ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: discard,
            data: None,
        })],
    );
    assert!(fixture.store.scan().unwrap().is_empty(), "discarded");
    let tree = recovery_frame(&mut second, &ctx, Vec::new());
    assert!(
        !second.editor.recovery.open,
        "the dialog closes after the last Discard"
    );
    assert!(
        !tree
            .nodes
            .iter()
            .any(|(_, node)| node.label() == Some(Text::RecoveryHeading.plain())),
        "nothing of the dialog is drawn"
    );
}

// Unique risk: once typing stops and the scene is still clean, the window's
// slot must retire so a stale draft is not offered after a later crash.
#[test]
fn a_clean_scene_without_drafts_retires_the_window_slot() {
    let fixture = Fixture::new();
    let ctx = egui::Context::default();
    let mut host = fixture.window(&fixture.scene);
    commit_and_checkpoint(&mut host, &ctx, "Briefly changed");
    assert_eq!(slots(&fixture), 1);
    let component = workspace(&mut host);
    let revision = component.session.revision();
    component.session.undo(revision).unwrap();
    let (revision, saved, dirty, drafts) = component.recovery_status(&ctx);
    assert!(!dirty && drafts == 0);
    host.editor
        .recovery
        .observe_component(revision, saved, dirty, drafts, Instant::now());
    host.editor.recovery.wait_idle();
    assert_eq!(slots(&fixture), 0);
}

// Unique risk: with several scenes open, a crash must bring back each unsaved
// scene, and saving or closing one must retire its record alone.
#[test]
fn every_unsaved_open_scene_has_a_record_of_its_own() {
    let fixture = Fixture::new();
    let ctx = egui::Context::default();
    let park = fixture.project.join("Park.scene.json");
    fs::copy(&fixture.scene, &park).unwrap();
    let mut host = fixture.window(&fixture.scene);
    workspace(&mut host)
        .open_beside(park.clone(), ComponentSession::open(&park).unwrap())
        .unwrap();
    let mut now = Instant::now();
    let mut settle = |host: &mut Host| {
        let deadline = Instant::now() + Duration::from_secs(10);
        for _ in 0..4 {
            now += Duration::from_secs(60);
            host.editor.follow_open_scenes(&ctx, now);
            host.editor.other_recovery.wait_idle_for_test(&ctx);
            assert!(Instant::now() < deadline);
        }
    };
    settle(&mut host);
    assert_eq!(slots(&fixture), 0, "a saved scene needs no record");

    commit_and_checkpoint(&mut host, &ctx, "Workshop before the crash");
    // The commit went past the editor: its Inspector still shows the old name.
    workspace(&mut host).refresh();
    let number = workspace(&mut host).open_scenes.number_of(&park).unwrap();
    workspace(&mut host).activate_scene(number, None).unwrap();
    settle(&mut host);
    assert_eq!(slots(&fixture), 1, "the record went with its scene");
    commit_and_checkpoint(&mut host, &ctx, "Park before the crash");
    settle(&mut host);
    assert_eq!(slots(&fixture), 2);

    // Saving one scene retires its record; the other keeps its own.
    assert!(workspace(&mut host).save());
    let component = workspace(&mut host);
    let (revision, saved, dirty, drafts) = component.recovery_status(&ctx);
    host.editor
        .recovery
        .observe_component(revision, saved, dirty, drafts, Instant::now());
    host.editor.recovery.wait_idle();
    settle(&mut host);
    assert_eq!(slots(&fixture), 1);
    host.editor.other_recovery.disconnect_for_test();
    crash(host);
    let candidates = fixture.store.scan().unwrap();
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].origin.as_ref(), Some(&fixture.scene));
    let sibling = fixture.project.join("Workshop Recovered.scene.json");
    let mut second = fixture.window(&fixture.scene);
    restore(&mut second, &ctx, &candidates[0].id.clone(), &sibling);
    assert_eq!(
        workspace(&mut second).session.scene().objects[0].name,
        "Workshop before the crash"
    );
}
