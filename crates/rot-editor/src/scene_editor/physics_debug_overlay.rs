//! Scene-only overlay for the exact displayed Play step, and Walkable Ground
//! while editing.
#[path = "nav_overlay.rs"]
mod nav_overlay;

#[path = "nav_paths_overlay.rs"]
mod nav_draw;

use super::{outlines::projected_segment, Projector};
use crate::{behavior_worker::Frame, editor_theme, strings::Text};
use eframe::egui;
use glam::DVec3;
use rot_behavior::physics_debug::{NavArea, Shape, Snapshot};
use rot_scene::physics_settings::{LayerAssignment, PhysicsSettings, LAYER_COUNT};

#[derive(Default)]
pub(in crate::scene_editor::component_workspace) struct Overlay {
    contacts: bool,
    normals: bool,
    sensors: bool,
    joints: bool,
    wheels: bool,
    walkable: bool,
    /// Nav Agent paths in Play, and Navigation Areas.
    pub(in crate::scene_editor::component_workspace) nav_paths: bool,
    /// Each enabled Force Volume's box and push in Play.
    force_volumes: bool,
    selected_only: bool,
    layer: Option<LayerAssignment>,
    generation: u64,
    /// Walkable Ground outside Play.
    preview: nav_overlay::NavOverlay,
    preview_visible: bool,
}

#[cfg(test)]
impl Overlay {
    pub(in crate::scene_editor::component_workspace) fn show_walkable_for_test(&mut self) {
        self.walkable = true;
    }

    /// Whether the editing view draws the outline of the last bake.
    pub(in crate::scene_editor::component_workspace) fn walkable_shown_for_test(&self) -> bool {
        self.walkable && self.preview_visible
    }
}

impl Overlay {
    pub(in crate::scene_editor::component_workspace) fn current_link_bindings(
        &self,
        scene_revision: u64,
        asset_revision: u64,
    ) -> &[rot_behavior::nav_preview::NavLinkBinding] {
        self.preview
            .current((scene_revision, asset_revision))
            .map_or(&[], |preview| preview.link_bindings.as_slice())
    }

    pub(in crate::scene_editor::component_workspace) fn epoch(&self) -> u64 {
        if self.any() {
            self.generation
        } else {
            0
        }
    }

    /// Whether anything is ticked, so Play should sample diagnostics.
    fn any(&self) -> bool {
        self.contacts
            || self.normals
            || self.sensors
            || self.joints
            || self.wheels
            || self.walkable
            || self.nav_paths
            || self.force_volumes
    }

    pub(in crate::scene_editor::component_workspace) fn menu(
        &mut self,
        ui: &mut egui::Ui,
        settings: &PhysicsSettings,
        frame: Option<&Frame>,
        in_play: bool,
    ) {
        ui.menu_button(Text::PhysicsDebugMenu.plain(), |ui| {
            let was_off = self.epoch() == 0;
            ui.checkbox(&mut self.contacts, Text::PhysicsDebugContacts.plain())
                .on_hover_text("Solid circles show blockers. Rings show character-controller hits.");
            ui.checkbox(&mut self.normals, Text::PhysicsDebugNormals.plain())
                .on_hover_text("An arrow points toward the receiving body or character.");
            ui.checkbox(&mut self.sensors, Text::PhysicsDebugSensors.plain())
                .on_hover_text("Diamonds show the center of an overlapping sensor.");
            ui.checkbox(&mut self.joints, Text::PhysicsDebugJoints.plain())
                .on_hover_text("Squares mark the world anchors. A line through the anchor shows the hinge or slider axis.");
            ui.checkbox(&mut self.wheels, Text::PhysicsDebugWheels.plain())
                .on_hover_text(Text::PhysicsDebugWheelsHint.plain());
            ui.checkbox(&mut self.walkable, Text::PhysicsDebugWalkable.plain())
                .on_hover_text(Text::PhysicsDebugWalkableHint.plain());
            ui.checkbox(&mut self.nav_paths, Text::PhysicsDebugNavPaths.plain())
                .on_hover_text(Text::PhysicsDebugNavPathsHint.plain());
            ui.checkbox(&mut self.force_volumes, Text::PhysicsDebugForceVolumes.plain())
                .on_hover_text(Text::PhysicsDebugForceVolumesHint.plain());
            if was_off && self.any() {
                self.generation = self.generation.wrapping_add(1).max(1);
            }
            ui.separator();
            ui.checkbox(&mut self.selected_only, Text::PhysicsDebugSelected.plain());
            if self.layer.is_some_and(|layer| settings.assignment(layer.layer) != Some(layer)) {
                self.layer = None;
            }
            let layer_name = self.layer.and_then(|layer| settings.name(layer.layer));
            ui.horizontal(|ui| {
                ui.label(Text::PhysicsDebugLayer.plain());
                egui::ComboBox::from_id_salt("physics-debug-layer")
                    .selected_text(layer_name.unwrap_or(Text::PhysicsDebugAllLayers.plain()))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.layer, None, Text::PhysicsDebugAllLayers.plain());
                        for layer in 0..LAYER_COUNT as u8 {
                            if let Some(name) = settings.name(layer) {
                                ui.selectable_value(&mut self.layer, settings.assignment(layer), name);
                            }
                        }
                    });
            });
            if self.epoch() != 0 {
                ui.separator();
                if let Some(sample) = self.sample(frame) {
                    ui.label(format!("Physics tick {}", sample.tick));
                    if sample.truncated {
                        ui.label(Text::PhysicsDebugTruncated.plain());
                    }
                } else if in_play {
                    ui.label(Text::PhysicsDebugStep.plain());
                } else {
                    // Walkable Ground works while editing; the rest need Play.
                    if self.walkable
                        && self
                            .preview
                            .outline()
                            .is_some_and(|outline| outline.truncated)
                    {
                        ui.label(Text::PhysicsDebugTruncated.plain());
                    }
                    if self.contacts
                        || self.normals
                        || self.sensors
                        || self.joints
                        || self.wheels
                        || self.force_volumes
                    {
                        ui.label(Text::PhysicsDebugPlay.plain());
                    }
                }
            }
        });
    }

    /// The Game view's frame with Navigation Paths added as debug lines,
    /// while the entry is ticked and the frame has its sample; otherwise
    /// the frame as it is.
    pub(in crate::scene_editor::component_workspace) fn with_nav_paths<'a>(
        &self,
        draw: std::borrow::Cow<'a, rot_scene::SceneDrawFrame>,
        frame: Option<&Frame>,
        palette: &crate::ui_kit::palette::Palette,
    ) -> std::borrow::Cow<'a, rot_scene::SceneDrawFrame> {
        let Some(sample) = self.sample(frame).filter(|_| self.nav_paths) else {
            return draw;
        };
        if sample.nav_paths.is_empty() {
            return draw;
        }
        let mut owned = draw.into_owned();
        let mut shapes = owned
            .debug_shapes()
            .map(|shapes| (**shapes).clone())
            .unwrap_or_default();
        nav_draw::shapes(palette, &sample.nav_paths, &mut shapes.shapes);
        owned.set_debug_shapes(Some(std::sync::Arc::new(shapes)));
        std::borrow::Cow::Owned(owned)
    }

    fn sample<'a>(&self, frame: Option<&'a Frame>) -> Option<&'a Snapshot> {
        let frame = frame?;
        frame.physics_debug.as_deref().filter(|sample| {
            sample.epoch == self.epoch()
                && sample.tick == frame.tick
                && sample.commit_revision == frame.commit_revision
        })
    }

    fn matches_endpoints(
        &self,
        endpoints: &[(Option<&str>, Option<u8>)],
        selection: &std::collections::HashSet<String>,
        settings: &PhysicsSettings,
    ) -> bool {
        let layer = self
            .layer
            .filter(|layer| settings.assignment(layer.layer) == Some(*layer));
        layer.is_none_or(|layer| endpoints.iter().any(|(_, id)| *id == Some(layer.layer)))
            && (!self.selected_only
                || endpoints
                    .iter()
                    .any(|(object, _)| object.is_some_and(|object| selection.contains(object))))
    }

    pub(in crate::scene_editor::component_workspace) fn draw(
        &self,
        ui: &egui::Ui,
        viewport: &rot_render::ViewportInteraction,
        frame: Option<&Frame>,
        settings: &PhysicsSettings,
        selection: &std::collections::HashSet<String>,
        authored_areas: &[NavArea],
    ) {
        let mut projector = Projector::new(viewport);
        projector.rect = viewport.player_content.unwrap_or(viewport.rect);
        let painter = ui.painter().with_clip_rect(projector.rect);
        let palette = editor_theme::colors(ui);
        // The ground a Nav Agent can stand on, under everything else.
        let walkable = |segments: &[[[f64; 3]; 2]]| {
            let stroke = egui::Stroke::new(1.5, palette.axis[2]);
            for [from, to] in segments {
                if let Some(points) =
                    projected_segment(projector, DVec3::from_array(*from), DVec3::from_array(*to))
                {
                    painter.line_segment(points, stroke);
                }
            }
        };
        let Some(sample) = self.sample(frame) else {
            if let Some(outline) = self
                .preview
                .outline()
                .filter(|_| self.walkable && self.preview_visible)
            {
                walkable(&outline.segments);
            }
            if self.nav_paths {
                nav_draw::areas(&painter, projector, palette, authored_areas);
            }
            return;
        };
        if self.nav_paths {
            nav_draw::areas(&painter, projector, palette, &sample.nav_areas);
            nav_draw::paths(&painter, projector, palette, &sample.nav_paths);
        }
        let pair_matches = |shapes: &[Shape; 2]| {
            self.matches_endpoints(
                &shapes
                    .each_ref()
                    .map(|shape| (Some(shape.object.as_str()), Some(shape.layer))),
                selection,
                settings,
            )
        };
        let line = |a, b, color| {
            if let Some(points) = projected_segment(projector, a, b) {
                painter.line_segment(points, egui::Stroke::new(3.5, egui::Color32::BLACK));
                painter.line_segment(points, egui::Stroke::new(1.5, color));
            }
        };
        if self.walkable {
            walkable(&sample.walkable);
        }
        if self.contacts || self.normals {
            for (sweep, contact) in sample
                .contacts
                .iter()
                .map(|c| (false, c))
                .chain(sample.sweeps.iter().map(|c| (true, c)))
            {
                if !pair_matches(&contact.shapes) {
                    continue;
                }
                let color = if sweep {
                    palette.accent
                } else {
                    palette.warning
                };
                let point = DVec3::from_array(contact.point);
                if self.contacts {
                    if let Some((pixel, _)) = projector.screen(point) {
                        if sweep {
                            painter.circle_stroke(
                                pixel,
                                5.0,
                                egui::Stroke::new(4.0, egui::Color32::BLACK),
                            );
                            painter.circle_stroke(pixel, 5.0, egui::Stroke::new(2.0, color));
                        } else {
                            painter.circle_filled(pixel, 5.0, egui::Color32::BLACK);
                            painter.circle_filled(pixel, 3.5, color);
                        }
                    }
                }
                if self.normals {
                    let end = point + DVec3::from_array(contact.normal) * 0.35;
                    line(point, end, color);
                    if let Some([from, to]) = projected_segment(projector, point, end) {
                        if projector.screen(end).is_some() && (to - from).length_sq() > 16.0 {
                            let back = (from - to).normalized() * 7.0;
                            let side = back.rot90() * 0.45;
                            for offset in [back + side, back - side] {
                                painter.line_segment(
                                    [to, to + offset],
                                    egui::Stroke::new(3.5, egui::Color32::BLACK),
                                );
                                painter
                                    .line_segment([to, to + offset], egui::Stroke::new(1.5, color));
                            }
                        }
                    }
                }
            }
        }
        if self.sensors {
            for sensor in &sample.sensors {
                if !pair_matches(&sensor.shapes) {
                    continue;
                }
                if let Some((center, _)) = projector.screen(DVec3::from_array(sensor.center)) {
                    let diamond = [
                        egui::vec2(0.0, -7.0),
                        egui::vec2(7.0, 0.0),
                        egui::vec2(0.0, 7.0),
                        egui::vec2(-7.0, 0.0),
                    ]
                    .map(|offset| center + offset);
                    painter.add(egui::Shape::closed_line(
                        diamond.to_vec(),
                        egui::Stroke::new(4.0, egui::Color32::BLACK),
                    ));
                    painter.add(egui::Shape::closed_line(
                        diamond.to_vec(),
                        egui::Stroke::new(2.0, palette.success),
                    ));
                }
            }
        }
        if self.joints {
            for joint in &sample.joints {
                if !self.matches_endpoints(
                    &[
                        (Some(&joint.owner), joint.layers[0]),
                        (joint.connected.as_deref(), joint.layers[1]),
                    ],
                    selection,
                    settings,
                ) {
                    continue;
                }
                let [a, b] = joint.anchors.map(DVec3::from_array);
                line(a, b, palette.text);
                if let Some(axis) = joint.axis {
                    let offset = DVec3::from_array(axis) * 0.28;
                    line(a - offset, a + offset, palette.text);
                }
                for (size, anchor) in [(12.0, a), (7.0, b)] {
                    if let Some((pixel, _)) = projector.screen(anchor) {
                        let rect = egui::Rect::from_center_size(pixel, egui::Vec2::splat(size));
                        for (width, color) in [(3.5, egui::Color32::BLACK), (1.5, palette.text)] {
                            painter.rect_stroke(
                                rect,
                                0.0,
                                egui::Stroke::new(width, color),
                                egui::StrokeKind::Middle,
                            );
                        }
                    }
                }
            }
        }
        if self.wheels {
            for wheel in &sample.wheels {
                if !self.matches_endpoints(
                    &[(Some(&wheel.object), Some(wheel.layer))],
                    selection,
                    settings,
                ) {
                    continue;
                }
                let [top, bottom] = [wheel.top, wheel.bottom].map(DVec3::from_array);
                // Solid on the ground, faint in the air.
                let color = if wheel.grounded {
                    palette.success
                } else {
                    palette.text.gamma_multiply(0.5)
                };
                line(top, bottom, color);
                if let Some((pixel, _)) = projector.screen(bottom) {
                    painter.circle_filled(pixel, 4.5, egui::Color32::BLACK);
                    painter.circle_filled(pixel, 3.0, color);
                }
            }
        }
        if self.force_volumes {
            for volume in &sample.force_volumes {
                // A volume has no collision layer; Selection Only applies.
                if self.selected_only && !selection.contains(&volume.object) {
                    continue;
                }
                let corners = volume.corners.map(DVec3::from_array);
                for (a, b) in nav_draw::EDGES {
                    line(corners[a], corners[b], palette.accent);
                }
                let push = DVec3::from_array(volume.push);
                if push == DVec3::ZERO {
                    continue;
                }
                // Out to a quarter of the box's diagonal along the push.
                let centre = DVec3::from_array(volume.centre);
                let reach = corners[0].distance(corners[7]) * 0.25;
                let tip = centre + push.normalize() * reach;
                line(centre, tip, palette.accent);
                let back = push.normalize() * (reach * 0.25);
                let side = push.normalize().any_orthonormal_vector() * (reach * 0.12);
                line(tip, tip - back + side, palette.accent);
                line(tip, tip - back - side, palette.accent);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physics_debug_filters_either_endpoint_and_releases_deleted_layer_assignments() {
        let mut settings = PhysicsSettings::default();
        settings.set_layer_name(1, Some("Ground".into())).unwrap();
        let mut overlay = Overlay {
            selected_only: true,
            layer: settings.assignment(1),
            ..Default::default()
        };
        let pair = [(Some("player"), Some(0)), (Some("floor"), Some(1))];
        let selected = |id: &str| [id.to_owned()].into_iter().collect();
        assert!(overlay.matches_endpoints(&pair, &selected("player"), &settings));
        assert!(overlay.matches_endpoints(&pair, &selected("floor"), &settings));
        assert!(!overlay.matches_endpoints(&pair, &selected("other"), &settings));
        assert!(!overlay.matches_endpoints(&pair[..1], &selected("player"), &settings));
        settings.remove_layer(1, 0).unwrap();
        settings.set_layer_name(1, Some("Pickup".into())).unwrap();
        assert!(overlay.matches_endpoints(&pair[..1], &selected("player"), &settings));
        overlay.layer = settings.assignment(1);
        assert!(!overlay.matches_endpoints(&pair[..1], &selected("player"), &settings));
    }
}
