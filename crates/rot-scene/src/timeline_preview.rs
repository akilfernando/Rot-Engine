//! Side-effect-free evaluation of one authored Timeline for Scene/Game preview.
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use glam::{DMat4, DQuat};
use serde::Serialize;

use crate::camera_output::CameraOutput;
use crate::component_scene::{Component, ComponentScene, ObjectHierarchy, TransformCameraPose};
use crate::timeline::{
    clip_at, Timeline, TimelineClip, TimelineTrack, MAX_TIMELINE_DURATION, MAX_TIMELINE_SPEED,
};
use crate::timeline_property::{self, ResolvedProperty, TimelinePropertyTrack, TimelineValue};
use crate::{
    hold_in_place, raise_camera_priorities, CameraBlend, Clip, ComponentDrawPlan, RootClip,
    RuntimeVisualOverrides, SceneDrawFrame, SceneError, Transform,
};
use rot_assets::runtime_fields::WriteLands;

/// A Timeline clip a preview poses, as Play shows it: its entry, the
/// decoded clip, each channel's object and, for an Animator with Root
/// Motion, the root bone held in place. Travel is Play's alone.
#[derive(Clone, Debug)]
pub struct PreviewClip {
    /// Index of the entry in the Timeline's clips.
    pub index: usize,
    pub clip: Arc<Clip>,
    /// Channel and the index of the transform it drives.
    pub channels: Vec<(usize, usize)>,
    pub root: Option<(RootClip, usize)>,
}

impl PreviewClip {
    /// The clips of `timeline` that can pose: the Animator it names is in
    /// `scene`, `load` finds its clip, and `place` finds a transform for
    /// every node the clip drives. `authored` is a placed transform's saved
    /// value, for the root bone of an Animator with Root Motion.
    pub fn resolve_all(
        scene: &ComponentScene,
        timeline: &Timeline,
        load: &dyn Fn(&str) -> Option<Arc<Clip>>,
        place: &dyn Fn(&str) -> Option<usize>,
        authored: &dyn Fn(usize) -> Transform,
    ) -> Vec<Self> {
        timeline
            .clips
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| {
                let (binding, root_motion) = scene
                    .objects
                    .iter()
                    .flat_map(|object| &object.components)
                    .find(|component| component.id == entry.animator)
                    .and_then(|component| match &component.kind {
                        Component::Animator {
                            binding,
                            root_motion,
                            ..
                        } => Some((binding, root_motion)),
                        _ => None,
                    })?;
                let clip = load(&entry.clip)?;
                let channels = clip
                    .tracks()
                    .iter()
                    .enumerate()
                    .map(|(channel, track)| {
                        Some((channel, place(binding.targets.get(&track.node)?)?))
                    })
                    .collect::<Option<Vec<_>>>()?;
                let root = root_motion.as_ref().and_then(|root| {
                    let at = place(binding.targets.get(&root.node)?)?;
                    Some((RootClip::resolve(&clip, &root.node, &authored(at)), at))
                });
                Some(Self {
                    index,
                    clip,
                    channels,
                    root,
                })
            })
            .collect()
    }
}

/// Pose `locals` with the clip each Animator shows at Timeline `time`:
/// among `entries` playing then, the one that started last. A shown clip
/// that could not be resolved poses nothing, as in Play.
pub fn pose_clips(
    entries: &[TimelineClip],
    clips: &[PreviewClip],
    time: f64,
    locals: &mut [Transform],
) -> Result<(), SceneError> {
    for preview in clips {
        let entry = &entries[preview.index];
        if !clip_at(entries, &entry.animator, time).is_some_and(|shown| std::ptr::eq(shown, entry))
        {
            continue;
        }
        preview
            .clip
            .apply_indexed(&preview.channels, true, entry.clip_time(time), locals)?;
        if let Some((root, at)) = &preview.root {
            hold_in_place(&mut locals[*at], root.start());
        }
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TimelineShot {
    /// Actual sequence time sampled, including the first reached tick at a cue.
    pub seconds: f64,
    /// The primary Camera component selected by the cut and activation tracks.
    pub active_camera_id: Option<String>,
    /// The moving outgoing Camera, while an uninterrupted blend uses it.
    pub source_camera_id: Option<String>,
    /// Smoothstep weight of the selected camera. One for an unblended shot.
    pub blend_weight: f64,
    pub pose: Option<TransformCameraPose>,
}

pub struct TimelinePreviewSample {
    pub frame: SceneDrawFrame,
    pub shot: TimelineShot,
}

/// A private copy of one accepted scene and a schedule of its camera and
/// activation changes. Rebuild when authored inputs or the Play tick change.
pub struct TimelinePreview {
    scene: ComponentScene,
    hierarchy: ObjectHierarchy,
    indices: HashMap<String, usize>,
    clock: Clock,
    tracks: Vec<(usize, TimelineTrack)>,
    activation_targets: Vec<usize>,
    authored_priorities: Vec<(usize, usize, i32)>,
    marks: Vec<Mark>,
    cue_ticks: Vec<(f32, f64)>,
    plan: Option<(usize, ComponentDrawPlan)>,
    transforms: Transforms,
    /// Property tracks that find their field, drawn as Play's overrides.
    properties: Vec<(TimelinePropertyTrack, ResolvedProperty)>,
    /// Keyed camera Enabled and Priority values the draw plan was built
    /// with: owner, component, field and value.
    keyed_cameras: Vec<(usize, usize, String, TimelineValue)>,
    /// The Timeline's clips, and those of them that pose.
    clip_entries: Vec<TimelineClip>,
    clips: Vec<PreviewClip>,
    /// The Timeline's fades, drawn over the Game view's picture.
    fades: Vec<crate::timeline_cues::TimelineFade>,
    /// The project's meshes, for Path Meshes that follow the ground.
    meshes: Arc<crate::path_mesh::MeshMap>,
}

struct Transforms {
    authored: Vec<Transform>,
    local: Vec<Transform>,
    world: Vec<DMat4>,
    rotations: Vec<DQuat>,
}

impl Transforms {
    fn new(scene: &ComponentScene) -> Self {
        Self {
            authored: scene
                .objects
                .iter()
                .map(|object| object.transform.clone())
                .collect(),
            local: Vec::new(),
            world: Vec::new(),
            rotations: Vec::new(),
        }
    }

    fn resolve(
        &mut self,
        scene: &ComponentScene,
        hierarchy: &ObjectHierarchy,
        tracks: &[(usize, TimelineTrack)],
        clocks: &[TrackClock],
        (entries, clips): (&[TimelineClip], &[PreviewClip]),
        time: f64,
    ) -> Result<(), SceneError> {
        self.local.clone_from(&self.authored);
        for ((index, track), clock) in tracks.iter().zip(clocks) {
            if let Some(pose) = clock
                .sample(time)
                .and_then(|time| track.sample(time as f32))
            {
                self.local[*index] = pose;
            }
        }
        // Clips pose their Animators' bones after the tracks, as Play does.
        pose_clips(entries, clips, time, &mut self.local)?;
        scene.resolve_world_matrices_and_rotations_into(
            hierarchy,
            &self.local,
            &mut self.world,
            &mut self.rotations,
        )
    }
}

/// The last pose of a gated track remains committed until it can write again.
#[derive(Clone, Copy, Default)]
struct TrackClock {
    held: Option<f64>,
    /// First sample at which Track can write, or none while its object is off.
    live_from: Option<f64>,
}

impl TrackClock {
    fn sample(self, at: f64) -> Option<f64> {
        if self.live_from.is_some_and(|start| at >= start) {
            Some(at)
        } else {
            self.held
        }
    }
}

struct Mark {
    at: f64,
    enabled: Vec<bool>,
    priorities: Arc<BTreeMap<String, i32>>,
    tracks: Vec<TrackClock>,
    blend: Option<Transition>,
}

#[derive(Clone)]
struct Transition {
    start: f64,
    duration: f64,
    source: BlendSource,
}

#[derive(Clone)]
enum BlendSource {
    Camera(String),
    /// A retarget starts at the mixed pose from the preceding committed frame.
    Pose(TransformCameraPose),
}

impl Transition {
    fn weight(&self, clock: Clock, at: f64) -> f64 {
        CameraBlend::weight((at - self.start) / clock.speed, self.duration)
    }
}

#[derive(Clone, Copy)]
struct Clock {
    step: f64,
    speed: f64,
    duration: f64,
}

impl Clock {
    /// Convert authored boundaries to presentation ticks. Playback accumulates
    /// its f64 clock one tick at a time, which can place an exact decimal cue
    /// on the next tick. Follow that recurrence for practical sequence lengths.
    fn schedule(self, boundaries: &mut [Boundary]) {
        const MAX_RECURRENCE_TICKS: u32 = 1_000_000;
        boundaries.sort_by(|a, b| a.at.total_cmp(&b.at));
        let mut elapsed = 0.0;
        let mut ticks = 0;
        for boundary in boundaries {
            while elapsed < boundary.at && ticks < MAX_RECURRENCE_TICKS {
                elapsed += self.step;
                ticks += 1;
            }
            boundary.at = if elapsed >= boundary.at {
                f64::from(ticks) * self.step
            } else {
                (boundary.at / self.step).ceil() * self.step
            }
            .min(self.duration);
        }
    }

    fn preceding(self, at: f64) -> f64 {
        let ticks = if at == self.duration {
            (at / self.step).ceil()
        } else {
            (at / self.step).round()
        };
        (ticks - 1.0).max(0.0) * self.step
    }

    fn next(self, at: f64) -> f64 {
        ((at / self.step).round() + 1.0) * self.step
    }
}

/// Activation compares rounded f32 samples, whereas cuts compare f64 time.
fn activation_boundary(time: f32) -> f64 {
    if time == 0.0 {
        return 0.0;
    }
    let prior = f32::from_bits(time.to_bits() - 1);
    let boundary = (f64::from(prior) + f64::from(time)) * 0.5;
    if (boundary as f32) < time {
        boundary.next_up()
    } else {
        boundary
    }
}

struct Boundary {
    at: f64,
    cut: Option<usize>,
}

impl TimelinePreview {
    /// Construct from the accepted scene and the selected Timeline. The tick
    /// is the same fixed interval used in Play, in seconds.
    pub fn new(
        scene: &ComponentScene,
        timeline: &Timeline,
        tick_seconds: f64,
    ) -> Result<Self, SceneError> {
        if !(0.001..=1.0).contains(&tick_seconds)
            || !(0.01..=MAX_TIMELINE_DURATION).contains(&timeline.duration)
            || !(0.0..=MAX_TIMELINE_SPEED).contains(&timeline.speed)
        {
            return Err(SceneError::Invalid(
                "Invalid Timeline preview clock.".into(),
            ));
        }
        let hierarchy = scene.validate()?;
        let indices: HashMap<_, _> = scene
            .objects
            .iter()
            .enumerate()
            .map(|(index, object)| (object.id.clone(), index))
            .collect();
        let duration = f64::from(timeline.duration);
        // At zero speed Play stays at its first pose, but manual scrubbing
        // still evaluates the authored sequence using normal-speed time.
        let speed = if timeline.speed > 0.0 {
            f64::from(timeline.speed)
        } else {
            1.0
        };
        let clock = Clock {
            step: tick_seconds * speed,
            speed,
            duration,
        };
        let tracks = timeline
            .tracks
            .iter()
            .filter_map(|track| {
                indices
                    .get(&track.target)
                    .map(|&index| (index, track.clone()))
            })
            .collect();
        let mut activation_targets: Vec<_> = timeline
            .activations
            .iter()
            .filter_map(|range| indices.get(&range.target).copied())
            .collect();
        activation_targets.sort_unstable();
        activation_targets.dedup();
        let authored_priorities =
            scene
                .objects
                .iter()
                .enumerate()
                .flat_map(|(owner, object)| {
                    object.components.iter().enumerate().filter_map(
                        move |(index, part)| match &part.kind {
                            Component::Camera { priority, .. } => Some((owner, index, *priority)),
                            _ => None,
                        },
                    )
                })
                .collect();
        let mut preview = Self {
            scene: scene.clone(),
            hierarchy,
            indices,
            clock,
            tracks,
            activation_targets,
            authored_priorities,
            marks: Vec::new(),
            cue_ticks: Vec::new(),
            plan: None,
            transforms: Transforms::new(scene),
            properties: timeline_property::resolve_all(scene, timeline),
            keyed_cameras: Vec::new(),
            clip_entries: timeline.clips.clone(),
            clips: Vec::new(),
            fades: timeline.fades.clone(),
            meshes: Arc::default(),
        };
        let plan = ComponentDrawPlan::new(
            scene,
            &preview.hierarchy,
            &preview.indices,
            0,
            // The Timeline preview draws by Sorting Order alone.
            &Default::default(),
        )?;
        preview.prepare_marks(timeline, &plan)?;
        Ok(preview)
    }

    /// The project's meshes, for Path Meshes that follow the ground.
    pub fn set_meshes(&mut self, meshes: Arc<crate::path_mesh::MeshMap>) {
        self.meshes = meshes;
        self.plan = None;
    }

    /// Pose the Timeline's clips too, with the clips `load` decodes: a
    /// model's clips come from the project's assets, not the scene.
    pub fn load_clips(&mut self, load: &dyn Fn(&str) -> Option<Arc<Clip>>) {
        let timeline = Timeline {
            clips: self.clip_entries.clone(),
            ..Timeline::default()
        };
        let authored = &self.transforms.authored;
        self.clips = PreviewClip::resolve_all(
            &self.scene,
            &timeline,
            load,
            &|id| self.indices.get(id).copied(),
            &|index| authored[index].clone(),
        );
    }

    /// The objects' local transforms at the time last sampled, in scene
    /// order.
    pub fn locals(&self) -> &[Transform] {
        &self.transforms.local
    }

    /// Evaluate an arbitrary requested sequence time. Landing on the authored
    /// f32 value of a camera cue shows the first fixed tick that reaches it.
    /// This is also the rule for typed timecode, within one microsecond of the
    /// authored value. Other times sample the literal playhead.
    /// Sampling never runs behavior or modifies the accepted authoring scene.
    pub fn sample(&mut self, seconds: f64) -> Result<TimelinePreviewSample, SceneError> {
        if !seconds.is_finite() {
            return Err(SceneError::Invalid(
                "Timeline preview time must be finite.".into(),
            ));
        }
        let seconds = seconds.clamp(0.0, self.clock.duration);
        let cue = seconds as f32;
        let marker = self.cue_ticks.partition_point(|&(time, _)| time < cue);
        let seconds = self
            .cue_ticks
            .get(marker)
            .filter(|&&(time, _)| time == cue && (f64::from(time) - seconds).abs() <= 1.0e-6)
            .map_or(seconds, |&(_, reached)| seconds.max(reached));
        let index = self.marks.partition_point(|mark| mark.at <= seconds) - 1;
        let Mark {
            enabled,
            priorities,
            tracks,
            blend,
            ..
        } = &self.marks[index];
        let keyed_cameras = self.keyed(seconds as f32, WriteLands::CameraState);
        if self
            .plan
            .as_ref()
            .is_none_or(|(previous, _)| *previous != index)
            || keyed_cameras != self.keyed_cameras
        {
            set_enabled(
                &mut self.scene,
                &mut self.hierarchy,
                &self.activation_targets,
                enabled,
            );
            set_priorities(&mut self.scene, &self.authored_priorities, priorities);
            // A keyed camera Enabled or Priority changes which camera is
            // drawn, as Play's camera writes do.
            for (owner, component, field, value) in &keyed_cameras {
                let part = &mut self.scene.objects[*owner].components[*component];
                timeline_property::write_field(part, field, value)?;
            }
            self.keyed_cameras = keyed_cameras;
            let plan = ComponentDrawPlan::new(
                &self.scene,
                &self.hierarchy,
                &self.indices,
                0,
                &Default::default(),
            )?;
            let plan = plan.with_ground(&self.scene, &self.hierarchy, &self.meshes);
            self.plan = Some((index, plan));
        }
        self.transforms.resolve(
            &self.scene,
            &self.hierarchy,
            &self.tracks,
            tracks,
            (&self.clip_entries, &self.clips),
            seconds,
        )?;
        let plan = &self.plan.as_ref().expect("Timeline preview draw plan").1;
        let mut frame = if self.properties.is_empty() {
            plan.build_frame(
                &self.scene,
                &self.transforms.world,
                &self.transforms.rotations,
            )?
        } else {
            let overrides = timeline_property::preview_overrides(
                &self.scene,
                &self.properties,
                seconds as f32,
                &self.hierarchy.effectively_enabled,
            );
            plan.build_frame_with_overrides(
                &self.scene,
                &self.hierarchy,
                &self.transforms.world,
                &self.transforms.rotations,
                &overrides,
            )?
        };
        self.show_sprite_frames(&mut frame, seconds as f32);
        frame.set_screen_fade(crate::timeline_cues::fade_at(&self.fades, seconds));
        let mut shot = TimelineShot {
            seconds,
            active_camera_id: frame
                .active_camera()
                .map(|camera| camera.component_id.clone()),
            source_camera_id: None,
            blend_weight: 1.0,
            pose: frame.camera_pose(),
        };
        if let (Some(blend), Some(to)) = (blend, shot.pose) {
            let weight = blend.weight(self.clock, seconds);
            if weight < 1.0 {
                let from = self.source_pose(plan, &blend.source)?;
                let pose = CameraBlend::interpolate(from, to, weight);
                frame = frame.with_transform_camera(Some(pose));
                shot.pose = Some(pose);
                shot.blend_weight = weight;
                if let BlendSource::Camera(id) = &blend.source {
                    shot.source_camera_id = Some(id.clone());
                }
            }
        }
        Ok(TimelinePreviewSample { frame, shot })
    }

    /// The keyed values at a time of the tracks whose writes land in
    /// `lands`, for objects that are on: owner, component, field and value.
    fn keyed(&self, time: f32, lands: WriteLands) -> Vec<(usize, usize, String, TimelineValue)> {
        self.properties
            .iter()
            .filter(|(track, found)| {
                timeline_property::entry(found.component_type, &track.field)
                    .is_some_and(|entry| entry.lands == lands)
                    && self
                        .hierarchy
                        .effectively_enabled
                        .get(found.owner)
                        .copied()
                        .unwrap_or(true)
            })
            .filter_map(|(track, found)| {
                let value = track.sample(time, found.field)?;
                Some((found.owner, found.component, track.field.clone(), value))
            })
            .collect()
    }

    /// Draw each keyed sprite frame as Play's sprite table does.
    fn show_sprite_frames(&self, frame: &mut SceneDrawFrame, time: f32) {
        let keyed = self.keyed(time, WriteLands::SpriteCommand);
        if keyed.is_empty() {
            return;
        }
        let mut table = frame
            .sprites()
            .map(|table| (**table).clone())
            .unwrap_or_default();
        for (owner, component, _, value) in keyed {
            let part = &self.scene.objects[owner].components[component];
            let (Component::SpriteRenderer(sprite), TimelineValue::Number(shown)) =
                (&part.kind, value)
            else {
                continue;
            };
            let shown = shown.max(0.0) as u32;
            if shown == sprite.frame {
                continue;
            }
            let (flip_x, flip_y) = (sprite.flip_x, sprite.flip_y);
            table.0.insert(
                crate::sprite::SpriteRenderer::material_id(&part.id),
                crate::sprite::SpriteDraw {
                    uv_transform: Some(sprite.uv_transform_flipped(shown, flip_x, flip_y)),
                    quad: sprite.quad_change(shown, flip_x, flip_y),
                    sorting_order: sprite.sort_key(&Default::default()),
                    flips: None,
                },
            );
        }
        frame.set_sprites((!table.0.is_empty()).then(|| Arc::new(table)));
    }

    fn prepare_marks(
        &mut self,
        timeline: &Timeline,
        plan: &ComponentDrawPlan,
    ) -> Result<(), SceneError> {
        let mut priorities = Arc::new(BTreeMap::new());
        let mut old_camera = self
            .scene
            .camera_selection(&self.hierarchy)
            .map(|camera| camera.component.id.clone());
        let mut track_clocks: Vec<_> = self
            .tracks
            .iter()
            .map(|(owner, _)| TrackClock {
                held: None,
                live_from: self.hierarchy.effectively_enabled[*owner].then_some(0.0),
            })
            .collect();

        let mut boundaries = vec![Boundary { at: 0.0, cut: None }];
        boundaries.extend(timeline.activations.iter().flat_map(|range| {
            [range.start, range.end].map(|time| Boundary {
                at: activation_boundary(time),
                cut: None,
            })
        }));
        boundaries.extend(
            timeline
                .camera_cuts
                .iter()
                .enumerate()
                .map(|(index, cut)| Boundary {
                    at: f64::from(cut.time),
                    cut: Some(index),
                }),
        );
        self.clock.schedule(&mut boundaries);
        self.cue_ticks = boundaries
            .iter()
            .filter_map(|boundary| {
                let cut = &timeline.camera_cuts[boundary.cut?];
                Some((cut.time, boundary.at))
            })
            .collect();

        for group in boundaries.chunk_by(|a, b| a.at == b.at) {
            let at = group[0].at;
            let cut = group
                .iter()
                .rev()
                .find_map(|boundary| boundary.cut)
                .map(|index| &timeline.camera_cuts[index]);
            let enabled: Vec<_> = self
                .activation_targets
                .iter()
                .map(|&index| {
                    timeline.activation_at(&self.scene.objects[index].id, at as f32) == Some(true)
                })
                .collect();
            set_enabled(
                &mut self.scene,
                &mut self.hierarchy,
                &self.activation_targets,
                &enabled,
            );

            for ((index, _), track) in self.tracks.iter().zip(&mut track_clocks) {
                let on = self.hierarchy.effectively_enabled[*index];
                match (track.live_from, on) {
                    (Some(_), false) => {
                        track.held = track.sample(at);
                        track.live_from = None;
                    }
                    (None, true) => track.live_from = Some(self.clock.next(at)),
                    _ => {}
                }
            }

            let cut = cut.filter(|cut| {
                self.authored_priorities.iter().any(|&(owner, index, _)| {
                    let part = &self.scene.objects[owner].components[index];
                    self.hierarchy.effectively_enabled[owner]
                        && part.enabled
                        && part.id == cut.camera
                        && matches!(&part.kind, Component::Camera { output, .. }
                        if CameraOutput::is_primary(output.as_ref()))
                })
            });
            if let Some(cue) = cut {
                let primaries =
                    self.authored_priorities
                        .iter()
                        .filter_map(|&(owner, index, authored)| {
                            let part = &self.scene.objects[owner].components[index];
                            matches!(&part.kind, Component::Camera { output, .. }
                        if CameraOutput::is_primary(output.as_ref()))
                            .then_some((part.id.as_str(), authored))
                        });
                raise_camera_priorities(&cue.camera, primaries, Arc::make_mut(&mut priorities));
                set_priorities(&mut self.scene, &self.authored_priorities, &priorities);
            }
            let camera = self
                .scene
                .camera_selection(&self.hierarchy)
                .map(|camera| camera.component.id.clone());

            let previous = self
                .marks
                .last()
                .and_then(|mark| mark.blend.as_ref())
                .filter(|blend| blend.weight(self.clock, at) < 1.0);
            let blend = if cut.is_some_and(|cut| cut.blend == 0.0) {
                None
            } else if camera == old_camera {
                previous.cloned()
            } else if let (Some(cue), Some(source)) = (cut, old_camera.as_ref()) {
                let source = if let Some(previous) = previous.cloned() {
                    let weight = previous.weight(self.clock, at);
                    let sample = self.clock.preceding(at);
                    let mark =
                        &self.marks[self.marks.partition_point(|mark| mark.at <= sample) - 1];
                    // A blend's starting pose is taken before clips are
                    // known: a camera on a clip's bone blends from its
                    // track pose.
                    self.transforms.resolve(
                        &self.scene,
                        &self.hierarchy,
                        &self.tracks,
                        &mark.tracks,
                        (&[], &[]),
                        sample,
                    )?;
                    let from = self.source_pose(plan, &previous.source)?;
                    let to = self.camera_pose(plan, source)?;
                    BlendSource::Pose(CameraBlend::interpolate(from, to, weight))
                } else {
                    BlendSource::Camera(source.clone())
                };
                Some(Transition {
                    start: at,
                    duration: f64::from(cue.blend),
                    source,
                })
            } else {
                None
            };

            old_camera = camera;
            self.marks.push(Mark {
                at,
                enabled,
                priorities: Arc::clone(&priorities),
                tracks: track_clocks.clone(),
                blend,
            });
        }
        Ok(())
    }

    fn camera_pose(
        &self,
        plan: &ComponentDrawPlan,
        id: &str,
    ) -> Result<TransformCameraPose, SceneError> {
        plan.camera_pose(
            id,
            &self.transforms.world,
            &self.transforms.rotations,
            &RuntimeVisualOverrides::default(),
        )?
        .ok_or_else(|| SceneError::Invalid(format!("Timeline preview camera {id} is unavailable.")))
    }

    fn source_pose(
        &self,
        plan: &ComponentDrawPlan,
        source: &BlendSource,
    ) -> Result<TransformCameraPose, SceneError> {
        match source {
            BlendSource::Camera(id) => self.camera_pose(plan, id),
            BlendSource::Pose(pose) => Ok(*pose),
        }
    }
}

fn set_enabled(
    scene: &mut ComponentScene,
    hierarchy: &mut ObjectHierarchy,
    targets: &[usize],
    enabled: &[bool],
) {
    for (&index, &on) in targets.iter().zip(enabled) {
        scene.objects[index].enabled = on;
    }
    for &index in &hierarchy.order {
        hierarchy.effectively_enabled[index] = scene.objects[index].enabled
            && hierarchy.parents[index].is_none_or(|parent| hierarchy.effectively_enabled[parent]);
    }
}

fn set_priorities(
    scene: &mut ComponentScene,
    cameras: &[(usize, usize, i32)],
    overrides: &BTreeMap<String, i32>,
) {
    for &(owner, index, authored) in cameras {
        let part = &mut scene.objects[owner].components[index];
        if let Component::Camera { priority, .. } = &mut part.kind {
            *priority = overrides.get(&part.id).copied().unwrap_or(authored);
        }
    }
}
