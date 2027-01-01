//! Line Renderer and Trail Renderer Inspector fields.
use super::component_field;
use super::component_game_ui::texture_row;
use super::component_particles::{choice, color, hinted, number};
use super::gradient_field::gradient_field;
use super::script_curve_field::{curve_field_within, CurveLimits};
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_assets::AssetStore;
use rot_scene::component_scene::{Component, ComponentScene};
use rot_scene::particles::{ParticleBlend, ParticleFrame};
use rot_scene::ribbon::{
    EndCap, LineRenderer, TextureMode, TrailRenderer, MAX_COORDINATE, SCROLL, TILE_LENGTH, WIDTH,
    WIDTH_CURVE,
};
use rot_scene::{Curve, CurveEase, CurveKey, Gradient};

const BLENDS: [(ParticleBlend, Text); 2] = [
    (ParticleBlend::Alpha, Text::ParticleAlpha),
    (ParticleBlend::Additive, Text::ParticleAdditive),
];

const CAPS: [(EndCap, Text); 2] = [
    (EndCap::Flat, Text::RibbonFlat),
    (EndCap::Round, Text::RibbonRound),
];

const MODES: [(TextureMode, Text); 2] = [
    (TextureMode::Stretch, Text::RibbonStretch),
    (TextureMode::Tile, Text::RibbonTile),
];

/// Points, Use World Space, Loop, the widths and colours at each end, and Blend.
pub(in crate::scene_editor) fn line_fields(
    ui: &mut egui::Ui,
    line: &mut LineRenderer,
    assets: Option<&AssetStore>,
) {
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
    if let Some(on) = switch(ui, line.looped, Text::LineLoop, Text::LineLoopTip) {
        line.looped = on;
    }
    let looped = line.closes();
    style(
        ui,
        Look {
            start_width: &mut line.start_width,
            end_width: &mut line.end_width,
            width_curve: &mut line.width_curve,
            start_color: &mut line.start_color,
            end_color: &mut line.end_color,
            gradient: &mut line.gradient,
            end_cap: &mut line.end_cap,
            looped,
            texture: &mut line.texture,
            texture_mode: &mut line.texture_mode,
            tile_length: &mut line.tile_length,
            scroll: &mut line.scroll,
            blend: &mut line.blend,
        },
        assets,
    );
}

/// Time, the widths and colours at the object and the tail, Blend and
/// Emitting.
pub(in crate::scene_editor) fn trail_fields(
    ui: &mut egui::Ui,
    trail: &mut TrailRenderer,
    assets: Option<&AssetStore>,
) {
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
        Look {
            start_width: &mut trail.start_width,
            end_width: &mut trail.end_width,
            width_curve: &mut trail.width_curve,
            start_color: &mut trail.start_color,
            end_color: &mut trail.end_color,
            gradient: &mut trail.gradient,
            end_cap: &mut trail.end_cap,
            looped: false,
            texture: &mut trail.texture,
            texture_mode: &mut trail.texture_mode,
            tile_length: &mut trail.tile_length,
            scroll: &mut trail.scroll,
            blend: &mut trail.blend,
        },
        assets,
    );
    let emitting =
        crate::ui_kit::checkbox_row(ui, &mut trail.emitting, Text::TrailEmitting.plain())
            .on_hover_text(Text::TrailEmittingTip.plain());
    if emitting.changed() {
        component_field::note(ui, Text::TrailEmitting);
    }
    ui.weak(Text::TrailPlayOnly.plain());
}

/// What both components share of how the ribbon looks.
struct Look<'a> {
    start_width: &'a mut f32,
    end_width: &'a mut f32,
    width_curve: &'a mut Option<Curve>,
    start_color: &'a mut [f32; 4],
    end_color: &'a mut [f32; 4],
    gradient: &'a mut Option<Gradient>,
    end_cap: &'a mut EndCap,
    /// Its ends meet, so End Cap does nothing.
    looped: bool,
    texture: &'a mut Option<String>,
    texture_mode: &'a mut TextureMode,
    tile_length: &'a mut f32,
    scroll: &'a mut f32,
    blend: &'a mut ParticleBlend,
}

/// The widths and the curve that replaces End Width, the colours and the
/// gradient that replaces them, End Cap, the texture with how it lies, and Blend.
fn style(ui: &mut egui::Ui, look: Look, assets: Option<&AssetStore>) {
    let start = Text::RibbonStartWidth;
    number(ui, start, look.start_width, 0.01, WIDTH, false, "");
    ui.add_enabled_ui(look.width_curve.is_none(), |ui| {
        let end = Text::RibbonEndWidth;
        number(ui, end, look.end_width, 0.01, WIDTH, false, "");
    })
    .response
    .on_disabled_hover_text(Text::RibbonWidthCurveOverrides.plain());
    if let Some(on) = switch(
        ui,
        look.width_curve.is_some(),
        Text::RibbonWidthCurve,
        Text::RibbonWidthCurveTip,
    ) {
        *look.width_curve = on.then(|| starting_curve(*look.start_width, *look.end_width));
    }
    if let Some(curve) = look.width_curve {
        let before = curve.clone();
        curve_field_within(
            ui,
            Text::RibbonWidthMultiplier.plain(),
            curve,
            CurveLimits {
                time: (0.0, 1.0),
                value: WIDTH_CURVE.into_inner(),
            },
            Text::RibbonWidthMultiplierTip,
        );
        if *curve != before {
            component_field::note(ui, Text::RibbonWidthCurve);
        }
        if let Some(problem) = curve_problem(*look.start_width, *look.end_width, curve) {
            component_field::warn(ui, problem);
        }
    }
    ui.add_enabled_ui(look.gradient.is_none(), |ui| {
        for (label, value) in [
            (Text::RibbonStartColor, &mut *look.start_color),
            (Text::RibbonEndColor, &mut *look.end_color),
        ] {
            // The colour button can round a value it only draws; keep the
            // stored colour unless the creator changed it.
            let mut edited = *value;
            if color(ui, label, &mut edited) {
                *value = edited.map(|channel| channel.clamp(0.0, 1.0));
            }
        }
    })
    .response
    .on_disabled_hover_text(Text::RibbonGradientOverrides.plain());
    if let Some(on) = switch(
        ui,
        look.gradient.is_some(),
        Text::RibbonUseGradient,
        Text::RibbonUseGradientTip,
    ) {
        // A new gradient looks as the two colours did.
        *look.gradient = on.then(|| Gradient::between(*look.start_color, *look.end_color));
    }
    if let Some(gradient) = look.gradient {
        let before = gradient.clone();
        gradient_field(
            ui,
            Text::Gradient.plain(),
            gradient,
            Text::RibbonGradientTip,
        );
        if *gradient != before {
            component_field::note(ui, Text::Gradient);
        }
    }
    ui.add_enabled_ui(!look.looped, |ui| {
        hinted(ui, Text::RibbonEndCapTip, |ui| {
            choice(ui, Text::RibbonEndCap, look.end_cap, false, &CAPS)
        });
    })
    .response
    .on_disabled_hover_text(Text::RibbonEndCapLooped.plain());
    let words = (Text::UiTexture, Text::RibbonTextureTip);
    texture_row(ui, look.texture, assets, false, words);
    if look.texture.is_some() {
        hinted(ui, Text::RibbonTextureModeTip, |ui| {
            choice(
                ui,
                Text::RibbonTextureMode,
                look.texture_mode,
                false,
                &MODES,
            )
        });
        if *look.texture_mode == TextureMode::Tile {
            hinted(ui, Text::RibbonTileLengthTip, |ui| {
                let label = Text::RibbonTileLength;
                number(ui, label, look.tile_length, 0.01, TILE_LENGTH, false, "")
            });
        }
        hinted(ui, Text::RibbonScrollTip, |ui| {
            number(
                ui,
                Text::RibbonScroll,
                look.scroll,
                0.01,
                SCROLL,
                false,
                " /s",
            )
        });
    }
    choice(ui, Text::ParticleBlend, look.blend, false, &BLENDS);
}

/// A check box row that turns a part on or off. Returns the new
/// state when it changed.
fn switch(ui: &mut egui::Ui, mut on: bool, label: Text, tip: Text) -> Option<bool> {
    let row = ui_kit::checkbox_row(ui, &mut on, label.plain()).on_hover_text(tip.plain());
    #[cfg(test)]
    component_field::remember_test_field(ui, label, row.id);
    row.changed().then(|| {
        component_field::note(ui, label);
        on
    })
}

/// A curve that keeps the look of the two widths, as far as one that
/// multiplies Start Width can. [`curve_problem`] says where it cannot.
fn starting_curve(start: f32, end: f32) -> Curve {
    let values = if start > 0.0 {
        let most = *WIDTH_CURVE.end();
        [1.0, (f64::from(end) / f64::from(start)).min(most)]
    } else if end > 0.0 {
        // It widens as the widths do, once there is a Start Width.
        [0.0, 1.0]
    } else {
        [1.0, 1.0]
    };
    let key = |time, value| CurveKey::new(time, value, CurveEase::Linear);
    Curve {
        keys: vec![key(0.0, values[0]), key(1.0, values[1])],
    }
}

/// Why the curve cannot show the ribbon as its widths would.
fn curve_problem(start: f32, end: f32, curve: &Curve) -> Option<Text> {
    let most = *WIDTH_CURVE.end();
    if start <= 0.0 {
        Some(Text::RibbonWidthCurveNoStart)
    } else if f64::from(end) > f64::from(start) * most && curve.evaluate(1.0) >= most {
        Some(Text::RibbonWidthCurveCapped)
    } else {
        None
    }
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
    fn a_new_width_curve_keeps_the_look_of_the_two_widths() {
        for (start, end) in [(0.5, 0.1), (0.001, 1.0), (2.0, 0.0)] {
            let curve = starting_curve(start, end);
            curve.validate().unwrap();
            assert_eq!(curve_problem(start, end, &curve), None);
            for (time, width) in [(0.0, start), (1.0, end)] {
                let drawn = start * curve.evaluate(time) as f32;
                assert!((drawn - width).abs() < 1e-6, "{start} to {end}: {drawn}");
            }
        }
        // Where a curve cannot, its shape is still one that is saved.
        for (start, end) in [(0.0, 0.7), (0.0, 0.0), (0.001, 10.0)] {
            let curve = starting_curve(start, end);
            curve.validate().unwrap();
            assert!(curve_problem(start, end, &curve).is_some());
        }
    }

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
        let mut line = json!({"id":"beam-line", "enabled":true, "type":"line_renderer",
            "points":[[0,0,0],[0,2,0],[3,2,0]], "use_world_space":true,
            "end_width":0.1, "blend":"additive", "loop":true, "end_cap":"round",
            "texture_mode":"tile", "tile_length":2.0, "scroll":-0.5,
            "gradient":{"alphas":[{"time":0.0,"alpha":1.0},{"time":1.0,"alpha":0.5}]}});
        let replaced = edit(&mut editor, "replace", line.clone());
        assert_eq!(replaced["ok"], true, "{replaced}");
        // The texture is an asset: its edit names the asset revision it saw.
        line["texture"] = json!("rope");
        let refused = edit(&mut editor, "replace", line);
        assert_eq!(refused["ok"], false, "{refused}");
        assert_eq!(refused["error"]["code"], "asset_revision_required");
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
                assert!(line.looped);
                assert_eq!(line.end_cap, EndCap::Round);
                assert_eq!(line.gradient.as_ref().unwrap().alphas[1].alpha, 0.5);
                assert_eq!(line.texture_mode, TextureMode::Tile);
                assert_eq!((line.tile_length, line.scroll), (2.0, -0.5));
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
