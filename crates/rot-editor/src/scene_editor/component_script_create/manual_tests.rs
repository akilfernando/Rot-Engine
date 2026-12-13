use super::*;
use crate::scene_editor::{Host, OpenedScene, ReplacementTarget, SceneEditor};
use rot_scene::{
    component_scene::{ComponentScene, ComponentSession},
    Scene, Session,
};
use std::fs;
use std::sync::mpsc;
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(10);
const NAME: &str = "Starter";
const SOURCE: &str = "Assets/Starter.lua";

fn scene(root: &Path) -> (PathBuf, ComponentSession) {
    fs::create_dir_all(root.join("Assets")).unwrap();
    let path = root.join("scene.json");
    ComponentScene::from_legacy(&Session::new(Scene::empty("scripts")).unwrap())
        .unwrap()
        .save_new(&path)
        .unwrap();
    let session = ComponentSession::open(&path).unwrap();
    (path, session)
}

fn wait(mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + TIMEOUT;
    while !ready() {
        assert!(Instant::now() < deadline, "the asset worker did not finish");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn host(root: &Path) -> (Host, egui::Context) {
    let (path, session) = scene(root);
    let mut host = Host {
        editor: SceneEditor::with_component_for_test(path, session),
        input: Default::default(),
        bridge: None,
    };
    let ctx = egui::Context::default();
    let editor = host.editor.component.as_mut().unwrap();
    wait(|| {
        editor.poll_assets(&ctx);
        assert!(editor.asset_error.is_none(), "{:?}", editor.asset_error);
        editor.assets.is_some()
    });
    (host, ctx)
}

type Receipt = Result<CreatedScriptStarter, CreateError>;

/// Let the real worker write and import the starter, then hold its result at
/// the owner-thread boundary to make retirement while draining deterministic.
fn hold_receipt(editor: &mut ComponentWorkspace) -> (mpsc::Sender<Receipt>, CreatedScriptStarter) {
    let catalog = editor.assets.as_ref().unwrap().state_identity();
    let target = ManualScriptTarget {
        project: editor.startup_project.as_ref().unwrap().clone(),
        parent: "Assets".into(),
        template: ScriptTemplate::Lua,
    };
    editor
        .queue_manual_script_create(catalog, target, NAME.into())
        .unwrap();
    let (send, recv) = mpsc::channel();
    let pending = editor.script_create.as_mut().unwrap();
    let worker_reply = std::mem::replace(&mut pending.reply, recv);
    let receipt = worker_reply.recv_timeout(TIMEOUT).unwrap().unwrap();
    (send, receipt)
}

#[test]
fn manual_script_starter_holds_close_and_replacement_until_nonvisual_confirmation() {
    for close in [true, false] {
        let original = tempfile::tempdir().unwrap();
        let next = tempfile::tempdir().unwrap();
        let (mut host, ctx) = host(original.path());
        let (send, receipt) = hold_receipt(host.editor.component.as_mut().unwrap());
        let id = receipt.id.clone();

        if close {
            let component = host.editor.component.as_mut().unwrap();
            component.request_exit(false);
            assert!(component.take_recovery_close());
            host.editor.component_recovery_close = Some(host.editor.recovery.retire());
        } else {
            let (path, session) = scene(next.path());
            host.editor.queue_replacement(ReplacementTarget::Document(
                Box::new(OpenedScene::Components(path, Box::new(session))),
                false,
            ));
        }
        for _ in 0..3 {
            host.logic_tick(&ctx);
            assert!(host.editor.publication_draining());
            assert!(!host.editor.close_ready_to_exit);
            assert_eq!(
                host.editor.component.as_ref().unwrap().path,
                original.path().join("scene.json"),
            );
            assert!(host.bridge.is_none());
        }

        send.send(Ok(receipt)).unwrap();
        wait(|| {
            host.logic_tick(&ctx);
            if close {
                host.editor.close_ready_to_exit
            } else {
                host.editor.recovery_transition.is_none()
            }
        });
        assert!(!host.editor.publication_draining());
        if close {
            let editor = host.editor.component.as_ref().unwrap();
            assert_eq!(editor.asset_browser.selected.as_deref(), Some(id.as_str()));
        } else {
            assert_eq!(
                host.editor.component.as_ref().unwrap().path,
                next.path().join("scene.json"),
            );
            assert!(!next.path().join(SOURCE).exists());
        }
        let reopened = rot_assets::AssetStore::open(original.path()).unwrap();
        assert_eq!(reopened.verify_script(&id).unwrap().0.source, SOURCE);
        assert_eq!(
            fs::read(original.path().join(SOURCE)).unwrap(),
            ScriptTemplate::Lua.source().as_bytes(),
        );
    }
}

#[test]
fn manual_script_starter_reveals_only_a_confirmed_receipt() {
    let project = tempfile::tempdir().unwrap();
    let (mut host, ctx) = host(project.path());
    let editor = host.editor.component.as_mut().unwrap();
    let (send, mut receipt) = hold_receipt(editor);
    receipt.digest.clear();
    send.send(Ok(receipt)).unwrap();

    host.logic_tick(&ctx);
    let editor = host.editor.component.as_ref().unwrap();
    assert!(!editor.asset_publish_pending());
    assert!(editor.asset_browser.selected.is_none());
    let error = editor.asset_import_error.as_deref().unwrap();
    assert!(error.contains("could not confirm"), "{error}");
    assert!(project.path().join(SOURCE).exists());
}
