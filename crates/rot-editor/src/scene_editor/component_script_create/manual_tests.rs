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

#[cfg(windows)]
type Receipt = Result<CreatedScriptStarter, CreateError>;
#[cfg(target_os = "linux")]
type Receipt = crate::scene_editor::project_assets::ImportResult;

fn receipt_id(receipt: &Receipt) -> &str {
    #[cfg(windows)]
    return &receipt.as_ref().unwrap().id;
    #[cfg(target_os = "linux")]
    &receipt.created_script.as_ref().unwrap().0
}

fn damage_receipt(receipt: &mut Receipt) {
    #[cfg(windows)]
    receipt.as_mut().unwrap().digest.clear();
    #[cfg(target_os = "linux")]
    receipt.created_script.as_mut().unwrap().0.clear();
}

/// Let the real worker write and import the starter, then hold its result at
/// the owner-thread boundary to make retirement while draining deterministic.
fn hold_receipt(editor: &mut ComponentWorkspace) -> (mpsc::Sender<Receipt>, Receipt) {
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
    #[cfg(windows)]
    let worker_reply = std::mem::replace(&mut editor.script_create.as_mut().unwrap().reply, recv);
    #[cfg(target_os = "linux")]
    let worker_reply = editor.asset_import.replace(recv).unwrap();
    let receipt = worker_reply.recv_timeout(TIMEOUT).unwrap();
    (send, receipt)
}

#[test]
fn manual_script_starter_holds_close_and_replacement_until_nonvisual_confirmation() {
    for close in [true, false] {
        let original = tempfile::tempdir().unwrap();
        let next = tempfile::tempdir().unwrap();
        let (mut host, ctx) = host(original.path());
        let (send, receipt) = hold_receipt(host.editor.component.as_mut().unwrap());
        let id = receipt_id(&receipt).to_owned();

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

        send.send(receipt).unwrap();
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
    damage_receipt(&mut receipt);
    send.send(receipt).unwrap();

    host.logic_tick(&ctx);
    let editor = host.editor.component.as_ref().unwrap();
    assert!(!editor.asset_publish_pending());
    assert!(editor.asset_browser.selected.is_none());
    let error = editor.asset_import_error.as_deref().unwrap();
    assert!(error.contains("could not confirm"), "{error}");
    assert!(project.path().join(SOURCE).exists());
}

#[test]
fn manual_script_starter_reports_failed_confirmation_through_close_and_replacement() {
    for close in [true, false] {
        let original = tempfile::tempdir().unwrap();
        let next = tempfile::tempdir().unwrap();
        let (mut host, ctx) = host(original.path());
        let (send, mut receipt) = hold_receipt(host.editor.component.as_mut().unwrap());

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

        damage_receipt(&mut receipt);
        send.send(receipt).unwrap();
        wait(|| {
            host.logic_tick(&ctx);
            host.editor.component_recovery_close.is_none()
                && host.editor.recovery_transition.is_none()
        });
        assert!(!host.editor.publication_draining());
        assert!(!host.editor.close_ready_to_exit);

        let component = host.editor.component.as_mut().unwrap();
        if close {
            assert_eq!(component.path, original.path().join("scene.json"));
            let error = component.asset_import_error.as_deref().unwrap();
            assert!(error.contains("could not confirm"), "{error}");

            component.request_exit(false);
            assert!(component.take_recovery_close());
            host.editor.component_recovery_close = Some(host.editor.recovery.retire());
            wait(|| {
                host.logic_tick(&ctx);
                host.editor.close_ready_to_exit
            });
        } else {
            assert_eq!(component.path, next.path().join("scene.json"));
            let error = component.error.as_deref().unwrap();
            assert!(error.contains("could not confirm"), "{error}");
            assert!(!next.path().join(SOURCE).exists());
        }
        assert!(original.path().join(SOURCE).exists());
    }
}

fn native_close(host: &mut Host, ctx: &egui::Context) -> Vec<egui::ViewportCommand> {
    let mut raw = egui::RawInput {
        focused: false,
        ..Default::default()
    };
    let viewport = raw.viewports.get_mut(&egui::ViewportId::ROOT).unwrap();
    viewport.minimized = Some(true);
    viewport.events.push(egui::ViewportEvent::Close);
    eframe::App::raw_input_hook(host, ctx, &mut raw);
    let mut output = ctx.run_logic(&raw, |ctx| host.logic_tick(ctx));
    output
        .viewport_commands
        .remove(&egui::ViewportId::ROOT)
        .unwrap_or_default()
}

#[test]
fn manual_script_starter_cancels_native_close_until_both_worker_and_recovery_finish() {
    let project = tempfile::tempdir().unwrap();
    let (mut host, ctx) = host(project.path());
    let capture = host
        .editor
        .component
        .as_ref()
        .unwrap()
        .recovery_capture(&ctx)
        .unwrap();
    host.editor.recovery = crate::recovery_ui::RecoveryUi::at(
        crate::recovery::Store::open(project.path().join("recovery")).unwrap(),
    );
    let (finish_recovery, recovery_gate) = mpsc::channel();
    host.editor
        .recovery
        .dispatch(Box::new(move || {
            recovery_gate.recv_timeout(TIMEOUT).unwrap();
            capture()
        }))
        .unwrap();
    let (send, receipt) = hold_receipt(host.editor.component.as_mut().unwrap());

    let commands = native_close(&mut host, &ctx);
    assert!(commands.contains(&egui::ViewportCommand::CancelClose));
    assert!(host.editor.component_recovery_close.is_some());
    assert!(!host.editor.close_ready_to_exit);
    assert!(host.editor.publication_draining());

    let commands = native_close(&mut host, &ctx);
    assert!(commands.contains(&egui::ViewportCommand::CancelClose));
    assert!(!host.editor.close_ready_to_exit);

    send.send(receipt).unwrap();
    let commands = native_close(&mut host, &ctx);
    assert!(commands.contains(&egui::ViewportCommand::CancelClose));
    assert!(!host.editor.publication_draining());
    assert!(!host.editor.close_ready_to_exit);
    assert!(host.editor.component_recovery_close.is_some());

    // Recovery still holds the scene. Another close cannot bypass that fence.
    let commands = native_close(&mut host, &ctx);
    assert!(commands.contains(&egui::ViewportCommand::CancelClose));
    assert!(!host.editor.close_ready_to_exit);
    finish_recovery.send(()).unwrap();
    wait(|| {
        host.logic_tick(&ctx);
        host.editor.close_ready_to_exit
    });
}

#[test]
fn manual_script_starter_checks_unsaved_scene_when_native_close_and_receipt_coincide() {
    let project = tempfile::tempdir().unwrap();
    let (mut host, ctx) = host(project.path());
    let component = host.editor.component.as_mut().unwrap();
    component.command(crate::workspace::Action::CreateCube);
    assert!(component.session.is_dirty());
    let (send, receipt) = hold_receipt(component);
    send.send(receipt).unwrap();

    let commands = native_close(&mut host, &ctx);
    assert!(commands.contains(&egui::ViewportCommand::CancelClose));
    assert!(!host.editor.publication_draining());
    assert!(host.editor.component_recovery_close.is_none());
    assert!(!host.editor.close_ready_to_exit);
    let component = host.editor.component.as_ref().unwrap();
    assert!(component.close_pending);
    assert!(component.session.is_dirty());
}
