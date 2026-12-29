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
    hold_worker_reply(editor)
}

fn hold_worker_reply(editor: &mut ComponentWorkspace) -> (mpsc::Sender<Receipt>, Receipt) {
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
    let (recovery_started, recovery_begun) = mpsc::channel();
    let (finish_recovery, recovery_gate) = mpsc::channel();
    host.editor
        .recovery
        .dispatch(Box::new(move || {
            recovery_started.send(()).unwrap();
            // Ends with an error if the test stops and drops the sender.
            recovery_gate.recv().unwrap();
            capture()
        }))
        .unwrap();
    // The worker skips a step that a close overtakes, so wait until it holds.
    recovery_begun.recv_timeout(TIMEOUT).unwrap();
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
    let duplicate = native_close(&mut host, &ctx);
    assert!(duplicate.contains(&egui::ViewportCommand::CancelClose));
    let component = host.editor.component.as_ref().unwrap();
    assert!(component.close_pending);
    assert!(component.session.is_dirty());
}

#[test]
fn native_close_protects_a_scene_with_or_without_unsaved_changes() {
    for dirty in [false, true] {
        let project = tempfile::tempdir().unwrap();
        let (mut host, ctx) = host(project.path());
        let component = host.editor.component.as_mut().unwrap();
        let saved = fs::read(&component.path).unwrap();
        if dirty {
            component.command(crate::workspace::Action::CreateCube);
        }

        let commands = native_close(&mut host, &ctx);
        assert!(commands.contains(&egui::ViewportCommand::CancelClose));
        if dirty {
            assert!(!commands.contains(&egui::ViewportCommand::Close));
            let duplicate = native_close(&mut host, &ctx);
            assert!(duplicate.contains(&egui::ViewportCommand::CancelClose));
            let component = host.editor.component.as_ref().unwrap();
            assert!(component.close_pending && component.session.is_dirty());
            assert!(!host.editor.close_ready_to_exit);
            assert_eq!(fs::read(&component.path).unwrap(), saved);
        } else {
            wait(|| {
                host.logic_tick(&ctx);
                host.editor.close_ready_to_exit
            });
        }
    }
}

#[test]
fn native_close_drains_an_approved_starter_and_its_receipt() {
    let project = tempfile::tempdir().unwrap();
    let (mut host, ctx) = host(project.path());
    let component = host.editor.component.as_mut().unwrap();
    let args = json!({
        "expected_session_token": "token",
        "expected_revision": component.session.revision().to_string(),
        "expected_asset_revision": component.assets.as_ref().unwrap().revision().to_string(),
        "template": "plain",
        "name": NAME,
    });
    let (lease, mut reply, _authority) =
        crate::bridge::owned_test_lease_from_app(Instant::now() + TIMEOUT, Some("claude-code"));
    component.dispatch_script_create("token", "lua_script_create", &args, lease);
    let (send, receipt) = hold_worker_reply(component);

    for _ in 0..2 {
        let commands = native_close(&mut host, &ctx);
        assert!(commands.contains(&egui::ViewportCommand::CancelClose));
        assert!(!host.editor.close_ready_to_exit);
        assert!(reply().is_none());
    }
    send.send(receipt).unwrap();
    wait(|| {
        host.logic_tick(&ctx);
        host.editor.close_ready_to_exit
    });
    let reply = reply().unwrap();
    assert_eq!(reply["result"]["source"], SOURCE, "{reply}");
    assert!(project.path().join(SOURCE).is_file());
    assert!(host
        .editor
        .component
        .as_ref()
        .unwrap()
        .asset_browser
        .selected
        .is_none());
}

#[test]
fn native_close_waits_for_a_draft_to_handle_the_request_on_a_later_paint() {
    let project = tempfile::tempdir().unwrap();
    let (mut host, ctx) = host(project.path());
    host.editor.component.as_mut().unwrap().begin_display();
    let commands = native_close(&mut host, &ctx);
    assert!(commands.contains(&egui::ViewportCommand::CancelClose));
    assert!(!host.editor.close_ready_to_exit);
    assert!(host.editor.component_recovery_close.is_none());
    assert!(host
        .editor
        .component
        .as_ref()
        .unwrap()
        .display_draft
        .is_some());

    // eframe replaces the native viewport state before the next paint.
    let raw = egui::RawInput::default();
    eframe::App::raw_input_hook(&mut host, &ctx, &mut raw.clone());
    let mut show = || {
        ctx.run_ui(raw.clone(), |ui| {
            let component = host.editor.component.as_mut().unwrap();
            component.show(ui, &host.editor.ai_status, host.input.close_handled);
        })
    };
    show().textures_delta.clear();
    let mut output = show();
    output.textures_delta.clear();
    assert!(output.shapes.iter().any(|shape| matches!(
        &shape.shape,
        egui::Shape::Text(text) if text.galley.job.text == Text::ComponentDisplayClosePending.plain()
    )));
    let component = host.editor.component.as_ref().unwrap();
    assert!(component.display_draft.is_some());
    assert!(!component.close_pending);
}

#[test]
fn native_close_preserves_the_queued_input_before_asking_to_save() {
    let project = tempfile::tempdir().unwrap();
    let (mut host, ctx) = host(project.path());
    let component = host.editor.component.as_mut().unwrap();
    component.command(crate::workspace::Action::CreateEmpty);
    assert!(component.save());
    assert!(!component.session.is_dirty());
    component.begin_hierarchy_rename(0, false);
    for _ in 0..2 {
        ctx.run_ui(egui::RawInput::default(), |ui| {
            component.show(ui, &host.editor.ai_status, false);
        })
        .textures_delta
        .clear();
    }

    let mut pending = egui::RawInput {
        focused: false,
        events: vec![
            egui::Event::Text("Queued Edit".into()),
            egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        ..Default::default()
    };
    let viewport = pending.viewports.get_mut(&egui::ViewportId::ROOT).unwrap();
    viewport.minimized = Some(true);
    viewport.events.push(egui::ViewportEvent::Close);
    eframe::App::raw_input_hook(&mut host, &ctx, &mut pending);
    let output = ctx.run_logic(&pending, |ctx| host.logic_tick(ctx));
    assert!(output.viewport_commands[&egui::ViewportId::ROOT]
        .contains(&egui::ViewportCommand::CancelClose));
    assert!(!host.editor.close_ready_to_exit);
    assert!(host.editor.component_recovery_close.is_none());

    // The next paint has the earlier text and key, even though it has a new viewport.
    pending.append(egui::RawInput {
        focused: true,
        ..Default::default()
    });
    eframe::App::raw_input_hook(&mut host, &ctx, &mut pending);
    ctx.run_ui(pending, |ui| {
        host.logic_tick(ui.ctx());
        let component = host.editor.component.as_mut().unwrap();
        component.show(ui, &host.editor.ai_status, host.input.close_handled);
        component.advance_native_close_after_input(ui.ctx());
    })
    .textures_delta
    .clear();
    let component = host.editor.component.as_ref().unwrap();
    assert!(component.session.is_dirty());
    assert!(component.session.scene().objects[0]
        .name
        .contains("Queued Edit"));
    assert!(!host.editor.close_ready_to_exit);
    assert!(!component.close_pending);

    host.input.observe(&egui::RawInput::default(), &ctx);
    host.logic_tick(&ctx);
    assert!(host.editor.component.as_ref().unwrap().close_pending);
    assert!(!host.editor.close_ready_to_exit);
}

#[test]
fn native_close_is_not_replayed_after_document_replacement() {
    let original = tempfile::tempdir().unwrap();
    let next = tempfile::tempdir().unwrap();
    let (mut host, ctx) = host(original.path());
    let (send, receipt) = hold_receipt(host.editor.component.as_mut().unwrap());
    let (path, session) = scene(next.path());
    host.editor.queue_replacement(ReplacementTarget::Document(
        Box::new(OpenedScene::Components(path.clone(), Box::new(session))),
        false,
    ));

    let commands = native_close(&mut host, &ctx);
    assert!(commands.contains(&egui::ViewportCommand::CancelClose));
    send.send(receipt).unwrap();
    // A second close shares the logic tick that can adopt the prepared replacement.
    let commands = native_close(&mut host, &ctx);
    assert!(commands.contains(&egui::ViewportCommand::CancelClose));
    wait(|| {
        host.logic_tick(&ctx);
        host.editor.recovery_transition.is_none()
    });
    host.input.observe(&egui::RawInput::default(), &ctx);
    host.logic_tick(&ctx);
    let component = host.editor.component.as_ref().unwrap();
    assert_eq!(component.path, path);
    assert!(!component.waiting_to_close());
    assert!(!host.editor.close_ready_to_exit);
    assert!(host.editor.component_recovery_close.is_none());
    assert!(original.path().join(SOURCE).is_file());
    assert!(!next.path().join(SOURCE).exists());
}

#[test]
fn native_close_is_consumed_by_the_build_dialog_without_closing_the_scene() {
    let project = tempfile::tempdir().unwrap();
    let (mut host, ctx) = host(project.path());
    host.editor
        .component
        .as_mut()
        .unwrap()
        .open_build(crate::workspace::Action::Export);
    assert!(host.editor.component.as_ref().unwrap().build.is_open());

    let commands = native_close(&mut host, &ctx);
    assert!(commands.contains(&egui::ViewportCommand::CancelClose));
    assert!(!host.editor.close_ready_to_exit);
    let raw = egui::RawInput {
        events: vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
        ..Default::default()
    };
    let component = host.editor.component.as_mut().unwrap();
    // Draw the Build dialog once before Escape, after viewport close was replaced.
    ctx.run_ui(egui::RawInput::default(), |ui| {
        component.show(ui, &host.editor.ai_status, true);
    })
    .textures_delta
    .clear();
    ctx.run_ui(raw, |ui| {
        component.show(ui, &host.editor.ai_status, true);
    })
    .textures_delta
    .clear();
    assert!(!component.build.is_open());
    host.input.observe(&egui::RawInput::default(), &ctx);
    host.logic_tick(&ctx);
    assert!(!host.editor.close_ready_to_exit);
    assert!(host.editor.component_recovery_close.is_none());
}

#[test]
fn native_close_keeps_a_painted_inspector_field_until_the_creator_resolves_it() {
    let project = tempfile::tempdir().unwrap();
    let (mut host, ctx) = host(project.path());
    let component = host.editor.component.as_mut().unwrap();
    component.command(crate::workspace::Action::CreateCube);
    assert!(component.save());
    let paint = |component: &mut ComponentWorkspace, focused, events| {
        ctx.run_ui(
            egui::RawInput {
                events,
                focused,
                ..Default::default()
            },
            |ui| {
                component.show(ui, &Default::default(), true);
            },
        )
        .textures_delta
        .clear();
    };
    paint(component, true, vec![]);
    let name = super::super::component_field::test_field(&ctx, Text::ComponentName).unwrap();
    ctx.memory_mut(|memory| memory.request_focus(name));
    paint(component, true, vec![]);
    paint(
        component,
        true,
        vec![egui::Event::Text(" unsubmitted".into())],
    );
    assert!(!component.session.is_dirty());
    assert!(!component.inspector_changed());
    assert!(component
        .unfinished_field(&ctx)
        .unwrap()
        .text
        .ends_with(" unsubmitted"));

    let commands = native_close(&mut host, &ctx);
    assert!(commands.contains(&egui::ViewportCommand::CancelClose));
    assert!(!commands.contains(&egui::ViewportCommand::Close));
    assert!(host.editor.component_recovery_close.is_none());
    assert!(!host.editor.close_ready_to_exit);

    let component = host.editor.component.as_mut().unwrap();
    paint(component, false, vec![]);
    assert_eq!(
        component.error.as_deref(),
        Some(Text::FinishPendingEditBeforeClose.plain())
    );
    assert!(component.unfinished_field(&ctx).is_some());
    paint(
        component,
        true,
        vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    assert!(component.session.is_dirty());
    assert!(component.session.scene().objects[0]
        .name
        .ends_with(" unsubmitted"));
    let commands = native_close(&mut host, &ctx);
    assert!(commands.contains(&egui::ViewportCommand::CancelClose));
    assert!(host.editor.component.as_ref().unwrap().close_pending);
    assert!(!host.editor.close_ready_to_exit);
}

#[test]
fn native_close_handles_numeric_input_before_its_recovery_undo_point() {
    let project = tempfile::tempdir().unwrap();
    let (mut host, ctx) = host(project.path());
    let component = host.editor.component.as_mut().unwrap();
    component.command(crate::workspace::Action::Create2dCamera);
    assert!(component.save());
    let paint = |component: &mut ComponentWorkspace, events| {
        ctx.run_ui(
            egui::RawInput {
                events,
                focused: true,
                ..Default::default()
            },
            |ui| {
                component.show(ui, &Default::default(), true);
            },
        )
        .textures_delta
        .clear();
    };
    paint(component, vec![]);
    let field = super::super::component_field::test_field(&ctx, Text::CameraNearClip).unwrap();
    ctx.memory_mut(|memory| memory.request_focus(field));
    paint(component, vec![]);
    paint(
        component,
        vec![
            egui::Event::Key {
                key: egui::Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            },
            egui::Event::Text("3.25".into()),
        ],
    );
    assert!(!component.session.is_dirty());
    assert!(
        component.unfinished_field(&ctx).is_none(),
        "recovery has not seen the text yet"
    );
    assert!(
        egui::TextEdit::load_state(&ctx, field)
            .unwrap()
            .undoer()
            .is_in_flux(),
        "test needs the still-buffered numeric input",
    );

    let commands = native_close(&mut host, &ctx);
    assert!(commands.contains(&egui::ViewportCommand::CancelClose));
    assert!(!host.editor.close_ready_to_exit);
    let component = host.editor.component.as_mut().unwrap();
    paint(component, vec![]);
    assert_eq!(
        component.error.as_deref(),
        Some(Text::FinishPendingEditBeforeClose.plain())
    );
    paint(
        component,
        vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    assert!(component.session.is_dirty());
    let commands = native_close(&mut host, &ctx);
    assert!(commands.contains(&egui::ViewportCommand::CancelClose));
    assert!(host.editor.component.as_ref().unwrap().close_pending);
    assert!(!host.editor.close_ready_to_exit);
}

#[test]
fn native_close_can_exit_with_a_focused_numeric_field_that_was_not_edited() {
    let project = tempfile::tempdir().unwrap();
    let (mut host, ctx) = host(project.path());
    let component = host.editor.component.as_mut().unwrap();
    component.command(crate::workspace::Action::Create2dCamera);
    assert!(component.save());
    let mut paint = || {
        ctx.run_ui(egui::RawInput::default(), |ui| {
            component.show(ui, &Default::default(), true);
        })
        .textures_delta
        .clear();
    };
    paint();
    let field = super::super::component_field::test_field(&ctx, Text::CameraNearClip).unwrap();
    ctx.memory_mut(|memory| memory.request_focus(field));
    paint();
    paint();
    assert!(ctx.memory(|memory| memory.has_focus(field)));

    let commands = native_close(&mut host, &ctx);
    assert!(commands.contains(&egui::ViewportCommand::CancelClose));
    assert!(host.editor.close_ready_to_exit);
}

#[test]
fn native_close_preserves_multi_inspector_text_without_a_recovery_target() {
    use crate::workspace::Action;

    for resolution in [None, Some(egui::Key::Escape), Some(egui::Key::Enter)] {
        let project = tempfile::tempdir().unwrap();
        let (mut host, ctx) = host(project.path());
        let component = host.editor.component.as_mut().unwrap();
        component.command(Action::CreateCube);
        component.command(Action::CreateSphere);
        let mut right = component.session.scene().objects[1].clone();
        right.transform.translation[2] = 5.0;
        component
            .session
            .put_object(component.session.revision(), right)
            .unwrap();
        component.selection = component
            .session
            .scene()
            .objects
            .iter()
            .map(|object| object.id.clone())
            .collect();
        component.rebuild_draft();
        assert!(component.multi_draft.is_some());
        assert!(component.save());
        let before = component.session.scene().clone();
        let history = component.session.history_position();

        let paint = |component: &mut ComponentWorkspace, events| {
            ctx.run_ui(
                egui::RawInput {
                    events,
                    focused: true,
                    ..Default::default()
                },
                |ui| {
                    component.show(ui, &Default::default(), true);
                },
            )
            .textures_delta
            .clear();
        };
        paint(component, vec![]);
        let position = super::super::component_field::test_field(&ctx, Text::ComponentPosition)
            .expect("shared position input");
        ctx.memory_mut(|memory| memory.request_focus(position));
        paint(component, vec![]);
        if resolution.is_some() {
            paint(component, vec![egui::Event::Text("+=3".into())]);
        }
        assert!(ctx.memory(|memory| memory.has_focus(position)));
        assert!(component.unfinished_field(&ctx).is_none());
        assert_eq!(component.session.scene(), &before);
        assert!(!component.session.is_dirty());

        let commands = native_close(&mut host, &ctx);
        assert!(commands.contains(&egui::ViewportCommand::CancelClose));
        let Some(resolution) = resolution else {
            assert!(
                host.editor.close_ready_to_exit,
                "an untouched shared field can close"
            );
            continue;
        };
        assert!(
            !host.editor.close_ready_to_exit,
            "the shared edit was still buffered"
        );
        let component = host.editor.component.as_mut().unwrap();
        paint(component, vec![]);
        assert_eq!(
            component.error.as_deref(),
            Some(Text::FinishPendingEditBeforeClose.plain())
        );
        paint(
            component,
            vec![egui::Event::Key {
                key: resolution,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        paint(component, vec![]);
        let submitted = resolution == egui::Key::Enter;
        let delta = if submitted { 3.0 } else { 0.0 };
        assert_eq!(
            component.session.history_position(),
            (
                history.0 + usize::from(submitted),
                history.1 + usize::from(submitted)
            )
        );
        for (object, original) in component
            .session
            .scene()
            .objects
            .iter()
            .zip(&before.objects)
        {
            assert_eq!(
                object.transform.translation[2],
                original.transform.translation[2] + delta
            );
        }

        let commands = native_close(&mut host, &ctx);
        assert!(commands.contains(&egui::ViewportCommand::CancelClose));
        if submitted {
            assert!(host.editor.component.as_ref().unwrap().close_pending);
            assert!(!host.editor.close_ready_to_exit);
        } else {
            assert!(
                host.editor.close_ready_to_exit,
                "Escape cleared the buffered edit"
            );
        }
    }
}
