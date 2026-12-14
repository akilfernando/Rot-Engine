//! Pop Out (P5B-200), on the dock test rig. No test opens a real window:
//! popped-out panes are drawn by a test viewport renderer that runs each
//! window's pass in-process.
use super::dock_popout::PoppedPane;
use super::tests::Rig;
use super::*;

fn settle(rig: &mut Rig, editor: &mut ComponentWorkspace) {
    for _ in 0..3 {
        rig.frame(editor, vec![]);
    }
}

/// Accessible labels drawn by `draw` in a plain context, outside any dock.
fn labels_outside_the_dock(editor: &mut ComponentWorkspace, pane: Pane) -> Vec<String> {
    let ctx = egui::Context::default();
    crate::editor_theme::configure(&ctx);
    ctx.enable_accesskit();
    let mut labels = Vec::new();
    for frame in 0..2 {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(480.0, 640.0),
                )),
                time: Some(f64::from(frame) / 60.0),
                ..Default::default()
            },
            |ui| {
                let env = PaneEnv {
                    blocked: false,
                    transform_active: false,
                    popup_was_open: false,
                    build_open: false,
                    asset_dialog: false,
                    escape_pressed: false,
                };
                let palette = editor_theme::colors(ui);
                editor.draw_pane(
                    ui,
                    pane,
                    PaneDraw {
                        palette,
                        env,
                        draw_viewport: false,
                        #[cfg(any(target_os = "linux", windows))]
                        agent_listening: false,
                        viewport_ai: None,
                    },
                );
            },
        );
        output.textures_delta.clear();
        labels = output
            .platform_output
            .accesskit_update
            .map(|update| {
                update
                    .nodes
                    .iter()
                    .filter_map(|(_, node)| node.label().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
    }
    labels
}

#[test]
fn the_shared_pane_body_draws_a_pane_outside_the_dock() {
    let mut rig = Rig::new();
    let mut editor = rig.editor();
    settle(&mut rig, &mut editor);
    let first = editor.session.scene().objects[0].clone();
    editor.select(Some(first.id.clone()));
    let inspector = labels_outside_the_dock(&mut editor, Pane::Inspector);
    assert!(
        inspector
            .iter()
            .any(|label| label == Text::InspectorLock.plain()),
        "the Inspector body: {inspector:?}"
    );
    let console = labels_outside_the_dock(&mut editor, Pane::Console);
    assert!(
        console.iter().any(|label| label == Text::Clear.plain()),
        "the Console body: {console:?}"
    );
}

#[test]
fn pane_active_and_pane_drawn_count_a_popped_out_pane() {
    let mut rig = Rig::new();
    let mut editor = rig.editor();
    settle(&mut rig, &mut editor);
    // Assets shares its dock with Console; Console is in front only after
    // it is chosen, so Assets is drawn and Console is not.
    assert!(!editor.pane_drawn(Pane::Console));
    assert!(!editor.pane_active(Pane::Console));
    editor.popped.panes.push(PoppedPane {
        pane: Pane::Console,
    });
    assert!(editor.pane_drawn(Pane::Console), "drawn in its own window");
    assert!(editor.pane_active(Pane::Console));
    assert!(editor.pane_visible(Pane::Console), "checked in Window");
    assert!(
        !editor.active_console(),
        "the main window's Ctrl+F is not the popped-out Console's"
    );
}
