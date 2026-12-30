use super::{
    tests::{button, Rig},
    *,
};

fn build_frame(
    rig: &mut Rig,
    editor: &mut ComponentWorkspace,
    size: egui::Vec2,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    let mut ai = crate::scene_editor::ai_indicator::AiStatus::default();
    ai.listening = true;
    rig.time += 1.0 / 60.0;
    let mut output = rig.ctx.run_ui(
        egui::RawInput {
            focused: true,
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            time: Some(rig.time),
            events,
            ..Default::default()
        },
        |ui| {
            editor.show_workspace_with_ai(ui, true, Some(&ai), false);
        },
    );
    output.textures_delta.clear();
    output
}

fn labeled_widget(output: &egui::FullOutput, label: &str) -> (egui::accesskit::NodeId, egui::Rect) {
    let (id, bounds) = output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .find_map(|(id, node)| {
            let bounds = node.bounds()?;
            let name = node.label().or(node.value())?;
            (name == label).then_some((*id, bounds))
        })
        .unwrap_or_else(|| panic!("missing {label}"));
    let rect = egui::Rect::from_min_max(
        egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
        egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
    );
    (id, rect)
}

fn click_build_frame(
    rig: &mut Rig,
    editor: &mut ComponentWorkspace,
    size: egui::Vec2,
    pos: egui::Pos2,
) -> egui::FullOutput {
    build_frame(rig, editor, size, vec![egui::Event::PointerMoved(pos)]);
    build_frame(rig, editor, size, vec![button(pos, true)]);
    build_frame(rig, editor, size, vec![button(pos, false)])
}

fn build_agent_rig(size: egui::Vec2) -> (Rig, ComponentWorkspace) {
    use crate::scene_editor::agent_panel::AgentPanel;
    let mut rig = Rig::new();
    rig.ctx.enable_accesskit();
    let mut editor = rig.editor();
    editor.workspace.prefs.allow_ai_connections = true;
    // The dock queues a real Send request, but this fixture never runs the
    // host loop that launches a provider executable.
    editor.agent_panel = AgentPanel::composer_fixture(rig.dir.path().join("private-fake-codex"));
    build_frame(&mut rig, &mut editor, size, vec![]);
    editor.command(Action::ToggleAgent);
    (rig, editor)
}

fn complete_build(rig: &Rig, editor: &mut ComponentWorkspace) {
    let destination = rig.dir.path().canonicalize().unwrap().join("Built Game");
    editor.build_ui_for_test().finish_test_build(&destination);
}

#[test]
fn build_result_pointer_and_layout() {
    use crate::scene_editor::{agent_panel, capture_commands};

    for (size, arrangement, maximize) in [
        (egui::vec2(1280.0, 800.0), LayoutKind::Default, false),
        (egui::vec2(1024.0, 560.0), LayoutKind::SideBySide, false),
        (egui::vec2(1280.0, 800.0), LayoutKind::Default, true),
    ] {
        let (mut rig, mut editor) = build_agent_rig(size);
        if maximize {
            editor.maximize_pane(Pane::Agent);
        }
        for _ in 0..2 {
            build_frame(&mut rig, &mut editor, size, vec![]);
        }
        assert_eq!(editor.active_layout, arrangement);

        let before = build_frame(&mut rig, &mut editor, size, vec![]);
        let old_send = labeled_widget(&before, Text::AgentPanelSend.plain()).1;
        let focus = rig.ctx.memory(|memory| memory.focused());
        assert!(focus.is_some(), "the composer owned the keyboard");
        complete_build(&rig, &mut editor);
        let after = build_frame(&mut rig, &mut editor, size, vec![]);
        let send = labeled_widget(&after, Text::AgentPanelSend.plain()).1;
        let (_, status) = labeled_widget(&after, "Build finished in 3 s");
        let (_, details) = labeled_widget(&after, Text::BuildReport.plain());
        let (_, dismiss) = labeled_widget(&after, Text::BuildStatusClose.plain());
        assert!(
            dismiss.bottom() <= size.y,
            "dismiss is within the status bar"
        );
        assert!(dismiss.top() >= send.bottom());
        assert_eq!(send, old_send, "status must not resize the dock");
        assert_eq!(rig.ctx.memory(|memory| memory.focused()), focus);
        assert!(status.top() >= send.bottom() && details.top() >= send.bottom());
        assert!(capture_commands::viewport_uncovered(&rig.ctx));

        // The card intercepted the right edge even when Send remained
        // present in the accessibility tree. Use real pointer events here.
        let pos = egui::pos2((send.right() - 3.0).min(size.x - 19.0), send.center().y);
        click_build_frame(&mut rig, &mut editor, size, pos);
        assert!(
            matches!(
                editor.agent_panel.take_request(),
                Some(agent_panel::Request::Send { prompt, .. })
                    if prompt.contains("Private composer test")
            ),
            "Send at {pos:?}, {size:?}, {arrangement:?}, maximized {maximize}"
        );
    }
}

#[test]
fn build_result_leaves_maximize_on_play_clear() {
    let mut rig = Rig::new();
    let mut editor = rig.editor();
    let size = egui::vec2(1280.0, 800.0);
    editor.workspace.prefs.maximize_on_play = true;
    build_frame(&mut rig, &mut editor, size, vec![]);
    editor.command(Action::Play);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !editor.runtime.is_playing() {
        assert!(
            std::time::Instant::now() < deadline,
            "{}",
            editor.runtime.status
        );
        build_frame(&mut rig, &mut editor, size, vec![]);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let game_rect = |editor: &ComponentWorkspace| {
        let tree = editor.game_view.maximized.as_ref().unwrap();
        tree.tiles.rect(tile_of(tree, Pane::Game).unwrap()).unwrap()
    };
    build_frame(&mut rig, &mut editor, size, vec![]);
    let before = game_rect(&editor);
    let pos = before.right_bottom() - egui::vec2(100.0, 40.0);
    let layer = rig.ctx.layer_id_at(pos);
    assert!(layer.is_some());
    complete_build(&rig, &mut editor);
    click_build_frame(&mut rig, &mut editor, size, pos);
    assert_eq!(game_rect(&editor), before);
    assert_eq!(
        rig.ctx.layer_id_at(pos),
        layer,
        "pointer still reaches Game"
    );
}

#[test]
fn build_result_report_traps_focus_and_its_backdrop_intercepts_send() {
    use crate::scene_editor::capture_commands::viewport_uncovered;

    let size = egui::vec2(1280.0, 800.0);
    let (mut rig, mut editor) = build_agent_rig(size);
    complete_build(&rig, &mut editor);
    let key = |rig: &mut Rig, editor: &mut ComponentWorkspace, key, modifiers| {
        let event = |pressed| egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers,
        };
        build_frame(rig, editor, size, vec![event(true), event(false)])
    };
    let focused = |output: &egui::FullOutput| {
        output
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .focus
    };
    let none = egui::Modifiers::NONE;
    let mut output = build_frame(&mut rig, &mut editor, size, vec![]);
    let (details, details_rect) = labeled_widget(&output, Text::BuildReport.plain());
    let (dismiss, _) = labeled_widget(&output, Text::BuildStatusClose.plain());
    let send = labeled_widget(&output, Text::AgentPanelSend.plain()).1;

    for _ in 0..128 {
        if focused(&output) == details {
            break;
        }
        output = key(&mut rig, &mut editor, egui::Key::Tab, none);
    }
    assert_eq!(focused(&output), details, "Tab reaches Build Details");
    output = key(&mut rig, &mut editor, egui::Key::Tab, none);
    assert_eq!(focused(&output), dismiss);
    key(
        &mut rig,
        &mut editor,
        egui::Key::Tab,
        egui::Modifiers::SHIFT,
    );
    output = build_frame(&mut rig, &mut editor, size, vec![]);
    assert_eq!(focused(&output), details);

    key(&mut rig, &mut editor, egui::Key::Enter, none);
    output = build_frame(&mut rig, &mut editor, size, vec![]);
    assert!(
        !viewport_uncovered(&rig.ctx),
        "an open report occludes capture"
    );
    let (open, open_rect) = labeled_widget(&output, Text::BuildOpenFolder.plain());
    let close = output
        .platform_output
        .accesskit_update
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .find_map(|(id, node)| {
            let bounds = node.bounds()?;
            // Dock tabs have their own Close buttons. The report action
            // shares the footer row with Open Build Folder.
            (node.role() == egui::Role::Button
                && node.label() == Some(Text::BuildReportClose.plain())
                && (bounds.y0 as f32 - open_rect.top()).abs() < 1.0
                && bounds.x1 as f32 <= open_rect.left())
            .then_some(*id)
        })
        .expect("Close action in the report footer");
    assert_eq!(
        focused(&output),
        close,
        "the report initially focuses Close"
    );

    for (modifiers, expected) in [
        (none, open),
        (none, close),
        (egui::Modifiers::SHIFT, open),
        (egui::Modifiers::SHIFT, close),
    ] {
        output = key(&mut rig, &mut editor, egui::Key::Tab, modifiers);
        assert_eq!(focused(&output), expected);
    }
    key(&mut rig, &mut editor, egui::Key::Escape, none);
    assert!(
        !editor.build_ui_for_test().report_open(),
        "Escape closes the report"
    );
    for _ in 0..3 {
        output = build_frame(&mut rig, &mut editor, size, vec![]);
    }
    assert_eq!(focused(&output), details, "Escape restores the trigger");
    assert!(viewport_uncovered(&rig.ctx));

    click_build_frame(&mut rig, &mut editor, size, details_rect.center());
    build_frame(&mut rig, &mut editor, size, vec![]);
    click_build_frame(&mut rig, &mut editor, size, send.center());
    assert!(
        editor.agent_panel.take_request().is_none(),
        "no click-through"
    );
    for _ in 0..3 {
        output = build_frame(&mut rig, &mut editor, size, vec![]);
    }
    assert!(viewport_uncovered(&rig.ctx), "backdrop closed the report");
    assert_eq!(focused(&output), details);

    key(&mut rig, &mut editor, egui::Key::Enter, none);
    build_frame(&mut rig, &mut editor, size, vec![]);
    key(&mut rig, &mut editor, egui::Key::Enter, none);
    for _ in 0..3 {
        output = build_frame(&mut rig, &mut editor, size, vec![]);
    }
    assert!(
        viewport_uncovered(&rig.ctx),
        "Enter on Close closes the report"
    );
    assert_eq!(focused(&output), details);
    key(&mut rig, &mut editor, egui::Key::Tab, none);
    key(&mut rig, &mut editor, egui::Key::Enter, none);
    assert!(editor.build_ui_for_test().notice().is_none());
    assert!(
        editor.build_ui_for_test().status().is_some(),
        "Console retains the result"
    );
}

#[test]
fn build_status_keeps_both_task_controls_and_prefab_actions_at_scaled_widths() {
    use std::sync::atomic::Ordering;

    for (pixels, scale) in [(960.0, 1.5), (960.0, 2.0), (720.0, 2.0)] {
        let mut rig = Rig::new();
        rig.ctx.enable_accesskit();
        rig.ctx.set_pixels_per_point(scale);
        let mut editor = rig.editor();
        let size = egui::vec2(pixels, 1080.0) / scale;
        let (_import_sender, importer) = std::sync::mpsc::channel();
        editor.asset_import = Some(importer);
        editor.asset_import_cancel = Some(Default::default());
        let finish = editor.build_ui_for_test().start_test_build();
        editor.report_prefab_result(
            Text::PrefabOpenError,
            Err::<(), _>("Private prefab failure"),
        );
        editor
            .console
            .push(crate::console::Level::Warning, "Test", "Test warning");

        build_frame(&mut rig, &mut editor, size, vec![]);
        let frame = build_frame(&mut rig, &mut editor, size, vec![]);
        assert_eq!(rig.ctx.pixels_per_point(), scale);
        assert_eq!(rig.ctx.content_rect().width(), size.x);
        let (_, build_cancel) = labeled_widget(&frame, Text::BuildCancel.plain());
        let (_, import_cancel) = labeled_widget(&frame, Text::StatusCancelImport.plain());
        let (_, warnings) = labeled_widget(&frame, "Warnings (1)");
        let (_, errors) = labeled_widget(&frame, "Errors (1)");
        let (_, details) = labeled_widget(&frame, Text::ErrorDetails.plain());
        let (_, dismiss) = labeled_widget(&frame, Text::DismissError.plain());
        let (_, stage) = labeled_widget(&frame, Text::BuildCookingScenes.plain());
        assert!(stage.right() <= build_cancel.left());
        assert!(details.right() <= dismiss.left());
        assert!(
            dismiss.right() <= stage.left(),
            "Prefab Dismiss {dismiss:?}, Build stage {stage:?}, {pixels} px at {scale}×"
        );
        assert!(build_cancel.right() <= import_cancel.left());
        assert!(import_cancel.right() <= warnings.left());
        assert!(warnings.right() <= errors.left());
        for rect in [
            details,
            dismiss,
            build_cancel,
            import_cancel,
            warnings,
            errors,
        ] {
            assert!(
                rect.left() >= 0.0 && rect.right() <= size.x,
                "{rect:?} at {pixels}/{scale}"
            );
            assert!(
                rect.top() >= size.y - 28.0 && rect.bottom() <= size.y,
                "{rect:?} at {pixels}/{scale}"
            );
        }

        click_build_frame(&mut rig, &mut editor, size, details.center());
        assert!(editor.prefab_details_open);
        let output = build_frame(&mut rig, &mut editor, size, vec![]);
        let close = output
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .find_map(|(_, node)| {
                let rect = node.bounds()?;
                (node.label() == Some(Text::CloseErrorDetails.plain()) && rect.width() > 32.0)
                    .then_some(egui::pos2(
                        ((rect.x0 + rect.x1) * 0.5) as f32,
                        ((rect.y0 + rect.y1) * 0.5) as f32,
                    ))
            })
            .expect("prefab error dialog has a full-size Close button");
        click_build_frame(&mut rig, &mut editor, size, close);
        for _ in 0..2 {
            build_frame(&mut rig, &mut editor, size, vec![]);
        }
        assert!(!editor.prefab_details_open);

        click_build_frame(&mut rig, &mut editor, size, build_cancel.center());
        assert_eq!(
            editor.build_ui_for_test().progress(),
            Some((Text::BuildCancelling, false))
        );
        assert!(!editor
            .asset_import_cancel
            .as_ref()
            .unwrap()
            .load(Ordering::Acquire));
        click_build_frame(&mut rig, &mut editor, size, import_cancel.center());
        assert!(editor
            .asset_import_cancel
            .as_ref()
            .unwrap()
            .load(Ordering::Acquire));
        finish(editor.build_ui_for_test());
        let frame = build_frame(&mut rig, &mut editor, size, vec![]);
        labeled_widget(&frame, Text::BuildCancelled.plain());
        labeled_widget(&frame, Text::StatusCancelImport.plain());

        complete_build(&rig, &mut editor);
        let frame = build_frame(&mut rig, &mut editor, size, vec![]);
        let (_, result) = labeled_widget(&frame, Text::BuildReport.plain());
        let (_, dismiss) = labeled_widget(&frame, Text::BuildStatusClose.plain());
        assert!(result.right() <= dismiss.left() && dismiss.right() <= import_cancel.left());
        click_build_frame(&mut rig, &mut editor, size, dismiss.center());
        assert!(editor.build_ui_for_test().notice().is_none());
    }
}

fn build_key(key: egui::Key, modifiers: egui::Modifiers) -> Vec<egui::Event> {
    [true, false]
        .into_iter()
        .map(|pressed| egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers,
        })
        .collect()
}

#[test]
fn build_results_leave_the_latest_unrelated_console_message_visible() {
    use crate::console::Level;

    let mut rig = Rig::new();
    rig.ctx.enable_accesskit();
    let mut editor = rig.editor();
    let size = egui::vec2(960.0, 720.0);
    editor.console.push(
        Level::Error,
        Text::ComponentBuild.plain(),
        "Unrelated build source error",
    );
    complete_build(&rig, &mut editor);
    let output = build_frame(&mut rig, &mut editor, size, vec![]);
    labeled_widget(&output, "Unrelated build source error");
    assert!(editor
        .console
        .latest()
        .unwrap()
        .text
        .starts_with("Build finished"));
    let (_, dismiss) = labeled_widget(&output, Text::BuildStatusClose.plain());
    click_build_frame(&mut rig, &mut editor, size, dismiss.center());
    let output = build_frame(&mut rig, &mut editor, size, vec![]);
    labeled_widget(&output, "Unrelated build source error");
    assert!(editor.build_ui_for_test().notice().is_none());

    editor
        .console
        .push(Level::Warning, "Other", "Newer unrelated warning");
    let finish = editor.build_ui_for_test().start_test_build();
    build_frame(&mut rig, &mut editor, size, vec![]);
    finish(editor.build_ui_for_test());
    let output = build_frame(&mut rig, &mut editor, size, vec![]);
    labeled_widget(&output, "Newer unrelated warning");
    assert_eq!(
        editor.console.latest().unwrap().text,
        Text::BuildCancelled.plain()
    );
    editor.build_ui_for_test().expire_test_cancellation();
    let output = build_frame(&mut rig, &mut editor, size, vec![]);
    labeled_widget(&output, "Newer unrelated warning");
    assert!(editor.build_ui_for_test().notice().is_none());
}

#[test]
fn build_report_releases_keyboard_to_a_native_close_prompt() {
    let size = egui::vec2(1280.0, 800.0);
    let (mut rig, mut editor) = build_agent_rig(size);
    editor.command(Action::CreateCube);
    assert!(editor.session.is_dirty());
    complete_build(&rig, &mut editor);
    let output = build_frame(&mut rig, &mut editor, size, vec![]);
    let (_, details) = labeled_widget(&output, Text::BuildReport.plain());
    click_build_frame(&mut rig, &mut editor, size, details.center());
    build_frame(&mut rig, &mut editor, size, vec![]);
    assert!(editor.build_ui_for_test().report_open());

    assert!(editor.queue_native_close());
    build_frame(&mut rig, &mut editor, size, vec![]);
    assert!(editor.close_pending);
    assert!(!editor.build_ui_for_test().report_open());
    let output = build_frame(&mut rig, &mut editor, size, vec![]);
    let (_, save) = labeled_widget(&output, Text::ComponentSaveClose.plain());
    let focus = rig.ctx.memory(|memory| memory.focused());
    build_frame(
        &mut rig,
        &mut editor,
        size,
        build_key(egui::Key::Tab, egui::Modifiers::SHIFT),
    );
    build_frame(&mut rig, &mut editor, size, vec![]);
    let now = rig.ctx.memory(|memory| memory.focused());
    assert_ne!(now, focus);
    let focused = rig
        .ctx
        .read_response(now.expect("native prompt retains focus"))
        .unwrap();
    assert!((focused.rect.top() - save.top()).abs() < 1.0);

    build_frame(
        &mut rig,
        &mut editor,
        size,
        build_key(egui::Key::Escape, egui::Modifiers::NONE),
    );
    assert!(!editor.close_pending);
    assert!(editor.session.is_dirty());
    let output = build_frame(&mut rig, &mut editor, size, vec![]);
    labeled_widget(&output, Text::BuildReport.plain());
}

#[test]
fn a_failed_worker_keeps_composer_focus_and_reopens_its_retry_details() {
    use crate::scene_editor::agent_panel::Request;

    let size = egui::vec2(1280.0, 800.0);
    let (mut rig, mut editor) = build_agent_rig(size);
    for _ in 0..2 {
        build_frame(&mut rig, &mut editor, size, vec![]);
    }
    let output = build_frame(&mut rig, &mut editor, size, vec![]);
    let (_, send) = labeled_widget(&output, Text::AgentPanelSend.plain());
    let focus = rig.ctx.memory(|memory| memory.focused());
    let destination = rig.dir.path().canonicalize().unwrap().join("Retry Game");
    editor
        .build_ui_for_test()
        .fail_test_build(&destination, Some(7));
    let output = build_frame(&mut rig, &mut editor, size, vec![]);
    assert_eq!(rig.ctx.memory(|memory| memory.focused()), focus);
    assert!(!editor.build_ui_for_test().is_open());
    let (_, details) = labeled_widget(&output, Text::ErrorDetails.plain());
    let receipt = editor
        .build_ui_for_test()
        .requested_build_status(7)
        .unwrap();
    assert_eq!(receipt["state"], "failed");
    click_build_frame(&mut rig, &mut editor, size, send.center());
    assert!(matches!(
        editor.agent_panel.take_request(),
        Some(Request::Send { .. })
    ));

    for _ in 0..2 {
        click_build_frame(&mut rig, &mut editor, size, details.center());
        let output = build_frame(&mut rig, &mut editor, size, vec![]);
        assert!(editor.build_ui_for_test().is_open());
        labeled_widget(&output, Text::ComponentBuildApplication.plain());
        labeled_widget(&output, "Private fixture build error");
        labeled_widget(&output, &destination.display().to_string());
        build_frame(
            &mut rig,
            &mut editor,
            size,
            build_key(egui::Key::Escape, egui::Modifiers::NONE),
        );
        for _ in 0..2 {
            build_frame(&mut rig, &mut editor, size, vec![]);
        }
        assert!(!editor.build_ui_for_test().is_open());
        assert_eq!(
            editor.build_ui_for_test().requested_build_status(7),
            Some(receipt.clone())
        );
    }
}

fn open_failed_build_with_key(
    rig: &mut Rig,
    editor: &mut ComponentWorkspace,
    size: egui::Vec2,
    details: egui::accesskit::NodeId,
) {
    let modifiers = egui::Modifiers::NONE;
    for _ in 0..128 {
        if rig.ctx.memory(|memory| {
            memory
                .focused()
                .is_some_and(|id| id.accesskit_id() == details)
        }) {
            let mut enter = build_key(egui::Key::Enter, modifiers);
            enter.truncate(1);
            build_frame(rig, editor, size, enter);
            return;
        }
        build_frame(rig, editor, size, build_key(egui::Key::Tab, modifiers));
    }
    panic!("Tab never reached Error Details");
}

#[test]
fn opening_a_manual_build_failure_with_enter_does_not_submit_a_retry() {
    use crate::scene_editor::project_startup::{GameIdentity, Observation};
    let size = egui::vec2(1280.0, 800.0);
    let (mut rig, mut editor) = build_agent_rig(size);
    Observation::read(rig.dir.path())
        .unwrap()
        .set_game_identity(GameIdentity::fresh().unwrap())
        .unwrap();
    editor.assets = Some(rot_assets::AssetStore::open(rig.dir.path()).unwrap());
    editor.command(Action::Export);
    for _ in 0..3 {
        build_frame(&mut rig, &mut editor, size, vec![]);
    }
    // The real failure follows a Build dialog that already went through sizing.
    build_frame(
        &mut rig,
        &mut editor,
        size,
        build_key(egui::Key::Escape, egui::Modifiers::NONE),
    );
    for _ in 0..2 {
        build_frame(&mut rig, &mut editor, size, vec![]);
    }
    let destination = rig.dir.path().canonicalize().unwrap().join("Retry Game");
    editor
        .build_ui_for_test()
        .fail_test_build(&destination, None);
    // A submitted retry must stop at the removed saved source.
    std::fs::remove_file(&editor.path).unwrap();
    let output = build_frame(&mut rig, &mut editor, size, vec![]);
    let (details, _) = labeled_widget(&output, Text::ErrorDetails.plain());
    open_failed_build_with_key(&mut rig, &mut editor, size, details);
    assert_eq!(
        editor.build_ui_for_test().inspect()["failure"]["code"],
        "build_failed",
        "opening must not submit a retry"
    );
    assert!(editor.build_ui_for_test().is_open());
    let repeat_enter = egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: true,
        modifiers: egui::Modifiers::NONE,
    };
    build_frame(&mut rig, &mut editor, size, vec![repeat_enter]);
    assert_eq!(
        editor.build_ui_for_test().inspect()["failure"]["code"],
        "build_failed"
    );
    let release_enter = build_key(egui::Key::Enter, egui::Modifiers::NONE)
        .pop()
        .unwrap();
    build_frame(&mut rig, &mut editor, size, vec![release_enter]);
    build_frame(
        &mut rig,
        &mut editor,
        size,
        build_key(egui::Key::Escape, egui::Modifiers::NONE),
    );
    for _ in 0..2 {
        build_frame(&mut rig, &mut editor, size, vec![]);
    }
    assert!(!editor.build_ui_for_test().is_open());
    assert!(rig.ctx.memory(|memory| memory
        .focused()
        .is_some_and(|id| id.accesskit_id() == details)));

    let output = build_frame(&mut rig, &mut editor, size, vec![]);
    let (_, details_rect) = labeled_widget(&output, Text::ErrorDetails.plain());
    click_build_frame(&mut rig, &mut editor, size, details_rect.center());
    build_frame(&mut rig, &mut editor, size, vec![]);
    assert_eq!(
        editor.build_ui_for_test().inspect()["failure"]["code"],
        "build_failed",
        "a pointer opener does not submit either"
    );

    build_frame(
        &mut rig,
        &mut editor,
        size,
        build_key(egui::Key::Enter, egui::Modifiers::NONE),
    );
    assert_ne!(
        editor.build_ui_for_test().inspect()["failure"]["code"],
        "build_failed",
        "a separate Enter submits the retry"
    );
    editor.build_ui_for_test().cancel_progress();
}

#[test]
fn cancelling_a_fresh_build_preserves_the_failed_build_retry() {
    for request_id in [None, Some(7)] {
        let size = egui::vec2(1280.0, 800.0);
        let (mut rig, mut editor) = build_agent_rig(size);
        editor.assets = Some(rot_assets::AssetStore::open(rig.dir.path()).unwrap());
        let destination = rig.dir.path().canonicalize().unwrap().join("Retry Game");
        editor
            .build_ui_for_test()
            .fail_test_build(&destination, request_id);
        editor.command(Action::Export);
        for _ in 0..3 {
            build_frame(&mut rig, &mut editor, size, vec![]);
        }
        assert!(editor.build_ui_for_test().is_open());
        build_frame(
            &mut rig,
            &mut editor,
            size,
            build_key(egui::Key::Escape, egui::Modifiers::NONE),
        );
        for _ in 0..2 {
            build_frame(&mut rig, &mut editor, size, vec![]);
        }
        let output = build_frame(&mut rig, &mut editor, size, vec![]);
        let (_, details) = labeled_widget(&output, Text::ErrorDetails.plain());
        click_build_frame(&mut rig, &mut editor, size, details.center());
        let output = build_frame(&mut rig, &mut editor, size, vec![]);
        assert!(editor.build_ui_for_test().is_open());
        labeled_widget(&output, &destination.display().to_string());
        labeled_widget(&output, "Private fixture build error");
        if let Some(id) = request_id {
            let receipt = editor
                .build_ui_for_test()
                .requested_build_status(id)
                .unwrap();
            build_frame(
                &mut rig,
                &mut editor,
                size,
                build_key(egui::Key::Enter, egui::Modifiers::NONE),
            );
            assert_eq!(
                editor.build_ui_for_test().inspect()["failure"]["code"],
                "build_failed"
            );
            assert_eq!(
                editor.build_ui_for_test().requested_build_status(id),
                Some(receipt)
            );
        }
    }
}

#[test]
fn launch_failure_preserves_the_artifact_report_with_a_visible_footer_and_focus() {
    let (mut rig, mut editor) = build_agent_rig(egui::vec2(1280.0, 800.0));
    rig.ctx.set_pixels_per_point(1.5);
    let size = egui::vec2(1280.0, 560.0) / 1.5;
    let destination = rig
        .dir
        .path()
        .canonicalize()
        .unwrap()
        .join("Published Game");
    std::fs::create_dir(&destination).unwrap();
    for index in 1..=6 {
        std::fs::write(
            destination.join(format!("asset-{index}")),
            vec![0; index * 100],
        )
        .unwrap();
    }
    editor.build_ui_for_test().fail_test_launch(&destination);
    // Opening and cancelling a second Build keeps the published outcome.
    editor.command(Action::Export);
    for _ in 0..2 {
        build_frame(&mut rig, &mut editor, size, vec![]);
    }
    build_frame(
        &mut rig,
        &mut editor,
        size,
        build_key(egui::Key::Escape, egui::Modifiers::NONE),
    );
    for _ in 0..2 {
        build_frame(&mut rig, &mut editor, size, vec![]);
    }
    assert!(!editor.build_ui_for_test().is_open());

    for close_with_keyboard in [false, true] {
        let output = build_frame(&mut rig, &mut editor, size, vec![]);
        labeled_widget(&output, Text::BuildLaunchFailedStatus.plain());
        let (details, button) = labeled_widget(&output, Text::ErrorDetails.plain());
        click_build_frame(&mut rig, &mut editor, size, button.center());
        let output = build_frame(&mut rig, &mut editor, size, vec![]);
        assert!(editor.build_ui_for_test().report_open());
        for label in [
            "Player launch failed · 3 s",
            &destination.display().to_string(),
            "Development Build · 6 files · 2.1 KB",
            "asset-2",
            "asset-6",
            &format!("Log file: {}", destination.join("player.log").display()),
            &"Private player launch diagnostic. ".repeat(30),
            "Private warning 29",
        ] {
            labeled_widget(&output, label);
        }
        let (_, folder) = labeled_widget(&output, Text::BuildOpenFolder.plain());
        let close = output
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .find_map(|(_, node)| {
                let bounds = node.bounds()?;
                (node.role() == egui::Role::Button
                    && node.label() == Some(Text::BuildReportClose.plain())
                    && (bounds.y0 as f32 - folder.top()).abs() < 1.0
                    && bounds.x1 as f32 <= folder.left())
                .then_some(egui::pos2(
                    ((bounds.x0 + bounds.x1) * 0.5) as f32,
                    ((bounds.y0 + bounds.y1) * 0.5) as f32,
                ))
            })
            .expect("report footer Close");
        assert!(
            folder.bottom() <= size.y && folder.top() >= 0.0,
            "{folder:?}, {size:?}"
        );
        if close_with_keyboard {
            build_frame(
                &mut rig,
                &mut editor,
                size,
                build_key(egui::Key::Escape, egui::Modifiers::NONE),
            );
        } else {
            click_build_frame(&mut rig, &mut editor, size, close);
        }
        for _ in 0..2 {
            build_frame(&mut rig, &mut editor, size, vec![]);
        }
        assert!(!editor.build_ui_for_test().report_open());
        assert!(rig.ctx.memory(|memory| memory
            .focused()
            .is_some_and(|id| id.accesskit_id() == details)));
    }
}

#[test]
fn build_application_keeps_setup_and_retry_footer_visible_at_compact_heights() {
    let diagnostic = "Missing local player: path/"
        .repeat(100)
        .trim_end()
        .to_owned();
    for (pixels, scale, in_place) in [
        (egui::vec2(1024.0, 560.0), 1.5, false),
        (egui::vec2(480.0, 300.0), 1.0, true),
    ] {
        let mut rig = Rig::new();
        rig.ctx.enable_accesskit();
        rig.ctx.set_pixels_per_point(scale);
        rig.ctx
            .all_styles_mut(|style| style.scroll_animation = egui::style::ScrollAnimation::none());

        let size = pixels / scale;
        let mut editor = rig.editor();
        editor.assets = Some(rot_assets::AssetStore::open(rig.dir.path()).unwrap());
        let destination = rig.dir.path().canonicalize().unwrap().join("Build output");
        editor
            .build_ui_for_test()
            .fail_test_build(&destination, None);
        editor
            .build_ui_for_test()
            .set_test_build_diagnostic(&diagnostic, in_place);
        for _ in 0..2 {
            build_frame(&mut rig, &mut editor, size, vec![]);
        }
        let output = build_frame(&mut rig, &mut editor, size, vec![]);
        if !in_place {
            let (_, details) = labeled_widget(&output, Text::ErrorDetails.plain());
            click_build_frame(&mut rig, &mut editor, size, details.center());
        }
        build_frame(&mut rig, &mut editor, size, vec![]);
        let output = build_frame(&mut rig, &mut editor, size, vec![]);
        assert!(
            editor.build_ui_for_test().is_open(),
            "Build Application opened at {pixels:?}, scale {scale}, in-place validation {in_place}"
        );
        let (_, heading) = labeled_widget(&output, Text::ComponentBuildApplication.plain());
        let (_, cancel) = labeled_widget(&output, Text::ComponentCancel.plain());
        let (_, run) = labeled_widget(&output, Text::ComponentBuildRun.plain());
        let (_, build) = labeled_widget(&output, Text::ComponentBuild.plain());
        for rect in [heading, cancel, run, build] {
            assert!(
                rect.top() >= 0.0 && rect.bottom() <= size.y,
                "in-place {in_place}, {pixels:?} at {scale}×: {rect:?}, viewport {size:?}"
            );
        }
        let tree = output.platform_output.accesskit_update.as_ref().unwrap();
        let path = destination.display().to_string();
        assert!(
            tree.nodes.iter().any(|(id, node)| {
                *id == tree.focus
                    && node.role() == egui::Role::TextInput
                    && node.value() == Some(path.as_str())
            }),
            "the destination field starts focused"
        );
        let (error_details, _) = labeled_widget(&output, Text::ErrorDetails.plain());
        for _ in 0..12 {
            if rig.ctx.memory(|memory| {
                memory
                    .focused()
                    .is_some_and(|id| id.accesskit_id() == error_details)
            }) {
                break;
            }
            build_frame(
                &mut rig,
                &mut editor,
                size,
                build_key(egui::Key::Tab, egui::Modifiers::NONE),
            );
        }
        // The scroll area applies a focus scroll after laying out its contents.
        build_frame(&mut rig, &mut editor, size, vec![]);
        let settled = build_frame(&mut rig, &mut editor, size, vec![]);
        assert!(rig.ctx.memory(|memory| memory
            .focused()
            .is_some_and(|id| id.accesskit_id() == error_details)));
        let (_, error_rect) = labeled_widget(&settled, Text::ErrorDetails.plain());
        assert!(heading.bottom() < error_rect.top() && error_rect.bottom() < cancel.top(),
            "Tab reveals error details {error_rect:?} between heading {heading:?} and footer {cancel:?}");

        let (_, diagnostic_before) = labeled_widget(&settled, &diagnostic);
        build_frame(
            &mut rig,
            &mut editor,
            size,
            build_key(egui::Key::PageDown, egui::Modifiers::NONE),
        );
        build_frame(&mut rig, &mut editor, size, vec![]);
        let scrolled = build_frame(&mut rig, &mut editor, size, vec![]);
        let (_, diagnostic_after) = labeled_widget(&scrolled, &diagnostic);
        assert!(
            diagnostic_after.top() < diagnostic_before.top(),
            "Page Down at {pixels:?} at {scale}×: {diagnostic_before:?} → {diagnostic_after:?}"
        );
        assert_eq!(
            labeled_widget(&scrolled, Text::ComponentBuildApplication.plain()).1,
            heading
        );
        assert_eq!(
            labeled_widget(&scrolled, Text::ComponentCancel.plain()).1,
            cancel
        );
        click_build_frame(&mut rig, &mut editor, size, cancel.center());
        assert!(!editor.build_ui_for_test().is_open());
    }
}

#[test]
fn build_application_naturally_sizes_the_default_form_in_a_tall_window() {
    let mut rig = Rig::new();
    rig.ctx.enable_accesskit();
    let size = egui::vec2(1280.0, 800.0);
    let mut editor = rig.editor();
    editor.command(Action::Export);
    for _ in 0..2 {
        build_frame(&mut rig, &mut editor, size, vec![]);
    }
    let output = build_frame(&mut rig, &mut editor, size, vec![]);
    let (_, heading) = labeled_widget(&output, Text::ComponentBuildApplication.plain());
    let (_, cancel) = labeled_widget(&output, Text::ComponentCancel.plain());
    assert!(heading.top() > 0.0 && cancel.bottom() < size.y);
    assert!(
        cancel.bottom() - heading.top() < size.y / 2.0,
        "short setup stays short"
    );
}
