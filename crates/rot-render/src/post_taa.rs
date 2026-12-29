//! Temporal anti-aliasing, first in the post stack. Each draw moves the
//! camera by a sub-pixel Halton(2, 3) offset, and the resolve blends the
//! draw into a history the view keeps from its earlier draws.
//!
//! A still frame (the same shot, matrices, size, game time and content)
//! averages [`STILL_DRAWS`] draws and then holds: no offset, the history
//! copied into the scene image and no repaint, so redraws are identical.
//! A moving frame puts the history back through depth and the previous
//! drawn view-projection, clamps it to the current pixel's 3 x 3
//! neighbourhood in YCoCg and blends this draw in at [`MOVING_WEIGHT`],
//! weighted by luma. On the first draw of a step of game time, a pixel
//! whose 3 x 3 nearest surface has a motion vector ([`super::post_velocity`])
//! follows that vector instead, so an object moving under a still camera
//! leaves no trail. Particles and transparent surfaces have no vectors and
//! no history mask.
use super::post_motion::{continues, reprojection, shot_key, Frame, ShotKey};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec2, Vec3};

const FORMAT: wgpu::TextureFormat = super::HDR_COLOR;

/// Draws a still frame averages before it holds.
pub(super) const STILL_DRAWS: u32 = 8;

/// The share of a moving frame's new draw in the blend; the history keeps
/// the rest.
pub(super) const MOVING_WEIGHT: f32 = 0.1;

/// The radical inverse of `index` in `base`: its digits mirrored about the
/// point, 0..1.
fn radical_inverse(base: u32, mut index: u32) -> f32 {
    let mut result = 0.0_f64;
    let mut digit = 1.0 / f64::from(base);
    while index > 0 {
        result += f64::from(index % base) * digit;
        index /= base;
        digit /= f64::from(base);
    }
    result as f32
}

/// The sub-pixel offset of draw `index`, in pixels with x right and y
/// down, from -0.5 to 0.5: the Halton(2, 3) point less one half. Index 0,
/// the draw after a reset, has no offset.
pub(super) fn jitter(index: u32) -> Vec2 {
    if index == 0 {
        return Vec2::ZERO;
    }
    Vec2::new(radical_inverse(2, index), radical_inverse(3, index)) - Vec2::splat(0.5)
}

/// `view_projection` with the image moved by `offset` pixels on a target of
/// `size` pixels.
pub(super) fn jittered(view_projection: Mat4, offset: Vec2, size: [u32; 2]) -> Mat4 {
    if offset == Vec2::ZERO {
        return view_projection;
    }
    let shift = Vec3::new(
        2.0 * offset.x / size[0].max(1) as f32,
        -2.0 * offset.y / size[1].max(1) as f32,
        0.0,
    );
    // Clip x and y move by the offset times w: the same pixels at any depth.
    Mat4::from_translation(shift) * view_projection
}

/// What one draw does with the history.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Step {
    /// Start again from this draw, which has no offset.
    Reset,
    /// The camera and scene have not moved: average this draw in with this
    /// weight.
    Still { weight: f32 },
    /// Put the history back through depth and this matrix, from this
    /// draw's clip space to the previous draw's, clamp it and blend.
    Moving { reproject: Mat4 },
    /// The still frame is settled: show the history.
    Hold,
}

/// One draw's step, its camera offset in pixels and whether the view must
/// draw again to settle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Plan {
    pub step: Step,
    pub jitter: Vec2,
    pub repaint: bool,
}

/// What the still test compares besides the camera, its size and game
/// time.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Content {
    /// What is drawn, by identity.
    pub id: u64,
    /// This draw uploaded new instances, lighting or display settings.
    pub changed: bool,
    /// A render texture is sampled: its image can change while everything
    /// else holds still, so the frame never holds.
    pub live: bool,
}

/// The draws a view's history holds.
#[derive(Default)]
pub(super) struct History {
    /// The shot, projection and size the history belongs to.
    key: Option<ShotKey>,
    time: f32,
    /// The view-projection drawn last, without its offset, by bits.
    drawn: [u32; 16],
    /// What was drawn, by identity.
    content: u64,
    /// The draws a still history averages.
    count: u32,
    /// The next draw's offset index; it moves on per draw, not with time.
    index: u32,
    /// The view drew without TAA since, as a capture does: what it uploaded
    /// is not news to the next draw, so that draw cannot count as still.
    interrupted: bool,
}

impl History {
    /// Which of the eight offsets the last planned draw took.
    pub fn draw(&self) -> u32 {
        (self.index + STILL_DRAWS - 1) % STILL_DRAWS
    }

    /// Plan this draw and record it. `view_projection` is the camera
    /// without an offset.
    pub fn plan(
        &mut self,
        frame: Frame,
        view_projection: Mat4,
        projection: Mat4,
        size: [u32; 2],
        content: Content,
    ) -> Plan {
        let key = Some(shot_key(frame, projection, size));
        let drawn = view_projection.to_cols_array().map(f32::to_bits);
        if self.key != key || !continues(frame.time - self.time) {
            *self = Self {
                key,
                time: frame.time,
                drawn,
                content: content.id,
                count: 1,
                index: 1,
                interrupted: false,
            };
            return Plan {
                step: Step::Reset,
                jitter: Vec2::ZERO,
                repaint: true,
            };
        }
        let unchanged = frame.time == self.time
            && drawn == self.drawn
            && content.id == self.content
            && !content.changed
            && !self.interrupted;
        let still = unchanged && !content.live;
        self.interrupted = false;
        let previous = Mat4::from_cols_array(&self.drawn.map(f32::from_bits));
        self.time = frame.time;
        self.drawn = drawn;
        self.content = content.id;
        if still && self.count >= STILL_DRAWS {
            return Plan {
                step: Step::Hold,
                jitter: Vec2::ZERO,
                repaint: false,
            };
        }
        let offset = jitter(self.index);
        self.index = (self.index + 1) % STILL_DRAWS;
        if still {
            self.count += 1;
            Plan {
                step: Step::Still {
                    weight: 1.0 / self.count as f32,
                },
                jitter: offset,
                repaint: self.count < STILL_DRAWS,
            }
        } else {
            // The blended history counts as one draw of the still frame
            // that may follow. A draw that differs only by a render
            // texture asks for no other, or a view showing one would never
            // stop redrawing.
            self.count = 1;
            Plan {
                step: Step::Moving {
                    reproject: reprojection(previous, view_projection),
                },
                jitter: offset,
                repaint: !unchanged,
            }
        }
    }
}

#[repr(C, align(16))]
#[derive(Clone, Copy, PartialEq, Pod, Zeroable)]
struct TaaUniform {
    reproject: [f32; 16],
    /// x: this draw's weight, y: 1 for a still frame's plain average,
    /// z: 1 where the velocity image holds vectors since the last draw.
    params: [f32; 4],
    /// xy: size in pixels, zw: 1 / size.
    sizes: [f32; 4],
}

/// The resolve pipeline, made the first time a view runs TAA.
pub(super) struct TaaShared {
    layout: wgpu::BindGroupLayout,
    resolve: wgpu::RenderPipeline,
}

impl TaaShared {
    pub fn new(device: &wgpu::Device) -> Self {
        use super::post_lens::{fullscreen, sampler_entry, texture_entry, uniform_entry};
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("post temporal aa layout"),
            entries: &[
                uniform_entry(0, size_of::<TaaUniform>()),
                texture_entry(1, true),
                texture_entry(2, true),
                sampler_entry(3),
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                texture_entry(5, false),
            ],
        });
        let shader = device.create_shader_module(wgpu::include_wgsl!("post_taa.wgsl"));
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("post temporal aa pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        Self {
            resolve: fullscreen(
                device,
                "post temporal aa",
                &shader,
                &pipeline_layout,
                "fs_resolve",
                1,
            ),
            layout,
        }
    }
}

/// The scene colour and depth views a bind group was made for, by address.
type BindKey = (usize, usize);

struct Targets {
    size: [u32; 2],
    uniform: wgpu::Buffer,
    history: [wgpu::TextureView; 2],
    /// The history the next draw reads.
    current: usize,
    /// For each history read: the bind group and what it was made for,
    /// with the velocity image.
    binds: [Option<(BindKey, wgpu::TextureView, wgpu::BindGroup)>; 2],
}

/// What one TAA draw reads.
pub(super) struct TaaInput<'a> {
    pub shared: &'a TaaShared,
    pub sampler: &'a wgpu::Sampler,
    pub plan: Plan,
    pub size: [u32; 2],
    /// The scene colour this draw made; the result is copied back into it.
    pub color: &'a wgpu::TextureView,
    pub depth: &'a wgpu::TextureView,
    /// The vectors of draws that moved since the previous draw.
    pub velocity: super::post_velocity::Vectors<'a>,
}

/// One view's temporal anti-aliasing: nothing at all until TAA is chosen.
#[derive(Default)]
pub(super) struct Taa {
    pub history: History,
    targets: Option<Targets>,
}

impl Taa {
    /// Whether this view holds history images.
    #[cfg(test)]
    pub fn allocated(&self) -> bool {
        self.targets.is_some()
    }

    /// TAA is not chosen: drop the history and its images.
    pub fn release(&mut self) {
        *self = Self::default();
    }

    /// TAA is chosen but this draw did not run it, as for a capture in the
    /// same view: the history is kept and the next draw blends as a moving
    /// frame.
    pub fn interrupt(&mut self) {
        self.history.interrupted = true;
    }

    pub fn invalidate_views(&mut self) {
        if let Some(targets) = &mut self.targets {
            targets.binds = [None, None];
        }
    }

    /// Resolve this draw into the history and copy the result into the
    /// scene colour.
    pub fn run(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        input: TaaInput<'_>,
        debugger: Option<&mut crate::frame_debugger::Builder>,
        timer: &mut crate::profiler::PassTimer<'_>,
    ) {
        if self.targets.as_ref().is_none_or(|t| t.size != input.size) {
            let history = || {
                device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: Some("post temporal aa history"),
                        size: extent(input.size),
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: FORMAT,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                            | wgpu::TextureUsages::TEXTURE_BINDING
                            | wgpu::TextureUsages::COPY_SRC
                            | wgpu::TextureUsages::COPY_DST,
                        view_formats: &[],
                    })
                    .create_view(&Default::default())
            };
            self.targets = Some(Targets {
                size: input.size,
                uniform: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("post temporal aa uniform"),
                    size: size_of::<TaaUniform>() as u64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }),
                history: [history(), history()],
                current: 0,
                binds: [None, None],
            });
        }
        let targets = self.targets.as_mut().expect("allocated");
        let copy = |encoder: &mut wgpu::CommandEncoder,
                    from: &wgpu::TextureView,
                    to: &wgpu::TextureView| {
            encoder.copy_texture_to_texture(
                from.texture().as_image_copy(),
                to.texture().as_image_copy(),
                extent(input.size),
            );
        };
        let (weight, still, reproject) = match input.plan.step {
            Step::Reset => {
                copy(encoder, input.color, &targets.history[targets.current]);
                (None, false, Mat4::IDENTITY)
            }
            Step::Hold => {
                copy(encoder, &targets.history[targets.current], input.color);
                (None, false, Mat4::IDENTITY)
            }
            Step::Still { weight } => (Some(weight), true, Mat4::IDENTITY),
            Step::Moving { reproject } => (Some(MOVING_WEIGHT), false, reproject),
        };
        if let Some(weight) = weight {
            let read = targets.current;
            let key = (
                input.color as *const wgpu::TextureView as usize,
                input.depth as *const wgpu::TextureView as usize,
            );
            if targets.binds[read]
                .as_ref()
                .is_none_or(|(k, velocity, _)| *k != key || velocity != input.velocity.view)
            {
                let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("post temporal aa bind"),
                    layout: &input.shared.layout,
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
                            resource: wgpu::BindingResource::TextureView(&targets.history[read]),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: wgpu::BindingResource::Sampler(input.sampler),
                        },
                        wgpu::BindGroupEntry {
                            binding: 4,
                            resource: wgpu::BindingResource::TextureView(input.depth),
                        },
                        wgpu::BindGroupEntry {
                            binding: 5,
                            resource: wgpu::BindingResource::TextureView(input.velocity.view),
                        },
                    ],
                });
                targets.binds[read] = Some((key, input.velocity.view.clone(), bind));
            }
            let [width, height] = input.size.map(|v| v as f32);
            let uniform = TaaUniform {
                reproject: reproject.to_cols_array(),
                params: [
                    weight,
                    f32::from(u8::from(still)),
                    f32::from(u8::from(input.velocity.set)),
                    0.0,
                ],
                sizes: [width, height, 1.0 / width, 1.0 / height],
            };
            queue.write_buffer(&targets.uniform, 0, bytemuck::bytes_of(&uniform));
            let write = 1 - read;
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("post temporal aa pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &targets.history[write],
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    timestamp_writes: timer.render(crate::profiler::GpuPass::TemporalAa),
                    ..Default::default()
                });
                pass.set_pipeline(&input.shared.resolve);
                pass.set_bind_group(0, &targets.binds[read].as_ref().expect("made").2, &[]);
                pass.draw(0..3, 0..1);
            }
            targets.current = write;
            copy(encoder, &targets.history[write], input.color);
        }
        if let Some(debugger) = debugger {
            use crate::frame_debugger::{Pass, Preview};
            debugger.fullscreen(
                device,
                encoder,
                Pass::TemporalAa,
                input.size,
                &targets.history[targets.current],
                Preview::Color,
            );
        }
    }
}

fn extent([width, height]: [u32; 2]) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{Quat, Vec4};

    const SIZE: [u32; 2] = [320, 180];
    const TICK: f32 = 1.0 / 60.0;

    fn projection() -> Mat4 {
        Mat4::perspective_rh(60_f32.to_radians(), 16.0 / 9.0, 0.1, 100.0)
    }

    /// A camera at the origin turned `yaw` degrees to the left.
    fn camera(yaw: f32) -> Mat4 {
        projection()
            * Mat4::from_rotation_translation(Quat::from_rotation_y(yaw.to_radians()), Vec3::ZERO)
                .inverse()
    }

    fn frame(time: f32) -> Frame {
        Frame::new(time, ("camera", "scene"))
    }

    fn content(id: u64) -> Content {
        Content {
            id,
            ..Content::default()
        }
    }

    fn plan(history: &mut History, frame: Frame, vp: Mat4) -> Plan {
        history.plan(frame, vp, projection(), SIZE, content(7))
    }

    #[test]
    fn the_offsets_are_halton_two_three_less_one_half() {
        let expected = [
            (0.0, 0.0),
            (0.0, 1.0 / 3.0 - 0.5),
            (-0.25, 2.0 / 3.0 - 0.5),
            (0.25, 1.0 / 9.0 - 0.5),
            (-0.375, 4.0 / 9.0 - 0.5),
            (0.125, 7.0 / 9.0 - 0.5),
            (-0.125, 2.0 / 9.0 - 0.5),
            (0.375, 5.0 / 9.0 - 0.5),
        ];
        for (index, (x, y)) in expected.into_iter().enumerate() {
            let offset = jitter(index as u32);
            assert!(
                (offset - Vec2::new(x, y)).length() < 1.0e-6,
                "{index}: {offset}"
            );
        }
        // Eight draws spread over the pixel: every offset stays inside it,
        // no two are closer than a sixth of a pixel, and they centre on it
        // within a twentieth.
        let offsets: Vec<Vec2> = (0..STILL_DRAWS).map(jitter).collect();
        for (a, first) in offsets.iter().enumerate() {
            assert!(first.abs().max_element() <= 0.5);
            for second in &offsets[a + 1..] {
                assert!(first.distance(*second) > 0.16, "{first} {second}");
            }
        }
        let mean = offsets.iter().sum::<Vec2>() / STILL_DRAWS as f32;
        assert!(mean.length() < 0.05, "{mean}");
    }

    /// Where a world point lands, in pixels with y down.
    fn pixel(vp: Mat4, world: Vec3) -> Vec2 {
        let clip = vp * world.extend(1.0);
        let ndc = clip.truncate().truncate() / clip.w;
        Vec2::new(
            (ndc.x + 1.0) * 0.5 * SIZE[0] as f32,
            (1.0 - ndc.y) * 0.5 * SIZE[1] as f32,
        )
    }

    #[test]
    fn an_offset_moves_the_image_by_that_fraction_of_a_pixel() {
        let orthographic = Mat4::orthographic_rh(-4.0, 4.0, -2.25, 2.25, 0.1, 100.0)
            * Mat4::look_at_rh(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, Vec3::Y);
        for vp in [camera(10.0), orthographic] {
            for index in 1..STILL_DRAWS {
                let offset = jitter(index);
                let moved = jittered(vp, offset, SIZE);
                for world in [
                    Vec3::new(-0.3, 0.2, -2.0),
                    Vec3::new(1.5, -0.7, -30.0),
                    Vec3::new(0.0, 0.0, -0.5),
                ] {
                    let shift = pixel(moved, world) - pixel(vp, world);
                    assert!(
                        (shift - offset).length() < 1.0e-3,
                        "{index}: {shift} for {offset}"
                    );
                }
                // Depth does not move.
                let point = Vec4::new(0.4, -0.2, -6.0, 1.0);
                let (a, b) = (vp * point, moved * point);
                assert!((a.z / a.w - b.z / b.w).abs() < 1.0e-6);
            }
        }
        assert_eq!(jittered(camera(3.0), Vec2::ZERO, SIZE), camera(3.0));
    }

    #[test]
    fn a_still_frame_averages_eight_draws_then_holds() {
        let vp = camera(0.0);
        let mut history = History::default();
        let first = plan(&mut history, frame(1.0), vp);
        assert_eq!(
            first,
            Plan {
                step: Step::Reset,
                jitter: Vec2::ZERO,
                repaint: true
            },
            "the first draw has no offset"
        );
        let mut weights = Vec::new();
        for draw in 2..=STILL_DRAWS {
            let next = plan(&mut history, frame(1.0), vp);
            let Step::Still { weight } = next.step else {
                panic!("draw {draw}: {next:?}");
            };
            weights.push(weight);
            assert_eq!(next.jitter, jitter(draw - 1), "draw {draw}");
            assert_eq!(next.repaint, draw < STILL_DRAWS, "draw {draw}");
        }
        assert_eq!(
            weights,
            [2, 3, 4, 5, 6, 7, 8].map(|count| 1.0 / count as f32),
            "a running average of the draws"
        );
        // Accumulation stops at eight: later redraws hold, unmoved, and
        // ask for nothing.
        for _ in 0..20 {
            assert_eq!(
                plan(&mut history, frame(1.0), vp),
                Plan {
                    step: Step::Hold,
                    jitter: Vec2::ZERO,
                    repaint: false
                }
            );
        }
    }

    #[test]
    fn a_moving_frame_blends_and_the_next_still_one_settles() {
        let (a, b) = (camera(0.0), camera(1.0));
        let mut history = History::default();
        plan(&mut history, frame(1.0), a);
        // The camera turns at the same game time, as a blend does while
        // paused: the history goes back through the previous drawn camera.
        let turned = plan(&mut history, frame(1.0), b);
        assert!(turned.repaint);
        let Step::Moving { reproject } = turned.step else {
            panic!("{turned:?}");
        };
        assert!(reproject.abs_diff_eq(reprojection(a, b), 1.0e-6));
        // Game time moves on with the camera still: still a moving frame.
        let ticked = plan(&mut history, frame(1.0 + TICK), b);
        let Step::Moving { reproject } = ticked.step else {
            panic!("{ticked:?}");
        };
        assert!(reproject.abs_diff_eq(Mat4::IDENTITY, 1.0e-5));
        // So is a new upload or new content under a still camera.
        assert!(matches!(
            history
                .plan(
                    frame(1.0 + TICK),
                    b,
                    projection(),
                    SIZE,
                    Content {
                        changed: true,
                        ..content(7)
                    }
                )
                .step,
            Step::Moving { .. }
        ));
        assert!(matches!(
            history
                .plan(frame(1.0 + TICK), b, projection(), SIZE, content(8))
                .step,
            Step::Moving { .. }
        ));
        // Then the view stops: seven more draws and it holds.
        for draw in 2..=STILL_DRAWS {
            let still = history.plan(frame(1.0 + TICK), b, projection(), SIZE, content(8));
            assert_eq!(
                still.step,
                Step::Still {
                    weight: 1.0 / draw as f32
                }
            );
        }
        assert_eq!(
            history
                .plan(frame(1.0 + TICK), b, projection(), SIZE, content(8))
                .step,
            Step::Hold
        );
    }

    /// One draw after a cut, by name.
    type Cut = (&'static str, Box<dyn Fn(&mut History) -> Plan>);

    #[test]
    fn each_reset_rule_starts_again_from_a_draw_without_offset() {
        let vp = camera(0.0);
        let settled = || {
            let mut history = History::default();
            for _ in 0..12 {
                plan(&mut history, frame(1.0), vp);
            }
            assert_eq!(plan(&mut history, frame(1.0), vp).step, Step::Hold);
            history
        };
        let wide = Mat4::perspective_rh(80_f32.to_radians(), 16.0 / 9.0, 0.1, 100.0);
        let cuts: [Cut; 7] = [
            (
                "another camera",
                Box::new(move |h| plan(h, Frame::new(1.0, ("other", "scene")), vp)),
            ),
            (
                "another scene",
                Box::new(move |h| plan(h, Frame::new(1.0, ("camera", "next")), vp)),
            ),
            (
                "time going backwards",
                Box::new(move |h| plan(h, frame(0.5), vp)),
            ),
            (
                "a step over 0.1 s",
                Box::new(move |h| plan(h, frame(1.11), vp)),
            ),
            (
                "time that is not a number",
                Box::new(move |h| plan(h, frame(f32::NAN), vp)),
            ),
            (
                "another projection",
                Box::new(move |h| h.plan(frame(1.0), vp, wide, SIZE, content(7))),
            ),
            (
                "another size",
                Box::new(move |h| h.plan(frame(1.0), vp, projection(), [160, 90], content(7))),
            ),
        ];
        for (name, cut) in cuts {
            let mut history = settled();
            assert_eq!(
                cut(&mut history),
                Plan {
                    step: Step::Reset,
                    jitter: Vec2::ZERO,
                    repaint: true
                },
                "{name}"
            );
        }
        // Six ticks, 0.1 s, keep the history; one more does not.
        let mut history = settled();
        assert!(matches!(
            plan(&mut history, frame(1.0 + 6.0 * TICK), vp).step,
            Step::Moving { .. }
        ));
        let mut history = settled();
        assert_eq!(
            plan(&mut history, frame(1.0 + 7.0 * TICK), vp).step,
            Step::Reset
        );
        // A view that drew without TAA in between, as a capture does, keeps
        // its history but blends the next draw as a moving one, then
        // settles again.
        let mut taa = Taa {
            history: settled(),
            targets: None,
        };
        taa.interrupt();
        let after = plan(&mut taa.history, frame(1.0), vp);
        assert!(matches!(after.step, Step::Moving { .. }), "{after:?}");
        assert!(after.repaint);
        assert!(matches!(
            plan(&mut taa.history, frame(1.0), vp).step,
            Step::Still { .. }
        ));
    }

    #[test]
    fn a_frame_with_a_render_texture_never_holds_and_asks_for_nothing_more() {
        let vp = camera(0.0);
        let mut history = History::default();
        let live = Content {
            live: true,
            ..content(7)
        };
        history.plan(frame(1.0), vp, projection(), SIZE, live);
        for _ in 0..12 {
            let next = history.plan(frame(1.0), vp, projection(), SIZE, live);
            assert!(matches!(next.step, Step::Moving { .. }), "{next:?}");
            assert!(
                !next.repaint,
                "a still view with a render texture redraws forever"
            );
        }
        // The camera turns: that draw asks for the next, as any move does.
        let turned = history.plan(frame(1.0), camera(1.0), projection(), SIZE, live);
        assert!(turned.repaint);
    }

    #[test]
    fn the_offset_index_moves_on_per_draw_not_with_time() {
        let mut history = History::default();
        plan(&mut history, frame(1.0), camera(0.0));
        // Two draws at the same time and turn, then one a tick later: three
        // offsets in turn, each draw its own.
        let offsets: Vec<Vec2> = [(1.0, 1.0), (1.0, 1.0), (1.0 + TICK, 2.0), (1.0 + TICK, 3.0)]
            .into_iter()
            .map(|(time, yaw)| plan(&mut history, frame(time), camera(yaw)).jitter)
            .collect();
        assert_eq!(offsets, (1..5).map(jitter).collect::<Vec<_>>());
    }

    #[test]
    fn turned_off_it_keeps_nothing() {
        let mut taa = Taa::default();
        assert!(!taa.allocated());
        plan(&mut taa.history, frame(1.0), camera(0.0));
        taa.release();
        assert!(!taa.allocated());
        assert!(taa.history.key.is_none());
    }
}
