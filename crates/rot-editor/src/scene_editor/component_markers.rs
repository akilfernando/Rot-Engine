//! Component owner markers, selected audio ranges, the shapes of
//! selected zones, Force Volumes and Navigation Obstacles, Look At limits,
//! what a selected agent's Can See nodes cover,
//! and every enabled Path's line in the authored Scene view.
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

#[path = "ai_overlay.rs"]
pub(in crate::scene_editor::component_workspace) mod ai_overlay;

const RADIUS: f32 = 11.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Camera,
    Point,
    Spot,
    Directional,
    Audio,
    Area,
    /// A Lens Flare on an object without a light, whose icon it would share.
    Flare,
    Light2d,
    Decal,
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
            Self::Area => SceneIcon::AreaLight,
            Self::Directional => SceneIcon::DirectionalLight,
            Self::Flare => SceneIcon::LensFlare,
            Self::Light2d => SceneIcon::Light2d,
            Self::Decal => SceneIcon::Decal,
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
    /// Audio Reverb Zones, Post Process Volume boxes and Navigation
    /// Obstacles, outlined while their object is selected.
    outlines: Vec<(usize, Outline)>,
    /// Enabled Paths, drawn whether or not their object is selected.
    paths: Vec<PathGuide>,
    /// Shapes a camera names, drawn while the camera's object is selected.
    linked: Vec<Linked>,
    /// World Parts, drawn whether or not their object is selected.
    parts: Vec<(usize, rot_scene::world_part::WorldPart)>,
}

#[cfg(test)]
impl Guides {
    /// The least and greatest distance of each audio range, by object row.
    pub(super) fn audio_ranges(&self) -> &[(usize, [f32; 2])] {
        &self.audio_ranges
    }
}

/// A shape that belongs to a camera but is placed by another object.
#[derive(Clone, Debug, PartialEq)]
enum Linked {
    /// Confine To: the box, in the box object's space.
    Confine {
        camera: usize,
        object: usize,
        half: DVec3,
    },
    /// A 2D follow's Level Bounds: a rectangle on the camera's right and up
    /// axes, at the depth of its target, or one unit ahead without one.
    Bounds {
        camera: usize,
        target: Option<usize>,
        min: [f64; 2],
        max: [f64; 2],
    },
}

impl Linked {
    fn camera(&self) -> usize {
        match *self {
            Self::Confine { camera, .. } | Self::Bounds { camera, .. } => camera,
        }
    }

    /// The outline and the world matrix to draw it with, from objects'
    /// world matrices, as column arrays.
    fn place(&self, world: impl Fn(usize) -> [f64; 16]) -> (Outline, [f64; 16]) {
        use transform_gizmo_egui::math::{DMat4, DQuat};
        let world = |index| DMat4::from_cols_array(&world(index));
        match *self {
            Self::Confine { object, half, .. } => (
                Outline::Box {
                    center: DVec3::ZERO,
                    half,
                },
                world(object).to_cols_array(),
            ),
            Self::Bounds {
                camera,
                target,
                min,
                max,
            } => {
                let (_, rotation, eye) = world(camera).to_scale_rotation_translation();
                let rotation = rotation.normalize();
                let forward = rotation * -DVec3::Z;
                let depth = target.map_or(eye.dot(forward) + 1.0, |target| {
                    world(target).w_axis.truncate().dot(forward)
                });
                let centre = [(min[0] + max[0]) * 0.5, (min[1] + max[1]) * 0.5];
                (
                    Outline::Box {
                        center: DVec3::new(centre[0], centre[1], -depth),
                        half: DVec3::new((max[0] - min[0]) * 0.5, (max[1] - min[1]) * 0.5, 0.0),
                    },
                    DMat4::from_quat(DQuat::from_xyzw(
                        rotation.x, rotation.y, rotation.z, rotation.w,
                    ))
                    .to_cols_array(),
                )
            }
        }
    }
}

/// One Path: its object, its points' objects and the measured line.
struct PathGuide {
    owner: usize,
    points: Vec<usize>,
    path: rot_scene::path::Path,
    cache: rot_scene::path::PathCache,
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
        outlines: Vec::new(),
        paths: Vec::new(),
        linked: Vec::new(),
        parts: Vec::new(),
    };
    let index_of = |id: &str| scene.objects.iter().position(|object| object.id == id);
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
            if let Component::Camera { view, .. } = &component.kind {
                if let Some((confine, object)) = view
                    .confine()
                    .and_then(|confine| Some((confine, index_of(&confine.object)?)))
                {
                    guides.linked.push(Linked::Confine {
                        camera: owner,
                        object,
                        half: DVec3::from_array(confine.size.map(f64::from)) * 0.5,
                    });
                }
                if let rot_scene::component_scene::CameraView::Transform(lens) = view {
                    if let Some((follow, bounds)) = lens
                        .follow()
                        .and_then(|follow| Some((follow, follow.bounds?)))
                    {
                        guides.linked.push(Linked::Bounds {
                            camera: owner,
                            target: index_of(&follow.target),
                            min: bounds.min.map(f64::from),
                            max: bounds.max.map(f64::from),
                        });
                    }
                }
            }
            let kind = match &component.kind {
                Component::Camera { .. } => Kind::Camera,
                Component::Light { kind, .. } => match kind {
                    LightKind::Point { .. } => Kind::Point,
                    LightKind::Spot { .. } => Kind::Spot,
                    LightKind::Area { .. } => Kind::Area,
                    LightKind::Directional { .. } => Kind::Directional,
                },
                Component::AudioSource(source) => {
                    guides
                        .audio_ranges
                        .push((owner, [source.min_distance, source.max_distance]));
                    Kind::Audio
                }
                Component::AudioReverbZone(zone) => {
                    guides.outlines.push((owner, Outline::zone(zone)));
                    continue;
                }
                Component::PostProcessVolume(volume) => {
                    if !volume.global {
                        let half = DVec3::from_array(volume.size.map(f64::from)) * 0.5;
                        let center = DVec3::ZERO;
                        guides.outlines.push((owner, Outline::Box { center, half }));
                    }
                    continue;
                }
                Component::LightProbeVolume(volume) => {
                    let half = DVec3::from_array(volume.size.map(f64::from)) * 0.5;
                    let center = DVec3::ZERO;
                    guides.outlines.push((owner, Outline::Box { center, half }));
                    continue;
                }
                // Drawn while its object is selected, like a volume.
                Component::CameraArea(area) => {
                    let half = DVec3::from_array(area.size.map(f64::from)) * 0.5;
                    let center = DVec3::ZERO;
                    guides.outlines.push((owner, Outline::Box { center, half }));
                    continue;
                }
                Component::NavObstacle(obstacle) => {
                    guides.outlines.push((owner, Outline::obstacle(obstacle)));
                    continue;
                }
                // Its box, and an arrow from the middle along the push.
                Component::ForceVolume(volume) => {
                    let size = DVec3::from_array(volume.size.map(f64::from));
                    let center = DVec3::ZERO;
                    let half = size * 0.5;
                    guides.outlines.push((owner, Outline::Box { center, half }));
                    let force = DVec3::from_array(volume.force.map(f64::from));
                    if force != DVec3::ZERO {
                        guides
                            .outlines
                            .push((owner, Outline::Arrow { half, force }));
                    }
                    continue;
                }
                Component::WindZone(zone) => {
                    let outlines = crate::scene_editor::component_wind_zone::outlines(zone);
                    guides
                        .outlines
                        .extend(outlines.map(|outline| (owner, outline)));
                    continue;
                }
                // The source it fades by, unless a Directional light gives it.
                Component::LensFlare(flare) => {
                    let mut lights = (object.components.iter())
                        .filter(|part| part.enabled)
                        .filter_map(|part| match &part.kind {
                            Component::Light { kind, .. } => Some(kind),
                            _ => None,
                        });
                    let light = lights.next();
                    if !light.is_some_and(LightKind::is_directional) && flare.source_radius > 0.0 {
                        let radius = f64::from(flare.source_radius);
                        guides.outlines.push((owner, Outline::Sphere { radius }));
                    }
                    if light.is_some() {
                        continue;
                    }
                    Kind::Flare
                }
                Component::Light2d(light) => {
                    if light.kind == rot_scene::light_2d::Light2dKind::Point {
                        guides.outlines.push((
                            owner,
                            Outline::Disc {
                                radii: [light.inner_radius, light.outer_radius].map(f64::from),
                                angle: f64::from(light.angle).to_radians(),
                            },
                        ));
                    }
                    Kind::Light2d
                }
                Component::Decal(_) => Kind::Decal,
                Component::LookAt(look) => {
                    guides.outlines.push((owner, Outline::look_at(look)));
                    continue;
                }
                Component::BehaviorTree(tree) => {
                    let sights = ai_overlay::sights(tree).map(|sight| (owner, sight));
                    guides.outlines.extend(sights);
                    continue;
                }
                Component::WorldPart(part) => {
                    guides.parts.push((owner, part.clone()));
                    continue;
                }
                // Its points are found once every object's switch is known.
                Component::Path(path) => {
                    guides.paths.push(PathGuide {
                        owner,
                        points: Vec::new(),
                        path: *path,
                        cache: Default::default(),
                    });
                    continue;
                }
                _ => continue,
            };
            guides.icons.push(Guide { owner, slot, kind });
        }
    }
    for guide in &mut guides.paths {
        guide.points = rot_scene::path::point_indices(guide.owner, parents, &enabled);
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
        let guides = self.shown_markers();
        let kinds = self.workspace.prefs.scene_icons;
        let show_icons = guides.shown(kinds).next().is_some();
        let show_ranges = !(guides.audio_ranges.is_empty()
            && guides.outlines.is_empty()
            && guides.linked.is_empty())
            && !self.selection.is_empty();
        if !show_icons && !show_ranges && guides.paths.is_empty() && guides.parts.is_empty() {
            return None;
        }
        let scene = self.shown_scene();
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
        for (owner, part) in &guides.parts {
            let flags = self.view_flags.get(*owner).copied().unwrap_or_default();
            if flags.hidden {
                continue;
            }
            let selected = self.selection.contains(&scene.objects[*owner].id);
            let color = if flags.locked {
                colors.secondary.gamma_multiply(0.55)
            } else if selected {
                colors.accent
            } else {
                colors.text.gamma_multiply(0.6)
            };
            let world = transients.get(owner).unwrap_or(&self.preview_world[*owner]);
            let world = world.to_cols_array();
            let name = part.scene.as_deref().unwrap_or(&scene.objects[*owner].name);
            super::component_world_part::draw(
                &painter, rect, vp, world, part, name, selected, color,
            );
        }
        for guide in &guides.paths {
            let flags = self
                .view_flags
                .get(guide.owner)
                .copied()
                .unwrap_or_default();
            if flags.hidden {
                continue;
            }
            let selected = self.selection.contains(&scene.objects[guide.owner].id)
                || guide
                    .points
                    .iter()
                    .any(|point| self.selection.contains(&scene.objects[*point].id));
            let color = if flags.locked {
                colors.secondary.gamma_multiply(0.55)
            } else if selected {
                colors.accent
            } else {
                colors.text
            };
            let points = guide.points.iter().map(|&point| origin(point));
            let drawn = draw_path(&painter, rect, vp, guide, points.clone(), color);
            #[cfg(test)]
            {
                let points = points.map(|point| glam::DVec3::from_array(point.to_array()));
                let line: Vec<[f64; 3]> = guide
                    .cache
                    .table_of(points, guide.path)
                    .map(|table| table.polyline().map(|point| point.to_array()).collect())
                    .unwrap_or_default();
                ui.ctx().data_mut(|data| {
                    let key = egui::Id::unique(DRAWN_PATH).with(guide.owner);
                    data.insert_temp(key, (drawn, line));
                });
            }
            let _ = drawn;
        }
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
            for (owner, outline) in &guides.outlines {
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
                    outline.draw(&painter, rect, vp, world, color);
                }
            }
            for linked in &guides.linked {
                let camera = linked.camera();
                let flags = self.view_flags.get(camera).copied().unwrap_or_default();
                if flags.hidden || !self.selection.contains(&scene.objects[camera].id) {
                    continue;
                }
                let (outline, world) = linked.place(|index| {
                    transients
                        .get(&index)
                        .unwrap_or(&self.preview_world[index])
                        .to_cols_array()
                });
                let color = colors.accent.gamma_multiply(0.75);
                outline.draw(&painter, rect, vp, world, color);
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
        // A lit panel and the light falling from it.
        Kind::Area => {
            path(&[(-6., -5.), (6., -5.), (6., -2.), (-6., -2.)], true);
            for x in [-4., 0., 4.] {
                line(p(x, 0.5), p(x * 1.3, 5.));
            }
        }
        Kind::Directional => {
            for x in [-4., 0., 4.] {
                line(p(x, -5.), p(x, 4.));
                path(&[(x - 1.5, 2.), (x, 4.), (x + 1.5, 2.)], false);
            }
        }
        // A bright middle and two of its ghosts.
        Kind::Flare => {
            path(
                &[
                    (-3., -7.),
                    (-2., -4.),
                    (1., -3.),
                    (-2., -2.),
                    (-3., 1.),
                    (-4., -2.),
                    (-7., -3.),
                    (-4., -4.),
                ],
                true,
            );
            for (x, y, half) in [(2., 2., 1.), (5., 5., 2.)] {
                path(
                    &[(x - half, y), (x, y - half), (x + half, y), (x, y + half)],
                    true,
                );
            }
        }
        // A lamp and the light it throws on a flat picture.
        Kind::Light2d => {
            painter.circle_stroke(position + egui::vec2(-3.0, 0.0), 2.5, stroke);
            path(&[(6., -6.), (6., 6.)], false);
            for y in [-3., 0., 3.] {
                line(p(1., y * 0.5), p(4., y));
            }
        }
        // A mark thrown down onto a slab.
        Kind::Decal => {
            path(&[(0., -1.), (7., 2.5), (0., 6.), (-7., 2.5)], true);
            path(&[(0., 1.), (3., 2.5), (0., 4.), (-3., 2.5)], true);
            line(p(0., -7.), p(0., -2.5));
            path(&[(-1.5, -4.5), (0., -2.5), (1.5, -4.5)], false);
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
/// A shape in its object's space, drawn while the object is selected.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::scene_editor) enum Outline {
    Box {
        center: DVec3,
        half: DVec3,
    },
    /// Three circles about the object's origin.
    Sphere {
        radius: f64,
    },
    /// Upright along the object's Y axis.
    Cylinder {
        center: DVec3,
        radius: f64,
        half_height: f64,
    },
    /// From the object's origin along `force` in its own axes, turned but
    /// not scaled by the object, out to the face of a box of `half` size.
    Arrow {
        half: DVec3,
        force: DVec3,
    },
    /// What a Can See node covers: a wedge on the ground plane at the eye.
    Sight(ai_overlay::Sight),
    /// The directions a Look At may turn its bone to, from the bone's
    /// pose, half a metre long whatever the bone's scale.
    Limits {
        forward: DVec3,
        up: DVec3,
        /// Left-right and up-down, in radians.
        limits: [f64; 2],
    },
    /// What a Light 2D covers in its object's XY plane, whatever its scale:
    /// a cone of `angle` radians around up, full inside the first radius.
    Disc {
        radii: [f64; 2],
        angle: f64,
    },
}

/// Metres the Look At limits reach from the bone.
const LIMIT_LENGTH: f64 = 0.5;

impl Outline {
    fn zone(zone: &rot_scene::audio_zone::AudioReverbZone) -> Self {
        use rot_scene::audio_zone::ZoneShape;
        match zone.shape {
            ZoneShape::Box => Self::Box {
                center: DVec3::ZERO,
                half: DVec3::from_array(zone.size.map(f64::from)) * 0.5,
            },
            ZoneShape::Sphere => Self::Sphere {
                radius: f64::from(zone.radius),
            },
        }
    }

    fn obstacle(obstacle: &rot_scene::navigation::NavObstacle) -> Self {
        use rot_scene::navigation::ObstacleShape;
        let center = DVec3::from_array(obstacle.center.map(f64::from));
        match obstacle.shape {
            ObstacleShape::Box => Self::Box {
                center,
                half: DVec3::from_array(obstacle.size.map(f64::from)) * 0.5,
            },
            ObstacleShape::Cylinder => Self::Cylinder {
                center,
                radius: f64::from(obstacle.radius),
                half_height: f64::from(obstacle.height) * 0.5,
            },
        }
    }

    fn look_at(look: &rot_scene::look_at::LookAt) -> Self {
        let axis = |vector: [f64; 3]| DVec3::new(vector[0], vector[1], vector[2]);
        Self::Limits {
            forward: axis(look.forward_axis.vector()),
            up: axis(look.forward_axis.up()),
            limits: [
                f64::from(look.left_right_limit).to_radians(),
                f64::from(look.up_down_limit).to_radians(),
            ],
        }
    }

    /// The segments of the outline in the object's space.
    fn segments(&self) -> Vec<(DVec3, DVec3)> {
        const STEPS: u32 = 48;
        let circle = |center: DVec3, x: DVec3, y: DVec3, radius: f64| {
            let point = move |step: u32| {
                let angle = std::f64::consts::TAU * f64::from(step) / f64::from(STEPS);
                center + radius * (x * angle.cos() + y * angle.sin())
            };
            (0..STEPS).map(move |step| (point(step), point(step + 1)))
        };
        match *self {
            Self::Box { center, half } => {
                let corner = |i: u8| {
                    center
                        + DVec3::new(
                            if i & 1 == 0 { -half.x } else { half.x },
                            if i & 2 == 0 { -half.y } else { half.y },
                            if i & 4 == 0 { -half.z } else { half.z },
                        )
                };
                (0..8u8)
                    .flat_map(|i| {
                        [1, 2, 4]
                            .into_iter()
                            .filter(move |bit| i & bit == 0)
                            .map(move |bit| (corner(i), corner(i | bit)))
                    })
                    .collect()
            }
            Self::Sphere { radius } => [
                (DVec3::X, DVec3::Y),
                (DVec3::X, DVec3::Z),
                (DVec3::Y, DVec3::Z),
            ]
            .into_iter()
            .flat_map(|(x, y)| circle(DVec3::ZERO, x, y, radius))
            .collect(),
            Self::Cylinder {
                center,
                radius,
                half_height,
            } => {
                let rise = DVec3::Y * half_height;
                let mut segments: Vec<_> = [center - rise, center + rise]
                    .into_iter()
                    .flat_map(|ring| circle(ring, DVec3::X, DVec3::Z, radius))
                    .collect();
                for side in [DVec3::X, DVec3::Z, -DVec3::X, -DVec3::Z] {
                    let foot = center + side * radius;
                    segments.push((foot - rise, foot + rise));
                }
                segments
            }
            // Drawn in the world by `draw`.
            Self::Arrow { .. } | Self::Sight(_) => Vec::new(),
            Self::Disc { radii, angle } => {
                let whole = angle >= std::f64::consts::TAU;
                let point = |radius: f64, part: f64| {
                    let turn = angle * (part - 0.5);
                    radius * (DVec3::Y * turn.cos() + DVec3::X * turn.sin())
                };
                let mut segments: Vec<_> = (radii.into_iter().filter(|radius| *radius > 0.0))
                    .flat_map(|radius| {
                        (0..STEPS).map(move |step| {
                            let part = |step: u32| f64::from(step) / f64::from(STEPS);
                            (point(radius, part(step)), point(radius, part(step + 1)))
                        })
                    })
                    .collect();
                if !whole {
                    let sides = [0.0, 1.0].map(|part| (DVec3::ZERO, point(radii[1], part)));
                    segments.extend(sides);
                }
                segments
            }
            Self::Limits {
                forward,
                up,
                limits: [across, tilt],
            } => {
                const STEPS: u32 = 16;
                let side = up.cross(forward);
                // A turn left-right, then up-down, from the forward axis.
                let toward = |left: f64, rise: f64| {
                    (forward * left.cos() + side * left.sin()) * rise.cos() + up * rise.sin()
                };
                let along = |from: (f64, f64), to: (f64, f64)| {
                    let point = move |step: u32| {
                        let part = f64::from(step) / f64::from(STEPS);
                        toward(
                            from.0 + (to.0 - from.0) * part,
                            from.1 + (to.1 - from.1) * part,
                        )
                    };
                    (0..STEPS).map(move |step| (point(step), point(step + 1)))
                };
                let corners = [
                    (-across, -tilt),
                    (across, -tilt),
                    (across, tilt),
                    (-across, tilt),
                ];
                let mut segments: Vec<_> = (0..4)
                    .flat_map(|corner| along(corners[corner], corners[(corner + 1) % 4]))
                    .collect();
                segments.extend(
                    corners
                        .iter()
                        .map(|&(left, rise)| (DVec3::ZERO, toward(left, rise))),
                );
                segments.push((DVec3::ZERO, forward * 1.2));
                segments
            }
        }
    }

    /// An arrow's segments in the world, given the object's world matrix.
    fn arrow(
        world: transform_gizmo_egui::math::DMat4,
        half: DVec3,
        force: DVec3,
    ) -> Vec<(DVec3, DVec3)> {
        let axes = [world.x_axis, world.y_axis, world.z_axis].map(|axis| axis.truncate());
        let scale = DVec3::new(axes[0].length(), axes[1].length(), axes[2].length());
        let turn = |local: DVec3| {
            axes[0].normalize_or_zero() * local.x
                + axes[1].normalize_or_zero() * local.y
                + axes[2].normalize_or_zero() * local.z
        };
        let along = turn(force).normalize_or_zero();
        let local = force.normalize_or_zero();
        // How far the box reaches along the arrow, in the world.
        let reach = (local.abs() * half * scale).element_sum().max(0.05);
        let from = world.w_axis.truncate();
        let to = from + along * reach;
        let side = along.any_orthonormal_vector() * reach * 0.15;
        let back = to - along * reach * 0.25;
        vec![(from, to), (to, back + side), (to, back - side)]
    }

    fn draw(
        &self,
        painter: &egui::Painter,
        rect: egui::Rect,
        vp: transform_gizmo_egui::math::DMat4,
        world: [f64; 16],
        color: egui::Color32,
    ) {
        let world = transform_gizmo_egui::math::DMat4::from_cols_array(&world);
        let world = match self {
            Self::Disc { .. } => {
                let up = world.y_axis.truncate().normalize_or_zero();
                let normal = world.x_axis.truncate().cross(up).normalize_or_zero();
                let axis = |axis: DVec3| axis.extend(0.0);
                transform_gizmo_egui::math::DMat4::from_cols(
                    axis(up.cross(normal)),
                    axis(up),
                    axis(normal),
                    world.w_axis,
                )
            }
            _ => world,
        };
        let stroke = egui::Stroke::new(1.0, color);
        if let Self::Arrow { half, force } = *self {
            for (a, b) in Self::arrow(world, half, force) {
                if let Some(points) = lighting_viewport::segment(rect, vp, a, b) {
                    painter.line_segment(points, egui::Stroke::new(2.0, color));
                }
            }
            return;
        }
        if let Self::Sight(sight) = self {
            for (a, b) in sight.lines(glam::DMat4::from_cols_array(&world.to_cols_array())) {
                let [a, b] = [a, b].map(|point| DVec3::from_array(point.to_array()));
                if let Some(points) = lighting_viewport::segment(rect, vp, a, b) {
                    painter.line_segment(points, stroke);
                }
            }
            return;
        }
        // Limits are as long in the Scene view whatever the bone's scale.
        let length = match self {
            Self::Limits { .. } => {
                let scale = world.x_axis.truncate().length();
                if scale > 1e-9 {
                    LIMIT_LENGTH / scale
                } else {
                    LIMIT_LENGTH
                }
            }
            _ => 1.0,
        };
        for (a, b) in self.segments() {
            let (a, b) = (
                world.transform_point3(a * length),
                world.transform_point3(b * length),
            );
            if let Some(points) = lighting_viewport::segment(rect, vp, a, b) {
                painter.line_segment(points, stroke);
            }
        }
    }
}

/// Where tests read, for a Path's owner, how many segments were last drawn
/// and the measured line.
#[cfg(test)]
pub(super) const DRAWN_PATH: &str = "drawn-path";

/// A Path's line with a dark edge so it shows on any ground, and a dot at
/// each point. Returns how many segments were drawn.
fn draw_path(
    painter: &egui::Painter,
    rect: egui::Rect,
    vp: transform_gizmo_egui::math::DMat4,
    guide: &PathGuide,
    points: impl Iterator<Item = DVec3> + Clone,
    color: egui::Color32,
) -> usize {
    let points = points.map(|point| glam::DVec3::from_array(point.to_array()));
    let Some(table) = guide.cache.table_of(points, guide.path) else {
        return 0;
    };
    let edge = egui::Stroke::new(4.0, egui::Color32::from_black_alpha(140));
    let line = egui::Stroke::new(2.0, color);
    let world = |point: glam::DVec3| DVec3::from_array(point.to_array());
    let mut drawn = 0;
    let mut samples = table.polyline().map(world);
    let Some(mut previous) = samples.next() else {
        return 0;
    };
    for next in samples {
        if let Some(segment) = lighting_viewport::segment(rect, vp, previous, next) {
            painter.line_segment(segment, edge);
            painter.line_segment(segment, line);
            drawn += 1;
        }
        previous = next;
    }
    for &point in table.points() {
        if let Some((at, _)) = lighting_viewport::project(rect, vp, world(point)) {
            painter.circle_filled(at, 4.0, egui::Color32::from_black_alpha(140));
            painter.circle_filled(at, 2.5, color);
        }
    }
    drawn
}

#[cfg(test)]
#[path = "path_scene_view_tests.rs"]
mod path_view;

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
                        post_processing: Default::default(),
                        hidden_layers: 0,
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
                            affects_layers: rot_scene::AFFECTS_ALL_LAYERS,
                            cookie: None,
                            light_shafts: false,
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
            Kind::Area,
            Kind::Directional,
            Kind::Audio,
            Kind::Flare,
            Kind::Light2d,
            Kind::Decal,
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

    /// A Navigation Obstacle's footprint is drawn about its centre: a box's
    /// twelve edges, a cylinder's two rings and four sides at its radius.
    #[test]
    fn an_obstacle_outline_follows_its_shape_and_centre() {
        use rot_scene::navigation::{NavObstacle, ObstacleShape};
        let boxed = Outline::obstacle(&NavObstacle {
            center: [1.0, 2.0, 0.0],
            size: [2.0, 4.0, 6.0],
            ..NavObstacle::default()
        });
        let edges = boxed.segments();
        assert_eq!(edges.len(), 12);
        assert!(edges.iter().all(|(a, b)| {
            [a, b].iter().all(|point| {
                (point.x - 1.0).abs() == 1.0 && (point.y - 2.0).abs() == 2.0 && point.z.abs() == 3.0
            })
        }));
        let cylinder = Outline::obstacle(&NavObstacle {
            shape: ObstacleShape::Cylinder,
            center: [0.0, 1.0, 0.0],
            radius: 0.75,
            height: 2.0,
            ..NavObstacle::default()
        });
        let segments = cylinder.segments();
        assert_eq!(segments.len(), 2 * 48 + 4);
        for (a, b) in segments {
            for point in [a, b] {
                assert!((point.x.hypot(point.z) - 0.75).abs() < 1e-9, "{point:?}");
                assert!((0.0..=2.0).contains(&point.y), "{point:?}");
            }
        }
    }
    /// A selected Force Volume shows its box and an arrow from the middle
    /// along its push, turned with the object but not stretched by it.
    #[test]
    fn a_force_volume_shows_its_box_and_an_arrow_along_the_push() {
        use rot_scene::component_scene::ComponentInstance;
        use rot_scene::force_volume::ForceVolume;
        let mut scene = scene();
        scene.objects[0].components.push(ComponentInstance {
            id: "fan".into(),
            enabled: true,
            kind: Component::ForceVolume(ForceVolume {
                size: [2.0, 4.0, 6.0],
                force: [5.0, 0.0, 0.0],
                ..ForceVolume::default()
            }),
        });
        let rows: Vec<_> = (0..scene.objects.len()).map(|index| (index, 0)).collect();
        let parents: Vec<_> = scene
            .objects
            .iter()
            .map(|object| {
                object
                    .parent
                    .as_ref()
                    .and_then(|parent| scene.objects.iter().position(|o| &o.id == parent))
            })
            .collect();
        let guides = guides(&scene, &rows, &parents);
        let shapes: Vec<_> = guides
            .outlines
            .iter()
            .filter(|(owner, _)| *owner == 0)
            .map(|(_, outline)| outline.clone())
            .collect();
        let half = DVec3::new(1.0, 2.0, 3.0);
        assert_eq!(
            shapes,
            [
                Outline::Box {
                    center: DVec3::ZERO,
                    half
                },
                Outline::Arrow {
                    half,
                    force: DVec3::new(5.0, 0.0, 0.0)
                }
            ]
        );
        // Turned a quarter about Y and stretched twice along X: the arrow
        // points along the world's -Z and reaches the stretched face.
        let world = transform_gizmo_egui::math::DMat4::from_scale_rotation_translation(
            DVec3::new(2.0, 1.0, 1.0),
            transform_gizmo_egui::math::DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2),
            DVec3::new(0.0, 1.0, 0.0),
        );
        let segments = Outline::arrow(world, half, DVec3::new(5.0, 0.0, 0.0));
        assert_eq!(segments.len(), 3);
        let (from, to) = segments[0];
        assert!((from - DVec3::new(0.0, 1.0, 0.0)).length() < 1e-9);
        assert!((to - DVec3::new(0.0, 1.0, -2.0)).length() < 1e-9, "{to:?}");
    }

    #[test]
    fn look_at_limits_are_drawn_where_the_bone_may_turn() {
        use rot_scene::look_at::{BoneAxis, LookAt};
        let limits = Outline::look_at(&LookAt {
            forward_axis: BoneAxis::NegX,
            left_right_limit: 60.0,
            up_down_limit: 30.0,
            ..LookAt::default()
        });
        let segments = limits.segments();
        assert_eq!(segments.len(), 4 * 16 + 4 + 1);
        let forward = DVec3::new(-1.0, 0.0, 0.0);
        let (mut widest, mut highest) = (0.0_f64, 0.0_f64);
        for (a, b) in &segments[..4 * 16] {
            for point in [a, b] {
                assert!((point.length() - 1.0).abs() < 1e-9, "{point:?}");
                // Left-right about +Y; up-down toward +Y.
                let across = point.z.atan2(-point.x).abs();
                widest = widest.max(across);
                highest = highest.max(point.y.asin().abs());
                assert!(across <= 60f64.to_radians() + 1e-9, "{point:?}");
            }
        }
        assert!((widest - 60f64.to_radians()).abs() < 1e-9);
        assert!((highest - 30f64.to_radians()).abs() < 1e-9);
        let (origin, tip) = segments[segments.len() - 1];
        assert_eq!(origin, DVec3::ZERO);
        assert!((tip - forward * 1.2).length() < 1e-12);
    }

    /// A camera's Confine To box is drawn in the box object's space and its
    /// 2D follow's Level Bounds on its own right and up axes at the
    /// target's depth, both only for the camera.
    #[test]
    fn a_selected_camera_shows_its_confine_box_and_follow_bounds() {
        use rot_scene::camera_confine::CameraConfine;
        use rot_scene::camera_follow_2d::{CameraFollow2d, FollowBounds};
        use rot_scene::component_scene::{
            CameraView, ComponentInstance, OrthographicClip, TransformLens, TransformOrthographic,
        };
        use transform_gizmo_egui::math::DMat4;
        let mut scene = scene();
        let box_id = scene.objects[1].id.clone();
        let target_id = scene.objects[2].id.clone();
        let mut lens = TransformOrthographic::new(
            6.0,
            Some(2.0),
            OrthographicClip {
                near: 0.1,
                far: 100.0,
            },
        );
        let mut follow = CameraFollow2d::new(target_id);
        follow.bounds = Some(FollowBounds {
            min: [-4.0, -1.0],
            max: [8.0, 3.0],
        });
        lens.follow = Some(follow);
        lens.confine = Some(Box::new(CameraConfine {
            object: box_id,
            size: [2.0, 4.0, 6.0],
        }));
        scene.objects[0].components = vec![ComponentInstance {
            id: "side".into(),
            enabled: true,
            kind: Component::Camera {
                view: CameraView::Transform(TransformLens::Orthographic(lens)),
                priority: 0,
                output: None,
                post_processing: Default::default(),
                hidden_layers: 0,
            },
        }];
        let rows: Vec<_> = (0..scene.objects.len()).map(|index| (index, 0)).collect();
        let parents = vec![None; scene.objects.len()];
        let guides = guides(&scene, &rows, &parents);
        assert_eq!(guides.linked.len(), 2, "{:?}", guides.linked);
        assert!(guides.linked.iter().all(|linked| linked.camera() == 0));
        // The camera at z 10 facing -Z, the box at x 5, the target at z -2.
        let world = |index: usize| {
            match index {
                0 => DMat4::from_translation(DVec3::new(0.0, 0.0, 10.0)),
                1 => DMat4::from_translation(DVec3::new(5.0, 0.0, 0.0)),
                _ => DMat4::from_translation(DVec3::new(0.0, 0.0, -2.0)),
            }
            .to_cols_array()
        };
        let (confine, at) = guides.linked[0].place(world);
        assert_eq!(
            confine,
            Outline::Box {
                center: DVec3::ZERO,
                half: DVec3::new(1.0, 2.0, 3.0)
            }
        );
        assert_eq!(at, world(1));
        let (bounds, at) = guides.linked[1].place(world);
        let at = DMat4::from_cols_array(&at);
        let corners: Vec<_> = bounds
            .segments()
            .into_iter()
            .flat_map(|(a, b)| [at.transform_point3(a), at.transform_point3(b)])
            .collect();
        assert!(
            corners.iter().all(|point| {
                (point.x == -4.0 || point.x == 8.0)
                    && (point.y == -1.0 || point.y == 3.0)
                    && (point.z + 2.0).abs() < 1e-9
            }),
            "{corners:?}"
        );
    }
}
