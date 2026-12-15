//! Motion blur. Where a draw that moved wrote a motion vector
//! ([`super::post_velocity`]), a pixel blurs along it; elsewhere it is put
//! back through its depth and the view-projection of the previous step of
//! game time. The scene colour is sampled along the line between where the
//! pixel is now and where it was.
//!
//! A view keeps the view-projection it drew at the previous game time.
//! Redraws at the same time blur against the same matrix, and the blur is
//! scaled to one 60 Hz tick however many ticks the step covered, so a
//! given tick draws the same pixels. A cut draws one sharp frame.
use bytemuck::{Pod, Zeroable};
use glam::Mat4;
#[cfg(test)]
use glam::{Vec2, Vec4};
use rot_scene::post_effects::{
    MotionBlurSettings, MOTION_BLUR_MAX_SHARE, MOTION_BLUR_TICK_SECONDS,
};

const FORMAT: wgpu::TextureFormat = super::HDR_COLOR;

/// The longest step of game time a frame blurs across. A longer one, a
/// hitch or a load, draws sharp and starts again.
pub(super) const MAX_STEP_SECONDS: f32 = 0.1;

/// Game time is an f32 sum of ticks: six of them may come to a little over
/// 0.1 s.
const STEP_SLACK_SECONDS: f32 = 1.0e-3;

/// Below this many pixels a pixel is copied unchanged.
const SHARP_PIXELS: f32 = 0.5;

/// When a view draws and which shot it is, and which of the effects that
/// follow game time the host draws in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Frame {
    /// Seconds of Play, held while paused.
    pub time: f32,
    /// The camera and the scene drawn; any change is a cut.
    pub shot: u64,
    /// Motion blur draws: Play runs and is not paused.
    pub blur: bool,
    /// Temporal anti-aliasing may keep a history in this view.
    pub temporal: bool,
}

impl Frame {
    /// `shot` names the camera and the scene. Neither effect is on.
    pub fn new(time: f32, shot: impl std::hash::Hash) -> Self {
        use std::hash::Hasher;
        let mut hasher = std::hash::DefaultHasher::new();
        shot.hash(&mut hasher);
        Self {
            time,
            shot: hasher.finish(),
            blur: false,
            temporal: false,
        }
    }
}

/// The shot, projection and size a history belongs to; any change is a cut.
pub(super) type ShotKey = (u64, [u32; 16], [u32; 2]);

pub(super) fn shot_key(frame: Frame, projection: Mat4, size: [u32; 2]) -> ShotKey {
    (
        frame.shot,
        projection.to_cols_array().map(f32::to_bits),
        size,
    )
}

/// Whether a step of game time between two draws keeps a history: not
/// backwards, not over [`MAX_STEP_SECONDS`], and a number.
pub(super) fn continues(step: f32) -> bool {
    (0.0..=MAX_STEP_SECONDS + STEP_SLACK_SECONDS).contains(&step)
}

/// From `current`'s clip space to `previous`'s, in double precision so a
/// still camera gives the identity.
pub(super) fn reprojection(previous: Mat4, current: Mat4) -> Mat4 {
    (previous.as_dmat4() * current.as_dmat4().inverse()).as_mat4()
}

/// What one frame blurs against.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Step {
    /// The view-projection drawn at the previous game time.
    pub previous: Mat4,
    /// Whole 60 Hz ticks since then, at least 1.
    pub ticks: u32,
}

/// The view-projections one view drew, by game time.
#[derive(Default)]
pub(super) struct History {
    /// The shot, projection and size the history belongs to.
    key: Option<ShotKey>,
    time: f32,
    current: Mat4,
    previous: Option<(f32, Mat4)>,
}

impl History {
    /// Record this frame's view-projection and return what to blur
    /// against, or None for a sharp frame. The history moves forward only
    /// when game time does. It starts again on another camera or scene,
    /// time going backwards, a step over [`MAX_STEP_SECONDS`], or another
    /// projection or size.
    pub fn advance(
        &mut self,
        frame: Frame,
        view_projection: Mat4,
        projection: Mat4,
        size: [u32; 2],
    ) -> Option<Step> {
        let key = Some(shot_key(frame, projection, size));
        if self.key != key || !continues(frame.time - self.time) {
            *self = Self {
                key,
                time: frame.time,
                current: view_projection,
                previous: None,
            };
            return None;
        }
        if frame.time > self.time {
            self.previous = Some((self.time, self.current));
            self.time = frame.time;
        }
        self.current = view_projection;
        let (time, previous) = self.previous?;
        Some(Step {
            previous,
            ticks: ((frame.time - time) / MOTION_BLUR_TICK_SECONDS)
                .round()
                .max(1.0) as u32,
        })
    }
}

/// One frame's blur: where each pixel was, and how much of that motion
/// to draw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Blur {
    /// From this frame's clip space to the previous frame's.
    reproject: Mat4,
    /// Strength over the ticks the step covered; 0 draws sharp.
    scale: f32,
}

impl Blur {
    pub fn new(step: Option<Step>, view_projection: Mat4, strength: f32) -> Self {
        match step {
            Some(step) => Self {
                reproject: reprojection(step.previous, view_projection),
                scale: strength / step.ticks as f32,
            },
            None => Self {
                reproject: Mat4::IDENTITY,
                scale: 0.0,
            },
        }
    }

    /// The blur line through a pixel, in pixels with y down, as the shader
    /// draws it. `ndc` is the pixel's centre and `depth` its 0..1 depth.
    #[cfg(test)]
    pub fn pixels(&self, ndc: Vec2, depth: f32, size: [u32; 2]) -> Vec2 {
        let previous = self.reproject * Vec4::new(ndc.x, ndc.y, depth, 1.0);
        if previous.w <= 1.0e-6 {
            return Vec2::ZERO;
        }
        let moved = previous.truncate().truncate() / previous.w - ndc;
        let blur = Vec2::new(moved.x, -moved.y)
            * 0.5
            * Vec2::new(size[0] as f32, size[1] as f32)
            * self.scale;
        blur.clamp_length_max(longest(size))
    }
}

/// The longest blur in pixels: a fixed share of the view's height.
pub(super) fn longest(size: [u32; 2]) -> f32 {
    MOTION_BLUR_MAX_SHARE * size[1] as f32
}

#[repr(C, align(16))]
#[derive(Clone, Copy, PartialEq, Pod, Zeroable)]
struct MotionUniform {
    reproject: [f32; 16],
    /// x: scale, y: longest blur in pixels, z: samples, w: sharp below.
    params: [f32; 4],
    /// xy: size in pixels, zw: 1 / size.
    sizes: [f32; 4],
    /// x: 1 where the velocity image holds this frame's vectors.
    velocity: [f32; 4],
}

#[derive(Clone)]
pub(super) struct MotionShared {
    layout_1x: wgpu::BindGroupLayout,
    layout_msaa: wgpu::BindGroupLayout,
    blur_1x: wgpu::RenderPipeline,
    blur_msaa: wgpu::RenderPipeline,
}

impl MotionShared {
    pub fn new(device: &wgpu::Device) -> Self {
        use super::post_lens::{fullscreen, sampler_entry, texture_entry, uniform_entry};
        let layout = |multisampled| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("post motion blur layout"),
                entries: &[
                    uniform_entry(0, size_of::<MotionUniform>()),
                    texture_entry(1, true),
                    sampler_entry(2),
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Depth,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled,
                        },
                        count: None,
                    },
                    texture_entry(4, false),
                ],
            })
        };
        let layout_1x = layout(false);
        let layout_msaa = layout(true);
        let source = include_str!("post_motion.wgsl");
        let pipeline = |label, source: String, layout: &wgpu::BindGroupLayout| {
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
            let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("post motion blur pipeline layout"),
                bind_group_layouts: &[Some(layout)],
                immediate_size: 0,
            });
            fullscreen(device, label, &shader, &pipeline_layout, "fs_blur", 1)
        };
        Self {
            blur_1x: pipeline("post motion blur", source.into(), &layout_1x),
            blur_msaa: pipeline(
                "post motion blur msaa",
                source.replace("texture_depth_2d", "texture_depth_multisampled_2d"),
                &layout_msaa,
            ),
            layout_1x,
            layout_msaa,
        }
    }
}

/// What the pass reads from one frame.
pub(super) struct MotionInput<'a> {
    pub size: [u32; 2],
    pub samples: u32,
    /// The scene colour after depth of field.
    pub color: &'a wgpu::TextureView,
    pub depth: &'a wgpu::TextureView,
    pub projection: Mat4,
    pub view_projection: Mat4,
    pub settings: MotionBlurSettings,
    pub frame: Frame,
    pub velocity: super::post_velocity::Vectors<'a>,
}

/// The colour and depth views a bind group was made for, by address, with
/// the sample count and size.
type BindKey = (usize, usize, u32, [u32; 2]);

struct Targets {
    size: [u32; 2],
    uniform: wgpu::Buffer,
    output: wgpu::TextureView,
    /// With the velocity image it reads.
    bind: Option<(BindKey, wgpu::TextureView, wgpu::BindGroup)>,
}

/// One view's motion blur: nothing at all while it is off.
#[derive(Default)]
pub(super) struct Motion {
    history: History,
    targets: Option<Targets>,
}

impl Motion {
    /// The blurred scene colour, while motion blur runs.
    pub fn output(&self) -> Option<&wgpu::TextureView> {
        self.targets.as_ref().map(|t| &t.output)
    }

    pub fn invalidate_views(&mut self) {
        if let Some(targets) = &mut self.targets {
            targets.bind = None;
        }
    }

    #[cfg(test)]
    pub fn allocated(&self) -> bool {
        self.targets.is_some()
    }

    /// Run the pass, or drop everything when `input` is None. Returns
    /// whether the output image was made or dropped.
    #[allow(clippy::too_many_arguments)]
    pub fn run(
        &mut self,
        shared: &MotionShared,
        sampler: &wgpu::Sampler,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        input: Option<MotionInput<'_>>,
        debugger: Option<&mut crate::frame_debugger::Builder>,
        timer: &mut crate::profiler::PassTimer<'_>,
    ) -> bool {
        let Some(input) = input else {
            self.history = History::default();
            return self.targets.take().is_some();
        };
        let mut made = false;
        if self.targets.as_ref().is_none_or(|t| t.size != input.size) {
            let output = device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("post motion blur output"),
                    size: wgpu::Extent3d {
                        width: input.size[0],
                        height: input.size[1],
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default());
            let uniform = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("post motion blur uniform"),
                size: size_of::<MotionUniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.targets = Some(Targets {
                size: input.size,
                uniform,
                output,
                bind: None,
            });
            made = true;
        }
        let targets = self.targets.as_mut().expect("allocated");
        let multisampled = input.samples > 1;
        let key = (
            input.color as *const wgpu::TextureView as usize,
            input.depth as *const wgpu::TextureView as usize,
            input.samples,
            input.size,
        );
        if targets
            .bind
            .as_ref()
            .is_none_or(|(k, velocity, _)| *k != key || velocity != input.velocity.view)
        {
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("post motion blur bind"),
                layout: if multisampled {
                    &shared.layout_msaa
                } else {
                    &shared.layout_1x
                },
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: targets.uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(input.color),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(input.depth),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::TextureView(input.velocity.view),
                    },
                ],
            });
            targets.bind = Some((key, input.velocity.view.clone(), bind));
        }
        let step = self.history.advance(
            input.frame,
            input.view_projection,
            input.projection,
            input.size,
        );
        let blur = Blur::new(step, input.view_projection, input.settings.strength);
        let [width, height] = input.size.map(|v| v as f32);
        let uniform = MotionUniform {
            reproject: blur.reproject.to_cols_array(),
            params: [
                blur.scale,
                longest(input.size),
                input.settings.quality.samples() as f32,
                SHARP_PIXELS,
            ],
            sizes: [width, height, 1.0 / width, 1.0 / height],
            velocity: [f32::from(u8::from(input.velocity.set)), 0.0, 0.0, 0.0],
        };
        queue.write_buffer(&targets.uniform, 0, bytemuck::bytes_of(&uniform));
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("post motion blur pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &targets.output,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                timestamp_writes: timer.render(crate::profiler::GpuPass::MotionBlur),
                ..Default::default()
            });
            pass.set_pipeline(if multisampled {
                &shared.blur_msaa
            } else {
                &shared.blur_1x
            });
            pass.set_bind_group(0, &targets.bind.as_ref().expect("created").2, &[]);
            pass.draw(0..3, 0..1);
        }
        if let Some(debugger) = debugger {
            use crate::frame_debugger::{Pass, Preview};
            debugger.fullscreen(
                device,
                encoder,
                Pass::MotionBlur,
                input.size,
                &targets.output,
                Preview::Color,
            );
        }
        made
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{Quat, Vec3};
    use rot_scene::post_effects::MotionBlurQuality;

    const SIZE: [u32; 2] = [1920, 1080];
    const TICK: f32 = 1.0 / 60.0;

    fn projection() -> Mat4 {
        Mat4::perspective_rh(60_f32.to_radians(), 16.0 / 9.0, 0.1, 1000.0)
    }

    /// A camera at `eye` turned `yaw` degrees to the left.
    fn camera(yaw: f32, eye: Vec3) -> Mat4 {
        let view =
            Mat4::from_rotation_translation(Quat::from_rotation_y(yaw.to_radians()), eye).inverse();
        projection() * view
    }

    fn frame(time: f32) -> Frame {
        Frame::new(time, ("camera", "scene"))
    }

    fn advance(history: &mut History, frame: Frame, vp: Mat4) -> Option<Step> {
        history.advance(frame, vp, projection(), SIZE)
    }

    #[test]
    fn history_moves_on_only_when_game_time_does() {
        let (a, b, c) = (
            camera(0.0, Vec3::ZERO),
            camera(1.0, Vec3::ZERO),
            camera(2.0, Vec3::ZERO),
        );
        let mut history = History::default();
        // A new view draws sharp.
        assert_eq!(advance(&mut history, frame(1.0), a), None);
        // The same time again: still nothing to blur against.
        assert_eq!(advance(&mut history, frame(1.0), a), None);
        // The next tick blurs against the previous one.
        let next = Step {
            previous: a,
            ticks: 1,
        };
        assert_eq!(advance(&mut history, frame(1.0 + TICK), b), Some(next));
        // Drawn again at the same tick, it blurs the same way.
        assert_eq!(advance(&mut history, frame(1.0 + TICK), b), Some(next));
        assert_eq!(advance(&mut history, frame(1.0 + TICK), b), Some(next));
        // Two ticks in one step count as two.
        assert_eq!(
            advance(&mut history, frame(1.0 + 3.0 * TICK), c),
            Some(Step {
                previous: b,
                ticks: 2
            })
        );
    }

    /// One frame drawn after a cut, by name.
    type Cut<'a> = (&'static str, Box<dyn Fn(&mut History) -> Option<Step> + 'a>);

    #[test]
    fn history_starts_again_on_each_cut() {
        let (a, b) = (camera(0.0, Vec3::ZERO), camera(1.0, Vec3::ZERO));
        let started = || {
            let mut history = History::default();
            advance(&mut history, frame(1.0), a);
            assert!(advance(&mut history, frame(1.0 + TICK), b).is_some());
            history
        };
        let later = 1.0 + 2.0 * TICK;
        let cuts: [Cut<'_>; 7] = [
            (
                "another camera",
                Box::new(|h| advance(h, Frame::new(later, ("other", "scene")), b)),
            ),
            (
                "another scene",
                Box::new(|h| advance(h, Frame::new(later, ("camera", "next")), b)),
            ),
            (
                "time going backwards",
                Box::new(|h| advance(h, frame(0.5), b)),
            ),
            (
                "a step over 0.1 s",
                Box::new(|h| advance(h, frame(1.0 + TICK + 0.11), b)),
            ),
            (
                "another projection",
                Box::new(|h| {
                    let wide = Mat4::perspective_rh(80_f32.to_radians(), 16.0 / 9.0, 0.1, 1000.0);
                    h.advance(frame(later), b, wide, SIZE)
                }),
            ),
            (
                "another size",
                Box::new(|h| h.advance(frame(later), b, projection(), [960, 540])),
            ),
            (
                "time that is not a number",
                Box::new(|h| advance(h, frame(f32::NAN), b)),
            ),
        ];
        for (name, cut) in cuts {
            let mut history = started();
            assert_eq!(cut(&mut history), None, "{name} draws sharp");
            // The tick after the cut blurs against the cut, not before it.
            let time = if name == "time going backwards" {
                0.5 + TICK
            } else if name == "a step over 0.1 s" {
                1.0 + 2.0 * TICK + 0.11
            } else {
                later + TICK
            };
            if name != "time that is not a number" {
                let shot = match name {
                    "another camera" => Frame::new(time, ("other", "scene")),
                    "another scene" => Frame::new(time, ("camera", "next")),
                    _ => frame(time),
                };
                let (projection, size) = match name {
                    "another projection" => (
                        Mat4::perspective_rh(80_f32.to_radians(), 16.0 / 9.0, 0.1, 1000.0),
                        SIZE,
                    ),
                    "another size" => (projection(), [960, 540]),
                    _ => (projection(), SIZE),
                };
                assert_eq!(
                    history.advance(shot, a, projection, size),
                    Some(Step {
                        previous: b,
                        ticks: 1
                    }),
                    "{name}"
                );
            }
        }
        // Six ticks, 0.1 s, still blur; seven do not.
        let mut history = started();
        let mut time = 1.0 + TICK;
        for _ in 0..6 {
            time += TICK;
        }
        let step = advance(&mut history, frame(time), a).unwrap();
        assert_eq!(step.ticks, 6);
        let mut history = started();
        assert_eq!(advance(&mut history, frame(time + TICK), a), None);
    }

    fn centre_ndc() -> Vec2 {
        // The centre of the pixel just right of the middle.
        Vec2::new(1.0 / SIZE[0] as f32, -1.0 / SIZE[1] as f32)
    }

    #[test]
    fn a_turn_of_one_degree_a_tick_blurs_by_its_length_on_screen() {
        let step = Step {
            previous: camera(0.0, Vec3::ZERO),
            ticks: 1,
        };
        let now = camera(1.0, Vec3::ZERO);
        // tan(1 degree) / tan(30 degrees) of half the height.
        let expected = 1_f32.to_radians().tan() / 30_f32.to_radians().tan() * 540.0;
        for depth in [0.5, 0.99, 1.0] {
            let blur = Blur::new(Some(step), now, 1.0).pixels(centre_ndc(), depth, SIZE);
            assert!(
                (blur.length() - expected).abs() < 0.05,
                "depth {depth}: {blur} against {expected}"
            );
            assert!(blur.y.abs() < 0.01, "a turn blurs sideways: {blur}");
            // Half strength draws half of it.
            let half = Blur::new(Some(step), now, 0.5).pixels(centre_ndc(), depth, SIZE);
            assert!((half.length() - expected / 2.0).abs() < 0.05, "{half}");
        }
        // The same turn over two ticks is half as fast.
        let slow =
            Blur::new(Some(Step { ticks: 2, ..step }), now, 1.0).pixels(centre_ndc(), 0.5, SIZE);
        assert!((slow.length() - expected / 2.0).abs() < 0.05, "{slow}");
        // A sharp frame and a still camera draw nothing.
        assert_eq!(
            Blur::new(None, now, 1.0).pixels(centre_ndc(), 0.5, SIZE),
            Vec2::ZERO
        );
        let still = Blur::new(
            Some(Step {
                previous: now,
                ticks: 1,
            }),
            now,
            1.0,
        );
        assert!(still.pixels(centre_ndc(), 0.5, SIZE).length() < 0.01);
        assert!(still.reproject.abs_diff_eq(Mat4::IDENTITY, 1.0e-12));
    }

    #[test]
    fn moving_straight_ahead_leaves_the_centre_sharp() {
        let step = Step {
            previous: camera(0.0, Vec3::new(0.0, 0.0, 0.5)),
            ticks: 1,
        };
        let blur = Blur::new(Some(step), camera(0.0, Vec3::ZERO), 1.0);
        let middle = blur.pixels(Vec2::ZERO, 0.95, SIZE);
        assert!(middle.length() < 1.0e-3, "{middle}");
        // Towards the edges the view streams outwards.
        let edge = blur.pixels(Vec2::new(0.8, 0.0), 0.95, SIZE);
        assert!(edge.x < -1.0 && edge.y.abs() < 1.0e-3, "{edge}");
    }

    #[test]
    fn the_longest_blur_is_five_percent_of_the_height() {
        let step = Step {
            previous: camera(0.0, Vec3::ZERO),
            ticks: 1,
        };
        for size in [SIZE, [960, 540], [640, 1000]] {
            let blur = Blur::new(Some(step), camera(10.0, Vec3::ZERO), 1.0).pixels(
                centre_ndc(),
                0.5,
                size,
            );
            assert!(
                (blur.length() - 0.05 * size[1] as f32).abs() < 1.0e-3,
                "{size:?}: {blur}"
            );
            assert!(blur.x < 0.0, "kept its direction: {blur}");
        }
        assert_eq!(longest([1920, 1080]), 54.0);
    }

    #[test]
    fn quality_names_its_sample_count() {
        assert_eq!(
            [
                MotionBlurQuality::Low,
                MotionBlurQuality::Medium,
                MotionBlurQuality::High
            ]
            .map(MotionBlurQuality::samples),
            [4, 8, 16]
        );
    }

    #[test]
    fn turned_off_it_keeps_nothing() {
        let motion = Motion::default();
        assert!(!motion.allocated());
        assert!(motion.output().is_none());
        assert!(motion.history.key.is_none());
    }
}
