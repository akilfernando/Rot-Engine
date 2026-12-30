//! The lookup table after the tonemapper, in the composite draw.
//!
//! With every effect off nothing here is made or bound: the composite uses
//! its own pipeline, bind group and shader source. While one is on, the
//! view draws with a variant of the composite whose source adds the
//! effects at fixed points and a second bind group: a small uniform, the
//! lookup strip (or a 1x1 stand-in) and a clamped, filtered sampler.
use std::sync::Arc;

use rot_assets::{Texture, TextureFormat, TextureRole};
use rot_scene::PostProcess;

use crate::camera_presentation::composite_pipeline;

/// Where the composite gives the screen colour shader its turn.
const HOOK: &str = "    // Screen color effect\n";

/// Why a lookup table cannot be used. The texture's ID comes first in the
/// message a host shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LookupProblem {
    /// The ID names no loaded texture: not imported, or still importing.
    Missing,
    /// It was imported as colour, so it is not read as stored.
    Role,
    /// Its size is not a strip; the text names the sizes that work.
    Shape(String),
}

impl std::fmt::Display for LookupProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing => f.write_str("is not imported"),
            Self::Role => f.write_str("must be imported as Linear data"),
            Self::Shape(shape) => f.write_str(shape),
        }
    }
}

/// The number of squares in a lookup table, or why it cannot grade.
pub fn lookup_table(texture: Option<&Texture>) -> Result<u32, LookupProblem> {
    let texture = texture.ok_or(LookupProblem::Missing)?;
    if texture.role != TextureRole::Data || texture.format != TextureFormat::Rgba8Unorm {
        return Err(LookupProblem::Role);
    }
    let squares = rot_scene::post_effects::lut_layout(texture.width, texture.height)
        .map_err(LookupProblem::Shape)?;
    let level = texture.mips.first().ok_or(LookupProblem::Missing)?;
    if level.width != texture.width
        || level.height != texture.height
        || level.bytes.len() != texture.width as usize * texture.height as usize * 4
    {
        return Err(LookupProblem::Missing);
    }
    Ok(squares)
}

/// What one view needs beyond the scene's post-processing values: the
/// resolved lookup texture and the grain's frame. The default, for render
/// textures, draws no effect.
#[derive(Clone, Debug, Default)]
pub(crate) struct Input {
    screen: bool,
    lookup: Option<(Arc<Texture>, u32)>,
    frame: u32,
    /// The view's game clock, which a screen color shader may read.
    seconds: f32,
}

impl Input {
    /// `seconds` is the view's game clock: Play time, or the editor's
    /// own clock while it animates materials.
    pub(crate) fn new(
        post: Option<&PostProcess>,
        textures: &std::collections::BTreeMap<String, Arc<Texture>>,
        seconds: f32,
    ) -> Self {
        let lookup = post
            .and_then(|post| post.color_lookup.active_texture())
            .and_then(|id| {
                let texture = textures.get(id)?;
                let squares = lookup_table(Some(texture)).ok()?;
                Some((Arc::clone(texture), squares))
            });
        Self {
            screen: true,
            lookup,
            frame: rot_scene::post_effects::grain_frame(seconds),
            seconds,
        }
    }

    /// What a kept image compares (`still_image`).
    pub(crate) fn sum(&self, sum: &mut crate::still_image::Sum) {
        if let Some((texture, squares)) = &self.lookup {
            sum.shared(texture);
            sum.add(*squares);
        }
        sum.add((self.screen, self.frame, self.seconds.to_bits()));
    }

    /// The view's game clock in seconds; 0 for a render texture.
    pub(crate) fn seconds(&self) -> f32 {
        self.seconds
    }
}

/// The uniform for a frame, or `None` while every effect is off. `aspect`
/// is the view's width over its height.
pub(crate) fn packet(
    post: &PostProcess,
    input: &Input,
    lit_hdr: bool,
    aspect: f32,
) -> Option<[[f32; 4]; 4]> {
    if !lit_hdr || !input.screen {
        return None;
    }
    let lookup = input
        .lookup
        .as_ref()
        .filter(|_| post.color_lookup.strength > 0.0)
        .map_or([0.0; 4], |(_, squares)| {
            [post.color_lookup.strength, *squares as f32, 0.0, 0.0]
        });
    let grain = &post.film_grain;
    let grain = if grain.strength > 0.0 {
        [
            grain.strength,
            rot_scene::post_effects::GRAIN_REFERENCE_HEIGHT / grain.size,
            input.frame as f32,
            if aspect.is_finite() && aspect > 0.0 {
                aspect
            } else {
                1.0
            },
        ]
    } else {
        [0.0; 4]
    };
    let fringe = post.chromatic_aberration.strength;
    let fringe = if fringe > 0.0 {
        [
            fringe * rot_scene::post_effects::ABERRATION_CORNER_SHIFT,
            0.0,
            0.0,
            0.0,
        ]
    } else {
        [0.0; 4]
    };
    let packet = [lookup, grain, fringe, [0.0; 4]];
    (packet != [[0.0; 4]; 4]).then_some(packet)
}

/// The composite's read of the scene image, which aberration replaces.
const RAW: &str = "    let raw = textureSampleLevel(image, image_sampler, uv, 0.0).rgb;\n";

/// The composite source with the effects added at their places.
pub(crate) fn source(composite: &str) -> String {
    assert_eq!(composite.matches(HOOK).count(), 1, "one screen colour hook");
    assert_eq!(composite.matches(RAW).count(), 1, "one scene image read");
    let composite = composite.replacen(RAW, "    let raw = rot_post_raw(uv);\n", 1);
    let mut source = composite.replacen(
        HOOK,
        &format!("    rgb = rot_post_lookup(rgb);\n{HOOK}    rgb = rot_post_grain(rgb, uv);\n"),
        1,
    );
    source.push('\n');
    source.push_str(include_str!("post_extras.wgsl"));
    source
}

/// The layout, pipelines and stand-ins every view shares; made the first
/// time a view turns an effect on.
pub(crate) struct Shared {
    pub(crate) layout: wgpu::BindGroupLayout,
    pub(crate) pipeline_layout: wgpu::PipelineLayout,
    /// Draws into the host's pass, in its format.
    pub(crate) host: wgpu::RenderPipeline,
    /// Draws a Game camera region into the presentation target.
    pub(crate) region: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    stand_in: wgpu::TextureView,
}

impl Shared {
    pub(crate) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        composite_layout: &wgpu::BindGroupLayout,
        output: wgpu::TextureFormat,
    ) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("post effects"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(64),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("post effects composite layout"),
            bind_group_layouts: &[Some(composite_layout), Some(&layout)],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("post effects composite"),
            source: wgpu::ShaderSource::Wgsl(source(include_str!("composite.wgsl")).into()),
        });
        let (host, region) = pipelines(device, &shader, &pipeline_layout, output);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("lookup table"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let stand_in = table_texture(device, queue, 1, 1, &[255, 255, 255, 255]);
        Self {
            layout,
            pipeline_layout,
            host,
            region,
            sampler,
            stand_in,
        }
    }
}

/// The host and region pipelines of one composite module.
pub(crate) fn pipelines(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    output: wgpu::TextureFormat,
) -> (wgpu::RenderPipeline, wgpu::RenderPipeline) {
    let entry = if output.is_srgb() {
        "fs_display"
    } else {
        "fs_display_gamma"
    };
    let host = composite_pipeline(device, shader, entry, output, Some(layout));
    let region = if output == crate::COLOR {
        host.clone()
    } else {
        composite_pipeline(device, shader, "fs_display", crate::COLOR, Some(layout))
    };
    (host, region)
}

fn table_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    width: u32,
    height: u32,
    bytes: &[u8],
) -> wgpu::TextureView {
    let size = wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("lookup table"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        texture.as_image_copy(),
        bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width * 4),
            rows_per_image: Some(height),
        },
        size,
    );
    texture.create_view(&Default::default())
}

/// One view's uniform, lookup strip and bind group, while an effect is on.
pub(crate) struct ViewExtras {
    uniform: wgpu::Buffer,
    packet: [[f32; 4]; 4],
    /// The texture the strip was uploaded from, by identity.
    table: Option<(Arc<Texture>, wgpu::TextureView)>,
    pub(crate) bind: wgpu::BindGroup,
}

impl ViewExtras {
    /// Bring a view's state up to date with this frame. Returns whether
    /// the image changes.
    pub(crate) fn prepare(
        slot: &mut Option<Self>,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        shared: &Shared,
        input: &Input,
        packet: Option<[[f32; 4]; 4]>,
    ) -> bool {
        let Some(packet) = packet else {
            return slot.take().is_some();
        };
        let lookup = input.lookup.as_ref().map(|(texture, _)| texture);
        if let Some(view) = slot.as_mut() {
            let same_table = match (&view.table, lookup) {
                (Some((uploaded, _)), Some(texture)) => Arc::ptr_eq(uploaded, texture),
                (None, None) => true,
                _ => false,
            };
            if same_table {
                if view.packet == packet {
                    return false;
                }
                queue.write_buffer(&view.uniform, 0, bytemuck::cast_slice(&packet));
                view.packet = packet;
                return true;
            }
        }
        let uniform = slot.take().map_or_else(
            || {
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("post effects"),
                    size: 64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                })
            },
            |view| view.uniform,
        );
        queue.write_buffer(&uniform, 0, bytemuck::cast_slice(&packet));
        let table = lookup.map(|texture| {
            let level = &texture.mips[0];
            let view = table_texture(device, queue, level.width, level.height, &level.bytes);
            (Arc::clone(texture), view)
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("post effects"),
            layout: &shared.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(
                        table.as_ref().map_or(&shared.stand_in, |(_, view)| view),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&shared.sampler),
                },
            ],
        });
        *slot = Some(Self {
            uniform,
            packet,
            table,
            bind,
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_assets::TextureMip;
    use rot_scene::post_effects::ColorLookupSettings;

    pub(crate) fn strip(squares: u32, pixel: impl Fn([u32; 3]) -> [u8; 3]) -> Texture {
        let (width, height) = (squares * squares, squares);
        let mut bytes = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            for x in 0..width {
                let [r, g, b] = pixel([x % squares, y, x / squares]);
                bytes.extend([r, g, b, 255]);
            }
        }
        Texture {
            sampling: Default::default(),
            role: TextureRole::Data,
            format: TextureFormat::Rgba8Unorm,
            width,
            height,
            mips: vec![TextureMip {
                width,
                height,
                bytes,
            }],
        }
    }

    fn neutral(squares: u32) -> Texture {
        let step = |value: u32| ((value * 255) as f32 / (squares - 1) as f32).round() as u8;
        strip(squares, |[r, g, b]| [step(r), step(g), step(b)])
    }

    #[test]
    fn lookup_tables_are_checked_by_role_and_shape() {
        assert_eq!(lookup_table(Some(&neutral(16))), Ok(16));
        assert_eq!(lookup_table(Some(&neutral(32))), Ok(32));
        assert_eq!(lookup_table(None), Err(LookupProblem::Missing));
        let colour = Texture {
            role: TextureRole::BaseColor,
            format: TextureFormat::Rgba8Srgb,
            ..neutral(16)
        };
        assert_eq!(lookup_table(Some(&colour)), Err(LookupProblem::Role));
        let mut square = neutral(16);
        square.width = 16;
        square.mips[0].width = 16;
        square.mips[0].bytes.truncate(16 * 16 * 4);
        let problem = lookup_table(Some(&square)).unwrap_err();
        assert_eq!(
            problem.to_string(),
            "is 16x16; use a strip of 256x16, 1024x32 or 4096x64"
        );
        let mut torn = neutral(16);
        torn.mips[0].bytes.pop();
        assert_eq!(lookup_table(Some(&torn)), Err(LookupProblem::Missing));
    }

    #[test]
    fn defaults_and_unusable_tables_add_nothing() {
        let textures = std::collections::BTreeMap::from([
            ("neutral".to_owned(), Arc::new(neutral(16))),
            (
                "square".to_owned(),
                Arc::new(Texture {
                    width: 16,
                    ..neutral(16)
                }),
            ),
        ]);
        // No post-processing, its defaults and the presets: no packet.
        for post in [
            PostProcess::default(),
            PostProcess::cinematic(),
            PostProcess::performance(),
        ] {
            let input = Input::new(Some(&post), &textures, 0.0);
            assert_eq!(packet(&post, &input, true, 1.0), None);
        }
        let input = Input::new(None, &textures, 0.0);
        assert_eq!(packet(&PostProcess::default(), &input, true, 1.0), None);
        let with = |texture: &str, strength| PostProcess {
            color_lookup: ColorLookupSettings {
                texture: Some(texture.into()),
                strength,
            },
            ..Default::default()
        };
        // A missing, misshapen or zero-strength table leaves the image as it was.
        for post in [
            with("absent", 1.0),
            with("square", 1.0),
            with("neutral", 0.0),
        ] {
            let input = Input::new(Some(&post), &textures, 0.0);
            assert_eq!(packet(&post, &input, true, 1.0), None, "{post:?}");
        }
        let post = with("neutral", 0.5);
        let input = Input::new(Some(&post), &textures, 0.0);
        assert_eq!(
            packet(&post, &input, true, 1.0),
            Some([[0.5, 16.0, 0.0, 0.0], [0.0; 4], [0.0; 4], [0.0; 4]])
        );
        // Legacy SDR and debug views are never graded.
        assert_eq!(packet(&post, &input, false, 1.0), None);
    }

    #[test]
    fn the_variant_only_adds_to_the_composite() {
        let base = include_str!("composite.wgsl");
        let variant = source(base);
        // Every line the variant adds, in order around the hook.
        let added = [
            "    rgb = rot_post_lookup(rgb);\n",
            "    rgb = rot_post_grain(rgb, uv);\n",
        ];
        assert!(variant.contains(&format!("{}{HOOK}{}", added[0], added[1])));
        let mut stripped = variant.replacen("    let raw = rot_post_raw(uv);\n", RAW, 1);
        for line in added {
            stripped = stripped.replacen(line, "", 1);
        }
        let functions = include_str!("post_extras.wgsl");
        assert_eq!(stripped, format!("{base}\n{functions}"));
        // And it is valid WGSL that a screen colour shader can still hook into.
        let module = wgpu::naga::front::wgsl::parse_str(&variant).unwrap();
        wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap();
        assert_eq!(variant.matches("// Screen color effect").count(), 1);
    }

    #[test]
    fn aberration_is_a_share_of_the_view_and_zero_at_its_centre() {
        let textures = std::collections::BTreeMap::new();
        let mut post = PostProcess::default();
        post.chromatic_aberration.strength = 0.5;
        let input = Input::new(Some(&post), &textures, 0.0);
        let packet = packet(&post, &input, true, 2.0).unwrap();
        assert_eq!(packet[2], [0.005, 0.0, 0.0, 0.0]);
        // The shader's shift, on the CPU: zero at the centre, the corner
        // shift at a corner, growing with the square of the distance.
        let shift = |uv: [f32; 2]| {
            let d = [uv[0] - 0.5, uv[1] - 0.5];
            let k = packet[2][0] * 4.0 * (d[0] * d[0] + d[1] * d[1]);
            [d[0] * k, d[1] * k]
        };
        assert_eq!(shift([0.5, 0.5]), [0.0, 0.0]);
        let corner = shift([1.0, 1.0]);
        assert!((corner[0] - 0.005).abs() < 1e-7 && (corner[1] - 0.005).abs() < 1e-7);
        assert!(shift([0.75, 0.5])[0] < shift([1.0, 0.5])[0] / 4.0 + 1e-7);
        post.chromatic_aberration.strength = 0.0;
        assert_eq!(super::packet(&post, &input, true, 2.0), None);
    }

    #[test]
    fn grain_is_sized_by_the_view_and_numbered_by_game_time() {
        let textures = std::collections::BTreeMap::new();
        let mut post = PostProcess::default();
        post.film_grain.strength = 0.5;
        post.film_grain.size = 2.0;
        // 1.5 s of Play is frame 90; the cell count follows the view height.
        let input = Input::new(Some(&post), &textures, 1.5);
        let wide = packet(&post, &input, true, 16.0 / 9.0).unwrap();
        assert_eq!(wide[1], [0.5, 360.0, 90.0, 16.0 / 9.0]);
        // The same moment gives the same packet; another moment another frame.
        assert_eq!(
            packet(
                &post,
                &Input::new(Some(&post), &textures, 1.5),
                true,
                16.0 / 9.0
            ),
            Some(wide)
        );
        let later = packet(
            &post,
            &Input::new(Some(&post), &textures, 1.6),
            true,
            16.0 / 9.0,
        );
        assert_eq!(later.unwrap()[1][2], 96.0);
        // Nothing in the packet depends on pixels: render scale cannot move it.
        // Render textures and strength 0 draw no grain.
        assert_eq!(packet(&post, &Input::default(), true, 1.0), None);
        post.film_grain.strength = 0.0;
        assert_eq!(packet(&post, &input, true, 1.0), None);
    }

    /// The shader's lookup, on the CPU with the same arithmetic: a neutral
    /// strip returns every 8-bit colour within one step.
    #[test]
    fn a_neutral_table_is_the_identity_on_the_cpu() {
        for squares in [16, 32, 64] {
            let table = neutral(squares);
            let n = squares as f32;
            let texel = |x: f32, y: f32| -> [f32; 3] {
                let at = ((y as u32 * squares * squares + x as u32) * 4) as usize;
                let b = &table.mips[0].bytes[at..at + 3];
                [b[0], b[1], b[2]].map(|v| f32::from(v) / 255.0)
            };
            // Bilinear between texel centres, as the sampler does inside a square.
            let sample = |x: f32, y: f32| -> [f32; 3] {
                let (x0, y0) = ((x - 0.5).floor(), (y - 0.5).floor());
                let (fx, fy) = (x - 0.5 - x0, y - 0.5 - y0);
                let x1 = (x0 + 1.0).min(n * n - 1.0);
                let y1 = (y0 + 1.0).min(n - 1.0);
                let (a, b, c, d) = (texel(x0, y0), texel(x1, y0), texel(x0, y1), texel(x1, y1));
                std::array::from_fn(|i| {
                    let top = a[i] + (b[i] - a[i]) * fx;
                    let bottom = c[i] + (d[i] - c[i]) * fx;
                    top + (bottom - top) * fy
                })
            };
            let mut worst = 0.0_f32;
            for value in (0..=255).step_by(5) {
                for other in [0_u32, 77, 200, 255] {
                    let colour = [
                        value as f32 / 255.0,
                        other as f32 / 255.0,
                        (255 - value) as f32 / 255.0,
                    ];
                    let scaled = colour.map(|c| c * (n - 1.0));
                    let square = scaled[2].floor().min(n - 2.0);
                    let t = scaled[2] - square;
                    let low = sample(square * n + scaled[0] + 0.5, scaled[1] + 0.5);
                    let high = sample((square + 1.0) * n + scaled[0] + 0.5, scaled[1] + 0.5);
                    for i in 0..3 {
                        let graded = low[i] + (high[i] - low[i]) * t;
                        worst = worst.max((graded - colour[i]).abs() * 255.0);
                    }
                }
            }
            assert!(worst <= 0.5 + 1e-3, "{squares} squares: {worst} steps");
        }
    }
}
