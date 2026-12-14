use super::{OpenedScene, SceneEditor, Workspace};
use rot_scene::{component_scene::ComponentScene, Scene, Session};
use std::{
    path::Path,
    sync::mpsc::{self, Sender},
    thread,
    time::Duration,
};

fn editor() -> SceneEditor {
    SceneEditor::shell(
        Workspace::detached(),
        crate::recovery_ui::RecoveryUi::disabled(),
    )
}

fn document(root: &Path, id: &str) -> OpenedScene {
    let path = root.join(format!("{id}.scene.json"));
    let session = Session::new(Scene::authored_empty(id)).unwrap();
    ComponentScene::from_legacy(&session)
        .unwrap()
        .save_new(&path)
        .unwrap();
    OpenedScene::open(&path).unwrap()
}

fn park_worker(editor: &SceneEditor) -> Sender<()> {
    const TIMEOUT: Duration = Duration::from_secs(3);
    let (started, ready) = mpsc::channel();
    let (release, released) = mpsc::channel();
    let worker = thread::spawn(move || {
        let _ = started.send(());
        // An early join must fail the test without deadlocking the test process.
        let _ = released.recv_timeout(TIMEOUT);
    });
    editor.component.as_ref().unwrap().gpu_workers.track(worker);
    ready
        .recv_timeout(TIMEOUT)
        .expect("GPU worker did not start");
    release
}

#[test]
fn scene_replacement_and_hub_return_do_not_wait_for_gpu_workers() {
    let dir = tempfile::tempdir().unwrap();
    let first = document(dir.path(), "first");
    let next = document(dir.path(), "next");
    let mut editor = editor();
    editor.open_document(first);

    let release = park_worker(&editor);
    editor.open_document(next);
    release
        .send(())
        .expect("scene replacement waited for the retired GPU worker");
    assert_eq!(editor.component.as_ref().unwrap().ai_document().1, "next");

    let release = park_worker(&editor);
    editor.return_to_hub();
    release
        .send(())
        .expect("Return to Hub waited for the retired GPU worker");
    assert!(editor.component.is_none());
    assert!(editor.project_picker.is_some());
}

#[cfg(any(target_os = "linux", windows))]
#[test]
fn retiring_the_probe_worker_disconnects_its_queue() {
    let dir = tempfile::tempdir().unwrap();
    let mut editor = editor();
    editor.open_document(document(dir.path(), "probe"));
    let component = editor.component.as_mut().unwrap();
    let receive = component.install_probe_queue_for_test();
    component.retire_probe_worker();

    assert_eq!(
        receive(Duration::ZERO),
        Err(mpsc::RecvTimeoutError::Disconnected)
    );
}
