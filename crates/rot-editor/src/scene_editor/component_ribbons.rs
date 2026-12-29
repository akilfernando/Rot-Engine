//! Line Renderer and Trail Renderer Inspector fields.
use super::component_field;
use super::component_particles::{choice, color, number};
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::component_scene::{Component, ComponentScene};
use rot_scene::particles::{ParticleBlend, ParticleFrame};
use rot_scene::ribbon::{LineRenderer, TrailRenderer, MAX_COORDINATE, WIDTH};

const BLENDS: [(ParticleBlend, Text); 2] = [
    (ParticleBlend::Alpha, Text::ParticleAlpha),
    (ParticleBlend::Additive, Text::ParticleAdditive),
];

/// Points, Use World Space, the widths and colours at each end, and Blend.
pub(in crate::scene_editor) fn line_fields(ui: &mut egui::Ui, line: &mut LineRenderer) {
    ui_kit::section(ui, Text::LinePoints.plain(), true, |ui| {
        points(ui, &mut line.points);
    });
    let world = crate::ui_kit::checkbox_row(
        ui,
        &mut line.use_world_space,
        Text::LineUseWorldSpace.plain(),
    )
    .on_hover_text(Text::LineUseWorldSpaceTip.plain());
    if world.changed() {
        component_field::note(ui, Text::LineUseWorldSpace);
    }
    style(
        ui,
        [&mut line.start_width, &mut line.end_width],
        [&mut line.start_color, &mut line.end_color],
        &mut line.blend,
    );
}

/// Time, the widths and colours at the object and the tail, Blend and
/// Emitting.
pub(in crate::scene_editor) fn trail_fields(ui: &mut egui::Ui, trail: &mut TrailRenderer) {
    number(
        ui,
        Text::TrailTime,
        &mut trail.time,
        0.01,
        TrailRenderer::TIME,
        false,
        " s",
    );
    style(
        ui,
        [&mut trail.start_width, &mut trail.end_width],
        [&mut trail.start_color, &mut trail.end_color],
        &mut trail.blend,
    );
    let emitting =
        crate::ui_kit::checkbox_row(ui, &mut trail.emitting, Text::TrailEmitting.plain())
            .on_hover_text(Text::TrailEmittingTip.plain());
    if emitting.changed() {
        component_field::note(ui, Text::TrailEmitting);
    }
    ui.weak(Text::TrailPlayOnly.plain());
}

/// Start and end width and colour, and Blend, shared by both components.
fn style(
    ui: &mut egui::Ui,
    [start_width, end_width]: [&mut f32; 2],
    [start_color, end_color]: [&mut [f32; 4]; 2],
    blend: &mut ParticleBlend,
) {
    for (label, value) in [
        (Text::RibbonStartWidth, start_width),
        (Text::RibbonEndWidth, end_width),
    ] {
        number(ui, label, value, 0.01, WIDTH, false, "");
    }
    for (label, value) in [
        (Text::RibbonStartColor, start_color),
        (Text::RibbonEndColor, end_color),
    ] {
        // The colour button can round a value it only draws; keep the
        // stored colour unless the creator changed it.
        let mut edited = *value;
        if color(ui, label, &mut edited) {
            *value = edited.map(|channel| channel.clamp(0.0, 1.0));
        }
    }
    choice(ui, Text::ParticleBlend, blend, false, &BLENDS);
}

/// One vector row a point, then Add Point and Remove Point, as Unity's list
/// adds after the last element and removes the last.
fn points(ui: &mut egui::Ui, points: &mut Vec<[f32; 3]>) {
    let range = -MAX_COORDINATE..=MAX_COORDINATE;
    for (index, point) in points.iter_mut().enumerate() {
        let title = Text::LinePointTitle
            .plain()
            .replace("{number}", &(index + 1).to_string());
        ui.push_id(("line-point", index), |ui| {
            let before = *point;
            ui_kit::vector_row(ui, &title, |ui, axis, width| {
                ui.allocate_ui_with_layout(
                    egui::vec2(width, ui_kit::tokens::CONTROL_HEIGHT),
                    egui::Layout::centered_and_justified(ui.layout().main_dir()),
                    |ui| {
                        component_field::number(
                            ui,
                            &mut point[axis],
                            Text::LinePoints,
                            0.05,
                            range.clone(),
                        );
                    },
                );
            });
            if *point != before {
                component_field::note(ui, Text::LinePoints);
            }
        });
    }
    let count = points.len();
    let (fewest, most) = LineRenderer::POINTS.into_inner();
    ui.horizontal(|ui| {
        let add = ui
            .add_enabled(count < most, egui::Button::new(Text::LineAddPoint.plain()))
            .on_hover_text(Text::LineAddPointTip.plain())
            .on_disabled_hover_text(Text::LinePointLimit.plain());
        crate::editor_theme::paint_focus_ring(ui, &add);
        #[cfg(test)]
        component_field::remember_test_field(ui, Text::LineAddPoint, add.id);
        if add.clicked() {
            points.push(next_point(points));
            component_field::note(ui, Text::LineAddPoint);
        }
        let remove = ui
            .add_enabled(
                count > fewest,
                egui::Button::new(Text::LineRemovePoint.plain()),
            )
            .on_hover_text(Text::LineRemovePointTip.plain())
            .on_disabled_hover_text(Text::LineLastPoints.plain());
        crate::editor_theme::paint_focus_ring(ui, &remove);
        #[cfg(test)]
        component_field::remember_test_field(ui, Text::LineRemovePoint, remove.id);
        if remove.clicked() {
            points.pop();
            component_field::note(ui, Text::LineRemovePoint);
        }
    });
}

/// One unit past the last point, along the last step, or along +Z.
fn next_point(points: &[[f32; 3]]) -> [f32; 3] {
    let at = |index: usize| glam::Vec3::from_array(points[index]);
    let Some(last) = points.len().checked_sub(1) else {
        return [0.0; 3];
    };
    let step = last
        .checked_sub(1)
        .and_then(|before| (at(last) - at(before)).try_normalize())
        .unwrap_or(glam::Vec3::Z);
    let limit = glam::Vec3::splat(MAX_COORDINATE);
    (at(last) + step).clamp(-limit, limit).to_array()
}

/// The Scene view's lines while editing, rebuilt only when the scene or a
/// line owner's pose changes (a drag, a scrub or an animation preview).
#[derive(Default)]
pub(in crate::scene_editor) struct LinePreview {
    key: Option<(u64, Vec<(usize, glam::DMat4)>)>,
    frame: Option<std::sync::Arc<ParticleFrame>>,
}

impl LinePreview {
    pub(in crate::scene_editor) fn frame(
        &mut self,
        revision: u64,
        scene: &ComponentScene,
        enabled: impl Fn(usize) -> bool,
        world: impl Fn(usize) -> glam::DMat4,
    ) -> Option<std::sync::Arc<ParticleFrame>> {
        let owners: Vec<_> = scene
            .objects
            .iter()
            .enumerate()
            .filter(|(_, object)| {
                object
                    .components
                    .iter()
                    .any(|component| matches!(component.kind, Component::LineRenderer(_)))
            })
            .map(|(owner, _)| (owner, world(owner)))
            .collect();
        if owners.is_empty() {
            self.key = None;
            self.frame = None;
            return None;
        }
        let key = (revision, owners);
        if self.key.as_ref() != Some(&key) {
            self.frame = rot_scene::ribbon::edit_lines(scene, enabled, world).map(Into::into);
            self.key = Some(key);
        }
        self.frame.clone()
    }
}

/// The selected object's particle preview and the scene's lines, together.
pub(in crate::scene_editor) fn with_lines(
    particles: Option<std::sync::Arc<ParticleFrame>>,
    lines: Option<std::sync::Arc<ParticleFrame>>,
) -> Option<std::sync::Arc<ParticleFrame>> {
    match (particles, lines) {
        (Some(particles), Some(lines)) => {
            Some(rot_scene::ribbon::merged(&particles, &lines).into())
        }
        (particles, lines) => particles.or(lines),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_point_continues_the_line() {
        assert_eq!(next_point(&[[0.0; 3], [0.0, 2.0, 0.0]]), [0.0, 3.0, 0.0]);
        assert_eq!(next_point(&[[1.0; 3], [1.0; 3]]), [1.0, 1.0, 2.0]);
    }

    #[test]
    fn scene_components_edit_adds_and_replaces_both_ribbons() {
        use super::super::ComponentWorkspace;
        use crate::workspace::{Action, Workspace};
        use rot_scene::component_scene::ComponentSession;
        use serde_json::json;

        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("scene.scene.json");
        ComponentScene::from_legacy(
            &rot_scene::Session::new(rot_scene::Scene::empty("ribbons")).unwrap(),
        )
        .unwrap()
        .save_new(&path)
        .unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.adopt_workspace(Workspace::at_for_test(folder.path().join("editor.json")));
        let created = editor.ai_command(
            "session",
            "scene_group_create",
            &json!({
                "expected_session_token":"session",
                "expected_revision":editor.session.revision().to_string(),
                "object_id":"beam",
                "name":"Beam",
            }),
        );
        assert_eq!(created["ok"], true, "{created}");
        let edit = |editor: &mut ComponentWorkspace, operation: &str, component| {
            editor.ai_command(
                "session",
                "scene_components_edit",
                &json!({
                    "expected_session_token":"session",
                    "expected_revision":editor.session.revision().to_string(),
                    "edits":[{"operation":operation, "object_id":"beam", "component":component}],
                }),
            )
        };
        let stored =
            |editor: &ComponentWorkspace| editor.session.scene().objects[0].components.clone();
        let before = editor.session.scene().clone();
        for (id, kind) in [
            ("beam-line", "line_renderer"),
            ("beam-trail", "trail_renderer"),
        ] {
            let added = edit(
                &mut editor,
                "add",
                json!({"id":id, "enabled":true, "type":kind}),
            );
            assert_eq!(added["ok"], true, "{added}");
        }
        assert_eq!(
            stored(&editor)
                .iter()
                .map(|component| component.kind.clone())
                .collect::<Vec<_>>(),
            [
                Component::LineRenderer(LineRenderer::default()),
                Component::TrailRenderer(TrailRenderer::default()),
            ]
        );
        let replaced = edit(
            &mut editor,
            "replace",
            json!({"id":"beam-line", "enabled":true, "type":"line_renderer",
                   "points":[[0,0,0],[0,2,0],[3,2,0]], "use_world_space":true,
                   "end_width":0.1, "blend":"additive"}),
        );
        assert_eq!(replaced["ok"], true, "{replaced}");
        let replaced = edit(
            &mut editor,
            "replace",
            json!({"id":"beam-trail", "enabled":true, "type":"trail_renderer",
                   "time":2.5, "emitting":false}),
        );
        assert_eq!(replaced["ok"], true, "{replaced}");
        match &stored(&editor)[0].kind {
            Component::LineRenderer(line) => {
                assert_eq!(line.points.len(), 3);
                assert!(line.use_world_space);
                assert_eq!(line.blend, ParticleBlend::Additive);
            }
            other => panic!("{other:?}"),
        }
        match &stored(&editor)[1].kind {
            Component::TrailRenderer(trail) => {
                assert_eq!(trail.time, 2.5);
                assert!(!trail.emitting);
            }
            other => panic!("{other:?}"),
        }
        let revision = editor.session.revision();
        for invalid in [
            json!({"id":"beam-line", "enabled":true, "type":"line_renderer", "points":[[0,0,0]]}),
            json!({"id":"beam-line", "enabled":true, "type":"line_renderer", "start_width":-1}),
            json!({"id":"beam-trail", "enabled":true, "type":"trail_renderer", "time":0.0}),
            json!({"id":"beam-trail", "enabled":true, "type":"trail_renderer", "loop":true}),
        ] {
            let refused = edit(&mut editor, "replace", invalid);
            assert_eq!(refused["ok"], false, "{refused}");
        }
        assert_eq!(editor.session.revision(), revision);
        let inspected = editor.ai_command(
            "session",
            "scene_components_inspect",
            &json!({"object_id":"beam", "component_id":"beam-line"}),
        );
        assert_eq!(
            inspected["result"]["component"]["type"], "line_renderer",
            "{inspected}"
        );
        for _ in 0..4 {
            editor.command(Action::Undo);
        }
        assert_eq!(editor.session.scene(), &before, "one Undo step an edit");
    }
}
