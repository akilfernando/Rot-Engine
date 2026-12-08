//! Component owner markers and selected audio ranges in the authored Scene view.
use super::ComponentWorkspace;
use crate::scene_editor::lighting_viewport;
use crate::strings::Text;
use crate::workspace::{SceneIcon, SceneIcons};
use eframe::egui;
use rot_scene::{
    component_scene::{Component, ComponentScene},
    LightKind,
};
use transform_gizmo_egui::math::DVec3;

const RADIUS: f32 = 11.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Camera,
    Point,
    Spot,
    Directional,
    Audio,
}

impl Kind {
    fn label(self) -> Text {
        self.icon().label()
    }

    fn icon(self) -> SceneIcon {
        match self {
            Self::Camera => SceneIcon::Camera,
            Self::Point => SceneIcon::PointLight,
            Self::Spot => SceneIcon::SpotLight,
            Self::Directional => SceneIcon::DirectionalLight,
            Self::Audio => SceneIcon::AudioSource,
        }
    }
}

struct Guide {
    owner: usize,
    slot: usize,
    kind: Kind,
}

pub(super) struct Guides {
    icons: Vec<Guide>,
    audio_ranges: Vec<(usize, [f32; 2])>,
    /// Audio Reverb Zones and Post Process Volume boxes, outlined while
    /// their object is selected.
    zones: Vec<(usize, ZoneOutline)>,
}

/// A selected zone's shape in its object's space.
#[derive(Clone, Copy)]
enum ZoneOutline {
    Box([f32; 3]),
    Sphere(f32),
}

impl Guides {
    /// The icons of the kinds View Presets -> Scene Icons leaves on.
    fn shown(&self, kinds: SceneIcons) -> impl Iterator<Item = &Guide> {
        self.icons
            .iter()
            .filter(move |guide| kinds.shows(guide.kind.icon()))
    }
}

pub(super) fn guides(
    scene: &ComponentScene,
    rows: &[(usize, usize)],
    parents: &[Option<usize>],
) -> Guides {
    let mut enabled = vec![false; scene.objects.len()];
    let mut guides = Guides {
        icons: Vec::new(),
        audio_ranges: Vec::new(),
        zones: Vec::new(),
    };
    for &(owner, _) in rows {
        let object = &scene.objects[owner];
        enabled[owner] = object.enabled && parents[owner].is_none_or(|id| enabled[id]);
        if !enabled[owner] {
            continue;
        }
        for (slot, component) in object.components.iter().enumerate() {
            if !component.enabled {
                continue;
            }
            let kind = match &component.kind {
                Component::Camera { .. } => Kind::Camera,
                Component::Light { kind, .. } => match kind {
                    LightKind::Point { .. } => Kind::Point,
                    LightKind::Spot { .. } => Kind::Spot,
                    LightKind::Directional { .. } => Kind::Directional,
                },
                Component::AudioSource(source) => {
                    guides
                        .audio_ranges
                        .push((owner, [source.min_distance, source.max_distance]));
                    Kind::Audio
                }
                Component::AudioReverbZone(zone) => {
                    use rot_scene::audio_zone::ZoneShape;
                    let outline = match zone.shape {
                        ZoneShape::Box => ZoneOutline::Box(zone.size),
                        ZoneShape::Sphere => ZoneOutline::Sphere(zone.radius),
                    };
                    guides.zones.push((owner, outline));
                    continue;
                }
                Component::PostProcessVolume(volume) => {
                    if !volume.global {
                        guides.zones.push((owner, ZoneOutline::Box(volume.size)));
                    }
                    continue;
                }
                _ => continue,
            };
            guides.icons.push(Guide { owner, slot, kind });
        }
    }
    guides
}

#[derive(Clone, Copy)]
pub(super) struct Marker {
    owner: usize,
    slot: usize,
    kind: Kind,
    center: egui::Pos2,
    depth: f32,
    distance: f32,
}

impl Marker {
    fn precedes(self, other: Self, scene: &ComponentScene) -> bool {
        self.depth
            .total_cmp(&other.depth)
            .then_with(|| self.distance.total_cmp(&other.distance))
            .then_with(|| {
                scene.objects[self.owner]
                    .id
                    .cmp(&scene.objects[other.owner].id)
            })
            .then_with(|| self.kind.cmp(&other.kind))
            .then_with(|| {
                scene.objects[self.owner].components[self.slot]
                    .id
                    .cmp(&scene.objects[other.owner].components[other.slot].id)
            })
            .is_lt()
    }
}

impl ComponentWorkspace {
    pub(super) fn draw_component_markers(
        &self,
        ui: &egui::Ui,
        viewport: &rot_render::ViewportInteraction,
        accepts_input: bool,
    ) -> Option<Marker> {
        let guides = &self.component_markers;
        let kinds = self.workspace.prefs.scene_icons;
        let show_icons = guides.shown(kinds).next().is_some();
        let show_ranges = !(guides.audio_ranges.is_empty() && guides.zones.is_empty())
            && !self.selection.is_empty();
        if !show_icons && !show_ranges {
            return None;
        }
        let scene = self.session.scene();
        let rect = viewport.rect;
        let clip = rect.intersect(ui.clip_rect());
        let vp = lighting_viewport::view_projection(viewport);
        let painter = ui.painter().with_clip_rect(clip);
        let colors = crate::editor_theme::colors(ui);
        let pointer = (show_icons && accepts_input && viewport.response.contains_pointer())
            .then(|| ui.input(|input| input.pointer.interact_pos()))
            .flatten()
            .filter(|p| clip.contains(*p));
        let transients = self.transient_worlds(&self.preview_world);
        let origin = |owner| {
            let world = transients.get(&owner).unwrap_or(&self.preview_world[owner]);
            DVec3::from_array(world.w_axis.truncate().to_array())
        };
        if show_ranges {
            for &(owner, [near, far]) in &guides.audio_ranges {
                let flags = self.view_flags.get(owner).copied().unwrap_or_default();
                if !flags.hidden && self.selection.contains(&scene.objects[owner].id) {
                    let color = if flags.locked {
                        colors.secondary.gamma_multiply(0.55)
                    } else {
                        colors.accent
                    };
                    let center = origin(owner);
                    range_sphere(&painter, rect, vp, center, near, color);
                    range_sphere(&painter, rect, vp, center, far, color.gamma_multiply(0.55));
                }
            }
            for (owner, zone) in &guides.zones {
                let flags = self.view_flags.get(*owner).copied().unwrap_or_default();
                if !flags.hidden && self.selection.contains(&scene.objects[*owner].id) {
                    let color = if flags.locked {
                        colors.secondary.gamma_multiply(0.55)
                    } else {
                        colors.accent
                    };
                    let world = transients
                        .get(owner)
                        .unwrap_or(&self.preview_world[*owner])
                        .to_cols_array();
                    zone_outline(&painter, rect, vp, world, *zone, color);
                }
            }
        }
        if !show_icons {
            return None;
        }
        let mut winner = None;
        for guide in guides.shown(kinds) {
            let flags = self
                .view_flags
                .get(guide.owner)
                .copied()
                .unwrap_or_default();
            if flags.hidden {
                continue;
            }
            let object = &scene.objects[guide.owner];
            let selected = self.selection.contains(&object.id);
            let center = origin(guide.owner);
            let color = if flags.locked {
                colors.secondary.gamma_multiply(0.55)
            } else if selected {
                colors.accent
            } else {
                colors.text
            };
            let Some((position, depth)) = lighting_viewport::project(rect, vp, center) else {
                continue;
            };
            icon(&painter, position, guide.kind, color, colors.surface);
            if let Some(pointer) = pointer.filter(|_| !flags.locked && clip.contains(position)) {
                let candidate = Marker {
                    owner: guide.owner,
                    slot: guide.slot,
                    kind: guide.kind,
                    center: position,
                    depth,
                    distance: pointer.distance_sq(position),
                };
                if candidate.distance <= RADIUS * RADIUS
                    && winner.is_none_or(|other| candidate.precedes(other, scene))
                {
                    winner = Some(candidate);
                }
            }
        }
        winner
    }

    pub(super) fn show_marker_hover(
        &self,
        ui: &egui::Ui,
        viewport: &rot_render::ViewportInteraction,
        marker: Marker,
    ) -> &str {
        let object = &self.session.scene().objects[marker.owner];
        let colors = crate::editor_theme::colors(ui);
        let painter = ui.painter().with_clip_rect(viewport.rect);
        icon(
            &painter,
            marker.center,
            marker.kind,
            colors.on_accent,
            colors.accent,
        );
        viewport.response.clone().on_hover_ui_at_pointer(|ui| {
            ui.strong(&object.name);
            ui.label(marker.kind.label().plain());
        });
        &object.id
    }
}

fn icon(
    painter: &egui::Painter,
    position: egui::Pos2,
    kind: Kind,
    color: egui::Color32,
    background: egui::Color32,
) {
    let p = |x, y| position + egui::vec2(x, y);
    let stroke = egui::Stroke::new(1.3, color);
    let line = |a, b| painter.line_segment([a, b], stroke);
    let path = |points: &[(f32, f32)], closed| {
        let points = points.iter().map(|&(x, y)| p(x, y)).collect();
        painter.add(if closed {
            egui::Shape::closed_line(points, stroke)
        } else {
            egui::Shape::line(points, stroke)
        });
    };
    painter.circle_filled(position, RADIUS, background);
    match kind {
        Kind::Camera => {
            path(&[(-6., -3.), (1., -3.), (1., 3.), (-6., 3.)], true);
            path(&[(1., -1.), (6., -4.), (6., 4.), (1., 1.)], false);
        }
        Kind::Point => {
            painter.circle_stroke(position, 3.0, stroke);
            for direction in [egui::Vec2::X, egui::Vec2::Y, -egui::Vec2::X, -egui::Vec2::Y] {
                line(position + 4.5 * direction, position + 7.0 * direction);
            }
        }
        Kind::Spot => {
            path(&[(-1., -5.), (1., -5.), (6., 5.), (-6., 5.)], true);
            line(p(0., -3.), p(0., 3.));
        }
        Kind::Directional => {
            for x in [-4., 0., 4.] {
                line(p(x, -5.), p(x, 4.));
                path(&[(x - 1.5, 2.), (x, 4.), (x + 1.5, 2.)], false);
            }
        }
        Kind::Audio => {
            path(
                &[
                    (-6., -2.),
                    (-3., -2.),
                    (0.5, -5.),
                    (0.5, 5.),
                    (-3., 2.),
                    (-6., 2.),
                ],
                true,
            );
            path(&[(3.5, -3.5), (5.5, 0.), (3.5, 3.5)], false);
        }
    }
}
/// A zone's box edges, or its sphere's three circles, in the object's space.
fn zone_outline(
    painter: &egui::Painter,
    rect: egui::Rect,
    vp: transform_gizmo_egui::math::DMat4,
    world: [f64; 16],
    zone: ZoneOutline,
    color: egui::Color32,
) {
    let world = transform_gizmo_egui::math::DMat4::from_cols_array(&world);
    let stroke = egui::Stroke::new(1.0, color);
    let line = |a: DVec3, b: DVec3| {
        let (a, b) = (world.transform_point3(a), world.transform_point3(b));
        if let Some(points) = lighting_viewport::segment(rect, vp, a, b) {
            painter.line_segment(points, stroke);
        }
    };
    match zone {
        ZoneOutline::Box(size) => {
            let half = DVec3::from_array(size.map(f64::from)) * 0.5;
            let corner = |i: u8| {
                DVec3::new(
                    if i & 1 == 0 { -half.x } else { half.x },
                    if i & 2 == 0 { -half.y } else { half.y },
                    if i & 4 == 0 { -half.z } else { half.z },
                )
            };
            for i in 0..8u8 {
                for bit in [1, 2, 4] {
                    if i & bit == 0 {
                        line(corner(i), corner(i | bit));
                    }
                }
            }
        }
        ZoneOutline::Sphere(radius) => {
            let radius = f64::from(radius);
            for (x, y) in [
                (DVec3::X, DVec3::Y),
                (DVec3::X, DVec3::Z),
                (DVec3::Y, DVec3::Z),
            ] {
                let point = |step: u32| {
                    let angle = std::f64::consts::TAU * f64::from(step) / 48.0;
                    radius * (x * angle.cos() + y * angle.sin())
                };
                for step in 0..48 {
                    line(point(step), point(step + 1));
                }
            }
        }
    }
}

fn range_sphere(
    painter: &egui::Painter,
    rect: egui::Rect,
    vp: transform_gizmo_egui::math::DMat4,
    center: DVec3,
    radius: f32,
    color: egui::Color32,
) {
    let radius = f64::from(radius);
    let stroke = egui::Stroke::new(1.0, color);
    for (x, y) in [
        (DVec3::X, DVec3::Y),
        (DVec3::X, DVec3::Z),
        (DVec3::Y, DVec3::Z),
    ] {
        let circle = |step| {
            let angle = std::f64::consts::TAU * f64::from(step) / 48.0;
            center + radius * (x * angle.cos() + y * angle.sin())
        };
        let mut previous = circle(0);
        for step in 1..=48 {
            let next = circle(step);
            if let Some(points) = lighting_viewport::segment(rect, vp, previous, next) {
                painter.line_segment(points, stroke);
            }
            previous = next;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene() -> ComponentScene {
        use rot_scene::{
            component_audio::AudioSource,
            component_scene::{ComponentInstance, ObjectNode},
            Scene, Session, Transform,
        };
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("markers")).unwrap()).unwrap();
        let object = |id: &str, parent: Option<&str>, enabled, components| ObjectNode {
            id: id.into(),
            name: id.into(),
            parent: parent.map(str::to_owned),
            enabled,
            transform: Transform::default(),
            components,
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
        };
        let component = |id: &str, enabled, kind| ComponentInstance {
            id: id.into(),
            enabled,
            kind,
        };
        let audio =
            |id, enabled| component(id, enabled, Component::AudioSource(AudioSource::default()));
        scene.objects = vec![
            object(
                "z",
                None,
                true,
                vec![component(
                    "lens",
                    true,
                    Component::Camera {
                        output: None,
                        view: serde_json::from_value(serde_json::json!({
                            "type": "transform_perspective", "vertical_fov_degrees": 45.0
                        }))
                        .unwrap(),
                        priority: 0,
                    },
                )],
            ),
            object(
                "a",
                None,
                true,
                vec![
                    audio("second", true),
                    audio("first", true),
                    component(
                        "point",
                        true,
                        Component::Light {
                            color: [1.0; 3],
                            intensity: 1.0,
                            kind: LightKind::Point {
                                range: 8.0,
                                shadow: Default::default(),
                            },
                        },
                    ),
                    audio("disabled", false),
                ],
            ),
            object("disabled-root", None, false, vec![]),
            object(
                "disabled-child",
                Some("disabled-root"),
                true,
                vec![audio("child-audio", true)],
            ),
        ];
        scene
    }

    #[test]
    fn marker_guides_keep_only_components_below_enabled_ancestors() {
        let scene = scene();
        let guides = guides(
            &scene,
            &[(0, 0), (1, 0), (2, 0), (3, 1)],
            &[None, None, None, Some(2)],
        );
        assert_eq!(guides.audio_ranges.len(), 2);
        assert_eq!(
            guides
                .icons
                .iter()
                .map(|guide| (guide.owner, guide.slot, guide.kind))
                .collect::<Vec<_>>(),
            [
                (0, 0, Kind::Camera),
                (1, 0, Kind::Audio),
                (1, 1, Kind::Audio),
                (1, 2, Kind::Point)
            ],
        );
    }

    #[test]
    fn icon_kinds_switched_off_are_neither_drawn_nor_hovered() {
        let scene = scene();
        let guides = guides(
            &scene,
            &[(0, 0), (1, 0), (2, 0), (3, 1)],
            &[None, None, None, Some(2)],
        );
        let kinds = |icons: SceneIcons| {
            guides
                .shown(icons)
                .map(|guide| (guide.owner, guide.slot, guide.kind))
                .collect::<Vec<_>>()
        };
        let mut lights_off = SceneIcons::ALL;
        lights_off.set(SceneIcon::PointLight, false);
        assert_eq!(
            kinds(lights_off),
            [
                (0, 0, Kind::Camera),
                (1, 0, Kind::Audio),
                (1, 1, Kind::Audio)
            ]
        );
        let mut cameras_only = SceneIcons::NONE;
        cameras_only.set(SceneIcon::Camera, true);
        assert_eq!(kinds(cameras_only), [(0, 0, Kind::Camera)]);
        assert!(kinds(SceneIcons::NONE).is_empty());
        assert_eq!(kinds(SceneIcons::ALL).len(), 4);
        // Every drawn kind has its own tick.
        for kind in [
            Kind::Camera,
            Kind::Point,
            Kind::Spot,
            Kind::Directional,
            Kind::Audio,
        ] {
            assert!(SceneIcon::ALL.contains(&kind.icon()));
        }
    }

    #[test]
    fn marker_overlap_uses_depth_then_distance_then_stable_owner_and_component() {
        let scene = scene();
        let marker = |owner, slot, kind, depth, distance| Marker {
            owner,
            slot,
            kind,
            depth,
            distance,
            center: egui::Pos2::ZERO,
        };
        let camera = marker(0, 0, Kind::Camera, 0.5, 1.0);
        let light = marker(1, 2, Kind::Point, 0.5, 1.0);
        let first = marker(1, 1, Kind::Audio, 0.5, 1.0);
        let second = marker(1, 0, Kind::Audio, 0.5, 1.0);
        for candidates in [
            [camera, second, light, first],
            [first, light, second, camera],
        ] {
            let winner = candidates
                .into_iter()
                .reduce(|a, b| if a.precedes(b, &scene) { a } else { b })
                .unwrap();
            assert_eq!((winner.owner, winner.slot), (1, 2));
        }
        assert!(first.precedes(second, &scene));
        assert!(marker(0, 0, Kind::Camera, 0.5, 0.0).precedes(light, &scene));
        assert!(marker(0, 0, Kind::Camera, 0.2, 10.0).precedes(light, &scene));
    }
}
