//! Shared bounded 3D viewport. No application behavior or editor state lives here.
mod accumulate;
pub use accumulate::{PictureSample, MAX_PICTURE_SAMPLES};
mod asset_gpu;
mod bake_area_light;
pub mod bake_cookie;
pub mod bake_inputs;
pub mod bake_lighting;
pub mod benchmark;
#[cfg(test)]
mod camera_culling_tests;
#[cfg(test)]
mod camera_post_tests;
#[cfg(test)]
mod camera_screen_tests;
mod cluster_gpu;
pub mod component_preview;
mod debug_lines;
#[cfg(test)]
mod debug_lines_probe;
#[cfg(test)]
mod debug_views_probe;
#[cfg(test)]
mod decal_probe;
#[cfg(test)]
mod decal_sample_probe;
#[cfg(test)]
mod decal_shader_tests;
#[cfg(test)]
mod display_probe;
#[cfg(test)]
mod draw_group_tests;
mod editor_grid;
#[cfg(test)]
mod fixed_resolution_probe;
mod foliage_cull;
#[cfg(test)]
mod foliage_probe;
mod foliage_wind;
pub mod frame_debugger;
mod frustum;
#[cfg(test)]
mod geometry_probe;
mod gpu_workers;
#[cfg(test)]
mod timeline_fields_probe;
pub use gpu_workers::GpuWorkers;
pub use lod_memory::LodSwitching;
mod flares;
mod ibl_gpu;
mod instancing;
#[cfg(test)]
mod khronos_probe;
mod light_cookies;
mod light_layers;
pub mod light_probe_volume;
mod light_probes;
mod light_shafts;
mod light_shapes;
mod lighting_gpu;
pub mod lightmap_layout;
mod lights_2d;
mod local_reflections;
mod lod_fade;
#[cfg(test)]
mod lod_fade_probe;
mod lod_memory;
#[cfg(test)]
mod matched_sdr;
mod material_gpu;
pub mod material_preview;
#[cfg(test)]
mod memory_probe;
mod mesh_lod;
pub mod model_preview;
#[cfg(test)]
mod motion_blur_probe;
#[cfg(test)]
mod object_motion_probe;
mod occlusion;
#[cfg(test)]
mod occlusion_probe;
mod particle_meshes;
#[cfg(test)]
mod particle_probe;
mod particles;
mod particles_gpu;
#[cfg(test)]
mod pass_time_probe;
mod pixel_size;
#[cfg(test)]
mod pixel_size_probe;
mod post_extras;
#[cfg(test)]
mod post_extras_probe;
mod post_gpu;
mod post_lens;
mod post_motion;
mod post_taa;
mod post_velocity;
mod post_volumes;
mod primitives;
pub mod probe_capture;
pub mod profiler;
mod render_scale;
#[cfg(test)]
mod render_scale_probe;
#[cfg(test)]
mod render_views_probe;
#[cfg(test)]
mod screen_depth_probe;
#[cfg(test)]
mod sprite_probe;
mod static_light;
mod still_image;
#[cfg(test)]
mod still_image_probe;
#[cfg(test)]
mod taa_probe;
#[cfg(test)]
mod texture_settings_probe;
#[cfg(test)]
mod tilemap_probe;
mod underwater;
#[cfg(test)]
mod water_probe;
#[cfg(test)]
mod water_shader_tests;
pub use primitives::{builtin_cube, builtin_mesh};
#[cfg(test)]
mod material_probe;
#[cfg(test)]
mod material_script_probe;
#[cfg(test)]
mod material_vertex_probe;
#[cfg(test)]
mod material_view_probe;
#[cfg(test)]
mod phase3b_exit_probe;
#[cfg(test)]
mod selection_probe;
#[cfg(test)]
mod shader_switch_probe;
#[cfg(test)]
mod shared_value_bench;
#[cfg(test)]
mod shared_value_probe;
mod surface_layers;
mod surface_pick;
mod terrain_chunks;
mod terrain_detail;
mod terrain_draw;
#[cfg(test)]
mod terrain_draw_probe;
mod terrain_layers;
mod terrain_normals;
#[cfg(test)]
use surface_pick::ray_triangle;
use surface_pick::{pick, pick_seen};
pub use surface_pick::{SurfaceHit, SurfacePoint};
mod vertex_pick;
pub use vertex_pick::{VertexCache, VertexHit};
mod material_shader;
pub use material_shader::{
    surface_shader_builtins, surface_shader_moves_vertices, surface_shader_parameters,
    surface_shader_reads_depth, surface_shader_switches, surface_shader_texture_uses,
    surface_shaders_pending, validate_surface_shader, ShaderParameter, ShaderParameterKind,
    MAX_SHADER_PARAMETERS, MAX_SURFACE_SHADER_BYTES, MAX_VERTEX_OFFSET,
};
mod scene_pipeline;
use scene_pipeline::{scene_pipeline_format_mode, ScenePipelines};
mod shader_check;
mod shader_variant;
pub use shader_variant::{
    authored_surface_shader, resolve_material_shader, resolve_surface_shader, ShaderSwitch,
    MAX_SHADER_SWITCHES,
};
mod shadow_gpu;
mod shadow_math;
mod shape_gpu;
#[cfg(test)]
mod shape_probe;
pub mod world_ui;
pub use shadow_gpu::ShadowStatus;
#[cfg(test)]
mod light_probe_tests;
#[cfg(test)]
mod material_cost_probe;
#[cfg(test)]
mod material_graph_bench;
#[cfg(test)]
mod material_shader_probe;
#[cfg(test)]
mod point_shadow_probe;
#[cfg(test)]
mod reflection_bench;
#[cfg(test)]
mod reflection_probe_tests;
#[cfg(test)]
mod shadow_acne_probe;
#[cfg(test)]
mod shadow_controls_probe;
#[cfg(test)]
mod shadow_lifecycle_probe;
#[cfg(test)]
mod shadow_probe;
#[cfg(test)]
mod static_light_probe;
#[cfg(test)]
mod unlit_probe;
use cluster_gpu::{ClusterCamera, ClusterGpu};
#[cfg(test)]
use lighting_gpu::LightingPacket;
use lighting_gpu::{LightingGpu, LightingLayouts, PackedLighting, LIGHTING_BYTES};
use material_gpu::{BindingKey, MaterialGpu, MaterialTextureInputs};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::{Arc, Mutex, Weak};
use std::time::Instant;

use bytemuck::{Pod, Zeroable};
use eframe::{egui, egui_wgpu};
use glam::{DVec3, EulerRot, Mat3, Mat4, Quat, Vec3};
use rot_scene::{Object, Scene};
use wgpu::util::DeviceExt;

const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const HDR_COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const SELECTION_MASK: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const MAX_SAMPLES: usize = 4096;
// Retained attachment payload only, excluding driver allocations and resize overlap.
const MAX_TARGET_BYTES: u64 = 512 * 1024 * 1024;
pub const MAX_SHADER_BYTES: usize = 64 * 1024;

/// Bundled Rot Engine mushroom icon for native windows.
pub fn window_icon() -> Arc<egui::IconData> {
    static ICON: std::sync::OnceLock<Arc<egui::IconData>> = std::sync::OnceLock::new();
    Arc::clone(ICON.get_or_init(|| {
        Arc::new(
            eframe::icon_data::from_png_bytes(include_bytes!("../assets/rot-mushroom-128.png"))
                .expect("bundled Rot Engine icon is PNG"),
        )
    }))
}

/// Built-in source is a starting point for project-local scene.wgsl edits.
pub fn default_shader() -> &'static str {
    concat!(
        include_str!("sun_shadow.wgsl"),
        "\n",
        include_str!("scene.wgsl")
    )
}

/// Fixed opt-in surface source. Custom WGSL always uses the legacy SDR lane.
pub fn surface_shader() -> &'static str {
    concat!(
        include_str!("sun_shadow.wgsl"),
        "\n",
        include_str!("surface.wgsl")
    )
}

/// Local lighting a surface pipeline is specialized for. The plain variant
/// is `surface_shader()` itself, so scenes without local probes draw with
/// exactly the trunk's shader.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct LocalVariant {
    pub reflections: bool,
    pub light_probes: bool,
    /// Static scenery's baked indirect light replaces the sky's.
    pub baked_lighting: bool,
    /// Area Lights (`light_shapes`).
    pub light_shapes: bool,
}

impl LocalVariant {
    const COUNT: usize = 16;
    const ALL: [Self; Self::COUNT] = {
        let mut all = [Self::new(false, false, false); Self::COUNT];
        let mut index = 0;
        while index < Self::COUNT {
            all[index] = Self::new(index & 1 != 0, index & 2 != 0, index & 4 != 0)
                .with_light_shapes(index & 8 != 0);
            index += 1;
        }
        all
    };

    const fn new(reflections: bool, light_probes: bool, baked_lighting: bool) -> Self {
        Self {
            reflections,
            light_probes,
            baked_lighting,
            light_shapes: false,
        }
    }

    const fn with_light_shapes(mut self, light_shapes: bool) -> Self {
        self.light_shapes = light_shapes;
        self
    }

    fn index(self) -> usize {
        usize::from(self.reflections)
            | usize::from(self.light_probes) << 1
            | usize::from(self.baked_lighting) << 2
            | usize::from(self.light_shapes) << 3
    }

    pub(crate) fn is_plain(self) -> bool {
        self == Self::default()
    }
}

fn surface_shader_variant(variant: LocalVariant) -> &'static str {
    static SOURCES: [std::sync::OnceLock<String>; LocalVariant::COUNT] =
        [const { std::sync::OnceLock::new() }; LocalVariant::COUNT];
    if variant.is_plain() {
        return surface_shader();
    }
    SOURCES[variant.index()].get_or_init(|| {
        let mut shader = surface_shader().to_owned();
        for (on, name) in [
            (variant.reflections, "LOCAL_REFLECTIONS"),
            (variant.light_probes, "LIGHT_PROBES"),
        ] {
            let disabled = format!("const {name}: bool = false;");
            assert!(
                shader.contains(&disabled),
                "surface shader declares its {name} variation"
            );
            if on {
                shader = shader.replacen(&disabled, &format!("const {name}: bool = true;"), 1);
            }
        }
        if variant.baked_lighting {
            shader = with_baked_lighting(shader);
        }
        if variant.light_shapes {
            shader = light_shapes::with_light_shapes(shader);
        }
        shader
    })
}

/// The surface shader with baked indirect light: the vertex stage reads each
/// vertex's baked value or lightmap coordinate, the fragment stage blends
/// the four nearest lightmap texels, and the result replaces the sky's and
/// the Light Probes' diffuse light. The plain shader stays byte-identical to
/// the trunk's.
fn with_baked_lighting(mut shader: String) -> String {
    for (anchor, replacement) in [
        (
            "@group(2) @binding(12) var<storage, read> light_probe_rows: array<vec4<f32>>;\n",
            "@group(2) @binding(12) var<storage, read> light_probe_rows: array<vec4<f32>>;\n\
             // Baked lighting: row 0 is 1 when the view draws a bake, then two rows\n\
             // per instance: the texel of its first vertex and the row of its\n\
             // lightmap, each or 0xffffffff. A lightmap's rows are its first texel,\n\
             // its width and height in 16 bits each, then each vertex's coordinate\n\
             // as two f32 words, or 0xffffffff. The values are RGBA16F texels: one\n\
             // per baked vertex, then the lightmaps row by row.\n\
             @group(2) @binding(13) var<storage, read> baked_rows: array<u32>;\n\
             @group(2) @binding(14) var<storage, read> baked_values: array<vec2<u32>>;\n",
        ),
        (
            "    @location(10) @interpolate(flat) instance: u32,\n};\n",
            "    @location(10) @interpolate(flat) instance: u32,\n\
             \x20   // Baked indirect light in rgb; w is 1 where it replaces the sky's,\n\
             \x20   // and 2 where the lightmap does.\n\
             \x20   @location(11) baked: vec4<f32>,\n\
             \x20   // The lightmap coordinate in texels, kept inside the triangle.\n\
             \x20   @location(12) @interpolate(perspective, centroid) lightmap: vec2<f32>,\n\
             \x20   // The lightmap's first texel, and its width and height.\n\
             \x20   @location(13) @interpolate(flat) lightmap_rect: vec2<u32>,\n};\n",
        ),
        (
            "@vertex fn vs(v: Vertex, @builtin(instance_index) instance_index: u32) -> Output {\n\
             \x20   return emit_vertex(v, instance_index, true);\n}\n",
            "struct BakedVertex {\n\
             \x20   baked: vec4<f32>,\n\
             \x20   lightmap: vec2<f32>,\n\
             \x20   rect: vec2<u32>,\n\
             }\n\
             fn baked_vertex(instance_index: u32, vertex_index: u32) -> BakedVertex {\n\
             \x20   var out = BakedVertex(vec4<f32>(0.0), vec2<f32>(0.0), vec2<u32>(0u));\n\
             \x20   if baked_rows[0] == 0u {\n\
             \x20       return out;\n\
             \x20   }\n\
             \x20   let start = baked_rows[1u + 2u * instance_index];\n\
             \x20   if start == 0xffffffffu {\n\
             \x20       return out;\n\
             \x20   }\n\
             \x20   let map = baked_rows[2u + 2u * instance_index];\n\
             \x20   if map != 0xffffffffu {\n\
             \x20       let at = map + 2u + 2u * vertex_index;\n\
             \x20       let x = baked_rows[at];\n\
             \x20       if x != 0xffffffffu {\n\
             \x20           out.baked = vec4<f32>(0.0, 0.0, 0.0, 2.0);\n\
             \x20           out.lightmap = vec2<f32>(bitcast<f32>(x), bitcast<f32>(baked_rows[at + 1u]));\n\
             \x20           out.rect = vec2<u32>(baked_rows[map], baked_rows[map + 1u]);\n\
             \x20           return out;\n\
             \x20       }\n\
             \x20   }\n\
             \x20   let texel = baked_values[start + vertex_index];\n\
             \x20   out.baked = vec4<f32>(unpack2x16float(texel.x), unpack2x16float(texel.y).x, 1.0);\n\
             \x20   return out;\n\
             }\n\
             fn baked_texel(index: u32) -> vec3<f32> {\n\
             \x20   let texel = baked_values[index];\n\
             \x20   return vec3<f32>(unpack2x16float(texel.x), unpack2x16float(texel.y).x);\n\
             }\n\
             // The four lightmap texels nearest `at`, blended by distance.\n\
             fn baked_lightmap(at: vec2<f32>, rect: vec2<u32>) -> vec3<f32> {\n\
             \x20   let size = vec2<i32>(i32(rect.y & 0xffffu), i32(rect.y >> 16u));\n\
             \x20   let t = at - vec2<f32>(0.5);\n\
             \x20   let low = floor(t);\n\
             \x20   let f = t - low;\n\
             \x20   let last = max(size - vec2<i32>(1), vec2<i32>(0));\n\
             \x20   let a = clamp(vec2<i32>(low), vec2<i32>(0), last);\n\
             \x20   let b = clamp(vec2<i32>(low) + vec2<i32>(1), vec2<i32>(0), last);\n\
             \x20   let row_a = rect.x + u32(a.y * size.x);\n\
             \x20   let row_b = rect.x + u32(b.y * size.x);\n\
             \x20   let top = mix(baked_texel(row_a + u32(a.x)), baked_texel(row_a + u32(b.x)), f.x);\n\
             \x20   let bottom = mix(baked_texel(row_b + u32(a.x)), baked_texel(row_b + u32(b.x)), f.x);\n\
             \x20   return mix(top, bottom, f.y);\n\
             }\n\
             @vertex fn vs(v: Vertex, @builtin(instance_index) instance_index: u32) -> Output {\n\
             \x20   var o = emit_vertex(v, instance_index, true);\n\
             \x20   let baked = baked_vertex(instance_index, v.vertex);\n\
             \x20   o.baked = baked.baked;\n\
             \x20   o.lightmap = baked.lightmap;\n\
             \x20   o.lightmap_rect = baked.rect;\n\
             \x20   return o;\n}\n",
        ),
        (
            "@vertex fn vs_white(v: VertexWhite, @builtin(instance_index) instance_index: u32) -> Output {\n\
             \x20   return emit_vertex(Vertex(v.position, v.normal, v.uv, v.tangent, v.joints, v.weights, vec4<f32>(1.0), v.vertex), instance_index, false);\n}\n",
            "@vertex fn vs_white(v: VertexWhite, @builtin(instance_index) instance_index: u32) -> Output {\n\
             \x20   var o = emit_vertex(Vertex(v.position, v.normal, v.uv, v.tangent, v.joints, v.weights, vec4<f32>(1.0), v.vertex), instance_index, false);\n\
             \x20   let baked = baked_vertex(instance_index, v.vertex);\n\
             \x20   o.baked = baked.baked;\n\
             \x20   o.lightmap = baked.lightmap;\n\
             \x20   o.lightmap_rect = baked.rect;\n\
             \x20   return o;\n}\n",
        ),
        (
            "    if (global_ibl || local.z > 0.0 || light_probe.z > 0.0) && response.x > 0.5 {\n",
            "    if (global_ibl || local.z > 0.0 || light_probe.z > 0.0 || v.baked.w > 0.5) && response.x > 0.5 {\n",
        ),
        (
            "        let spec_occ = clamp(",
            "        if v.baked.w > 1.5 {\n\
             \x20           // Static scenery's baked sky and bounce, from its lightmap.\n\
             \x20           irr = baked_lightmap(v.lightmap, v.lightmap_rect);\n\
             \x20       } else if v.baked.w > 0.5 {\n\
             \x20           // Static scenery's baked sky and bounce.\n\
             \x20           irr = v.baked.rgb;\n\
             \x20       }\n\
             \x20       let spec_occ = clamp(",
        ),
    ] {
        assert_eq!(
            shader.matches(anchor).count(),
            1,
            "the surface shader has one {anchor:?}"
        );
        shader = shader.replacen(anchor, replacement, 1);
    }
    shader
}

/// Latest prepared display state; this is not GPU completion or HDR monitor output.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DisplayStatus {
    #[default]
    LegacySdr,
    SurfaceHdr,
    CustomShader,
    UnsupportedDevice,
    InvalidSettings,
    Pending,
    PendingUnavailable,
}

impl DisplayStatus {
    /// Human-facing feedback for the last prepared callback, not completion.
    pub fn warning(self) -> Option<&'static str> {
        match self {
            Self::LegacySdr | Self::SurfaceHdr => None,
            Self::CustomShader => Some(
                "Surface HDR needs the built-in shader. Surface settings are retained; this custom shader uses Legacy SDR.",
            ),
            Self::UnsupportedDevice => Some(
                "Surface HDR is unavailable on this GPU. Surface settings are retained; the viewport uses Legacy SDR.",
            ),
            Self::InvalidSettings => {
                Some("Surface display settings are invalid. Repair the scene display settings.")
            }
            Self::Pending => Some(
                "Applying scene or resource changes. The viewport is still showing the previous image.",
            ),
            Self::PendingUnavailable => Some("Waiting for the viewport to finish rendering."),
        }
    }
}

/// Compile against the fixed camera/vertex ABI and replace only after validation succeeds.
/// Call on the host UI thread between frames; this controlled operation can block on compilation.
pub fn refresh_shader(render: &egui_wgpu::RenderState, source: &str) -> Result<(), String> {
    if source.len() > MAX_SHADER_BYTES {
        return Err("scene shader exceeds 64 KiB".into());
    }
    let mut renderer = render.renderer.write();
    let r = renderer
        .callback_resources
        .get_mut::<Resources>()
        .ok_or("scene renderer is not installed")?;
    // Validate before changing either pipeline or compatibility state. Restore is
    // a retained pipeline switch and reuses the authored display on next prepare.
    let builtin = source == default_shader();
    let candidate = if builtin {
        r.builtin_sdr.clone()
    } else {
        validated_pipeline(
            &render.device,
            r.pipeline_layout(r.sample_count),
            source,
            r.sample_count,
        )?
    };
    r.pipeline = candidate;
    r.builtin_appearance = builtin;
    r.draws_shapes = source.contains("shape_deltas");
    Ok(())
}

/// Enable optional timestamps, native sample counts and BC where supported.
pub fn configure_setup(setup: &mut egui_wgpu::WgpuSetupCreateNew) {
    let previous = setup.device_descriptor.clone();
    let enable_timestamps = std::env::var("ROT_DISABLE_TIMESTAMPS").as_deref() != Ok("1");
    let enable_bc = std::env::var("ROT_DISABLE_BC").as_deref() != Ok("1");
    setup.device_descriptor = Arc::new(move |adapter| {
        let mut desc = previous(adapter);
        // Start small for the hub. The 8 MiB preset slowed the mixed 50k
        // scene, so start at 16 MiB and keep the default room to grow.
        if matches!(desc.memory_hints, wgpu::MemoryHints::Performance) {
            const MIB: u64 = 1024 * 1024;
            desc.memory_hints = wgpu::MemoryHints::Manual {
                suballocated_device_memory_block_size: 16 * MIB..256 * MIB,
            };
        }
        desc.required_features |= adapter.features()
            & (wgpu::Features::TIMESTAMP_QUERY
                | wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES
                | wgpu::Features::POLYGON_MODE_LINE);
        if !enable_timestamps {
            desc.required_features
                .remove(wgpu::Features::TIMESTAMP_QUERY);
        }
        if enable_bc {
            desc.required_features |= adapter.features() & wgpu::Features::TEXTURE_COMPRESSION_BC;
        } else {
            desc.required_features
                .remove(wgpu::Features::TEXTURE_COMPRESSION_BC);
        }
        desc
    });
}

/// Raw bounded samples. GPU scene time includes shadow depth plus color,
/// excluding UI/composite/presentation; separate pass intervals stay available.
#[derive(Clone, Debug, Default)]
pub struct Metrics {
    pub asset_pending: bool,
    /// Admitted source payload of the live imported meshes; the quantity the
    /// resolved mesh budget limits. Absent vertex colours count zero here.
    pub asset_source_mesh_bytes: u64,
    /// Actual GPU buffer bytes of the live imported meshes, including the
    /// eight-byte white colour stored for each uncoloured vertex.
    pub asset_live_mesh_bytes: u64,
    /// GPU buffer bytes held only by the retired generation until the queue
    /// completes; buffers the live generation still shares count once, as live.
    pub asset_retired_mesh_bytes: u64,
    pub asset_live_texture_bytes: u64,
    pub asset_retired_texture_bytes: u64,
    pub asset_epoch_phase: &'static str,
    pub frames: u64,
    /// Frames that showed the image already drawn, because the host allowed
    /// it and nothing in the view had changed.
    pub kept_frames: u64,
    pub cpu_prepare_us: Vec<f64>,
    pub gpu_scene_us: Vec<f64>,
    /// GPU scene time of the most recent timed frame, for the Stats overlay.
    pub last_gpu_scene_us: Option<f64>,
    /// Separate shadow/color intervals; None means no shadow pass encoded.
    pub gpu_shadow_us: Vec<Option<f64>>,
    pub gpu_color_us: Vec<f64>,
    pub shadow_status: ShadowStatus,
    pub shadow_pending: bool,
    /// Particles that Simulate on GPU have more ticks to run than one frame
    /// may, and are shown as they were some ticks ago.
    pub particles_pending: bool,
    pub shadow_requested_map_size: u32,
    pub shadow_applied_map_size: u32,
    pub shadow_map_size: u32,
    pub shadow_map_bytes: u64,
    pub shadow_retiring_bytes: u64,
    pub shadow_allocations: u64,
    pub shadow_passes: u64,
    pub shadow_uniform_uploads: u64,
    pub shadow_draw_calls: usize,
    pub shadow_units_per_texel: Option<f64>,
    pub shadow_detail_limited: bool,
    pub shadow_precision_limited: bool,
    /// Retained mesh payload, built-in primitives and shared fallback attributes.
    pub mesh_bytes: u64,
    /// Cumulative vertex/UV/index payload creation, including the built-in cube
    /// and shared fallback attributes outside asset admission.
    pub mesh_uploads: u64,
    pub mesh_upload_bytes: u64,
    /// Retained immutable base-color payload, including the two one-pixel defaults.
    pub texture_bytes: u64,
    pub texture_uploads: u64,
    pub texture_upload_bytes: u64,
    /// Fixed uniform payload; excludes backend binding/alignment allocations.
    pub lighting_bytes: u64,
    /// Initial legacy buffer payload plus subsequent changed-packet writes.
    pub lighting_uploads: u64,
    pub lighting_upload_bytes: u64,
    /// Indexed scene draw calls in the last frame, excluding composite/UI.
    pub draw_calls: usize,
    /// Scene colour passes in the last frame: 2 when a blended material
    /// read the opaque scene's depth, otherwise 1.
    pub scene_passes: u32,
    pub instance_capacity_bytes: u64,
    /// Index buffers this view draws its terrains from.
    pub terrain_index_bytes: u64,
    pub culled_objects: usize,
    /// Projectable instances tested against current-frame occluders.
    pub occlusion_candidates: usize,
    /// Frustum-visible instances omitted from the color pass by occlusion.
    pub occlusion_culled: usize,
    /// CPU time of the occlusion stage in each frame it ran, after warmup.
    pub occlusion_us: Vec<f64>,
    /// Mesh instances submitted to the color pass after visibility culling.
    pub color_submitted_instances: usize,
    /// Mesh indices submitted to the color pass, including instancing.
    pub color_submitted_indices: u64,
    pub instance_uploads: u64,
    pub instance_upload_bytes: u64,
    pub last_frame_instance_upload_bytes: u64,
    /// `host.debug` line pieces drawn in the last frame, and the bytes it
    /// sent for them (0 while the shapes are unchanged).
    pub debug_line_pieces: u32,
    pub debug_line_upload_bytes: u64,
    pub target_bytes: u64,
    /// The scene target in pixels, after any render scale below 1.
    pub target_size: [u32; 2],
    /// The view in physical pixels, or its fixed resolution, before the
    /// size limits and render scale.
    pub target_requested_size: [u32; 2],
    pub target_requested_bytes: u64,
    pub target_resolution_limited: bool,
    /// The size the limits allow, before render scale.
    pub target_output_size: [u32; 2],
    pub target_retiring_bytes: u64,
    pub target_allocations: u64,
    pub display_status: DisplayStatus,
    pub display_requested_hdr: bool,
    pub display_applied_hdr: bool,
    pub display_available_hdr: bool,
    pub display_requested_exposure_stops: f32,
    pub display_applied_exposure_stops: f32,
    pub requested_sample_count: u32,
    pub sample_count: u32,
    pub objects: usize,
    pub timestamp_enabled: bool,
    /// Shared resident local cubemap allocation (logical texture bytes).
    pub reflection_cube_bytes: u64,
    /// Number of local GGX prefilters issued since this renderer was installed.
    pub reflection_bakes: u64,
    /// Requested local panoramas unavailable in the last prepared view.
    pub reflection_unavailable: usize,
}
pub type MetricsHandle = Arc<Mutex<Metrics>>;

/// Bounded scalar report of the latest prepared scene callback. It does not
/// imply that a hidden command has painted or that GPU work has completed.
#[derive(Clone, Copy, Debug)]
pub struct ShadowObservation {
    pub prepared_frames: u64,
    pub status: ShadowStatus,
    pub requested_map_size: u32,
    pub applied_map_size: u32,
    pub pending: bool,
    pub live_bytes: u64,
    pub retiring_bytes: u64,
    pub units_per_texel: Option<f64>,
    pub detail_limited: bool,
    pub precision_limited: bool,
    pub allocations: u64,
    pub encoded_depth_passes: u64,
    pub uniform_uploads: u64,
}

pub fn shadow_observation(render: &egui_wgpu::RenderState) -> Option<ShadowObservation> {
    let renderer = render.renderer.read();
    let resources = renderer.callback_resources.get::<Resources>()?;
    let m = resources.metrics[ViewKey::Scene.index()].lock().ok()?;
    (m.frames > 0).then_some(ShadowObservation {
        prepared_frames: m.frames,
        status: m.shadow_status,
        requested_map_size: m.shadow_requested_map_size,
        applied_map_size: m.shadow_applied_map_size,
        pending: m.shadow_pending,
        live_bytes: m.shadow_map_bytes,
        retiring_bytes: m.shadow_retiring_bytes,
        units_per_texel: m.shadow_units_per_texel,
        detail_limited: m.shadow_detail_limited,
        precision_limited: m.shadow_precision_limited,
        allocations: m.shadow_allocations,
        encoded_depth_passes: m.shadow_passes,
        uniform_uploads: m.shadow_uniform_uploads,
    })
}

/// Bounded scalar copy of display settings versus the last prepared application.
/// Pending callbacks may retain an earlier target. This never certifies GPU completion.
#[derive(Clone, Copy, Debug)]
pub struct DisplayObservation {
    pub asset_pending: bool,
    pub asset_source_mesh_bytes: u64,
    pub asset_live_mesh_bytes: u64,
    pub asset_retired_mesh_bytes: u64,
    pub asset_live_texture_bytes: u64,
    pub asset_retired_texture_bytes: u64,
    pub asset_epoch_phase: &'static str,
    pub prepared_frames: u64,
    pub status: DisplayStatus,
    pub requested_hdr: bool,
    pub applied_hdr: bool,
    pub available_hdr: bool,
    pub requested_exposure_stops: f32,
    pub applied_exposure_stops: f32,
    pub requested_samples: u32,
    pub applied_samples: u32,
    pub requested_target_size: [u32; 2],
    pub requested_target_bytes: u64,
    pub resolution_limited: bool,
    pub applied_target_size: [u32; 2],
    pub live_bytes: u64,
    pub retiring_bytes: u64,
    pub allocations: u64,
}
pub fn display_observation(render: &egui_wgpu::RenderState) -> Option<DisplayObservation> {
    let renderer = render.renderer.read();
    let resources = renderer.callback_resources.get::<Resources>()?;
    let m = resources.metrics[ViewKey::Scene.index()].lock().ok()?;
    (m.frames > 0).then_some(DisplayObservation {
        asset_pending: m.asset_pending,
        asset_source_mesh_bytes: m.asset_source_mesh_bytes,
        asset_live_mesh_bytes: m.asset_live_mesh_bytes,
        asset_retired_mesh_bytes: m.asset_retired_mesh_bytes,
        asset_live_texture_bytes: m.asset_live_texture_bytes,
        asset_retired_texture_bytes: m.asset_retired_texture_bytes,
        asset_epoch_phase: m.asset_epoch_phase,
        prepared_frames: m.frames,
        status: m.display_status,
        requested_hdr: m.display_requested_hdr,
        applied_hdr: m.display_applied_hdr,
        available_hdr: m.display_available_hdr,
        requested_exposure_stops: m.display_requested_exposure_stops,
        applied_exposure_stops: m.display_applied_exposure_stops,
        requested_samples: m.requested_sample_count,
        applied_samples: m.sample_count,
        requested_target_size: m.target_requested_size,
        requested_target_bytes: m.target_requested_bytes,
        resolution_limited: m.target_resolution_limited,
        applied_target_size: m.target_size,
        live_bytes: m.target_bytes,
        retiring_bytes: m.target_retiring_bytes,
        allocations: m.target_allocations,
    })
}

/// Retire slots absent from the host's final layout and progress submitted GPU work.
/// Pass the visible slots after the render submission, including an empty list
/// when none are visible. Layout and discarded egui passes do not call this.
pub fn maintain_views(
    render: &egui_wgpu::RenderState,
    ctx: &egui::Context,
    visible: &[ViewKey],
) -> Result<bool, String> {
    maintain_render_work(render, ctx, Some(visible))
}

/// Nonblocking owner-thread progress after the preceding native queue submission.
/// Single-view hosts can use this entry point without reporting visibility.
/// Idle calls do not poll or schedule wakeups.
pub fn maintain_assets(
    render: &egui_wgpu::RenderState,
    ctx: &egui::Context,
) -> Result<bool, String> {
    maintain_render_work(render, ctx, None)
}

fn maintain_render_work(
    render: &egui_wgpu::RenderState,
    ctx: &egui::Context,
    visible: Option<&[ViewKey]>,
) -> Result<bool, String> {
    let unfinished = {
        let mut renderer = render.renderer.write();
        let Some(resources) = renderer.callback_resources.get_mut::<Resources>() else {
            return Ok(false);
        };
        if let Some(visible) = visible {
            resources.retire_hidden(&render.queue, ctx, visible);
        }
        if let Some(particles) = &mut resources.shared.particle_pipelines {
            // The views of an ended game may not be drawn again.
            particles.simulated.sweep();
        }
        let unfinished = resources.arm_assets(&render.queue, ctx)?;
        if visible.is_some_and(|visible| visible.is_empty()) && !unfinished {
            resources
                .shared
                .release_assets(&render.device, &render.queue, ctx);
        }
        unfinished
            || resources.assets.pending()
            || resources.retired.iter().any(Option::is_some)
            || resources.game_capture_mapping()
    };
    if !unfinished {
        return Ok(false);
    }
    // Poll can deliver arbitrary registered callbacks. In particular, never
    // hold egui-wgpu's renderer lock across callback delivery.
    let progress = render
        .device
        .poll(wgpu::PollType::Poll)
        .map_err(|error| format!("GPU asset submission maintenance failed: {error}"));
    let mut renderer = render.renderer.write();
    let Some(resources) = renderer.callback_resources.get_mut::<Resources>() else {
        return Err("GPU scene resources disappeared during asset maintenance".into());
    };
    if let Err(error) = progress {
        resources.assets.fail(error.clone());
        resources.asset_metrics();
        return Err(error);
    }
    let mut pending = resources.assets.reap();
    if visible.is_some_and(|visible| visible.is_empty()) && !pending {
        resources
            .shared
            .release_assets(&render.device, &render.queue, ctx);
        pending = resources.assets.pending();
    }
    pending |= resources.reap_retired() || resources.game_capture_mapping();
    resources.asset_metrics();
    if pending {
        ctx.request_repaint_after(std::time::Duration::from_millis(16));
    }
    Ok(pending)
}

/// Install once on the eframe device; resources are dropped with that device/renderer.
pub fn install(render: &egui_wgpu::RenderState) -> MetricsHandle {
    install_with_sample_limit(render, None)
}

/// The scene's HDRI sky with its texture, when that texture is loaded.
fn resolve_sky_image(
    scene: &Scene,
    textures: &BTreeMap<String, Arc<rot_assets::Texture>>,
) -> Option<ibl_gpu::SkyPanorama> {
    let image = scene.sky_image.as_ref()?;
    Some((
        Arc::clone(textures.get(&image.texture)?),
        image.rotation_degrees,
    ))
}

/// An authored sample count takes precedence over the developer environment.
pub fn install_with_sample_limit(
    render: &egui_wgpu::RenderState,
    samples: Option<u32>,
) -> MetricsHandle {
    let requested = samples
        .filter(|samples| matches!(samples, 1 | 2 | 4))
        .unwrap_or_else(|| match std::env::var("ROT_MSAA_SAMPLES") {
            Ok(value) => match value.as_str() {
                "1" => 1,
                "2" => 2,
                "4" => 4,
                _ => {
                    eprintln!("ROT_MSAA_SAMPLES must be 1, 2 or 4; using provisional default 4");
                    4
                }
            },
            Err(_) => 4,
        });
    let sample_count = supported_samples(&render.adapter, &render.device, requested);
    let mut resources = Resources::new(
        &render.device,
        &render.queue,
        render.target_format,
        sample_count,
    );
    resources.requested_samples = requested;
    // Every sample count the device supports, so a quality level chosen
    // while the game runs can raise or lower HDR anti-aliasing. The view
    // limit (`requested`, or the level's) keeps today's choice.
    if let Some(samples) = supported_hdr_sample_counts(&render.adapter, &render.device, 4) {
        resources.hdr_samples = Some(samples);
        resources.ensure_hdr_pipelines(&render.device, samples.choose(requested));
    }
    let metrics = resources.metrics[ViewKey::Scene.index()].clone();
    eprintln!(
        "Rot Engine shared 3D: adapter={} backend={:?} timestamps={} texture_compression_bc={} msaa_requested={} msaa_effective={} target_payload_cap_bytes={}",
        render.adapter.get_info().name,
        render.adapter.get_info().backend,
        metrics.lock().expect("metrics lock").timestamp_enabled,
        render
            .device
            .features()
            .contains(wgpu::Features::TEXTURE_COMPRESSION_BC),
        requested,
        sample_count,
        MAX_TARGET_BYTES
    );
    // Changing quality can replace the renderer during a frame. Leave
    // running compilers with the new renderer, even if their slots go away.
    let previous = {
        let mut renderer = render.renderer.write();
        if let Some(old) = renderer.callback_resources.get::<Resources>() {
            resources.shared.surface_banks.workers = old.shared.surface_banks.workers.clone();
            resources.shared.lod_fades.workers = old.shared.lod_fades.workers.clone();
            resources.shared.shadow_masks.workers = old.shared.shadow_masks.workers.clone();
            (resources.shared.screen_reflections.surfaces)
                .keep_workers(&old.shared.screen_reflections.surfaces);
        }
        renderer.callback_resources.insert(resources)
    };
    drop(previous);
    metrics
}

/// Column-major native view and projection matrices.
pub type CameraMatrices = ([[f32; 4]; 4], [[f32; 4]; 4]);

/// Validated frontend-owned navigation context; it contains no GPU resources.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraState {
    pub target: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub orthographic: bool,
}
impl CameraState {
    /// Column-major matrices used by the native viewport (right-handed, depth 0..1).
    pub fn matrices(self, aspect: f32) -> Option<CameraMatrices> {
        if !self.is_valid() {
            return None;
        }
        let (view, projection, _) = Camera::from_state(self).checked_matrices(aspect)?;
        Some((view.to_cols_array_2d(), projection.to_cols_array_2d()))
    }
    pub fn is_valid(self) -> bool {
        self.target
            .into_iter()
            .all(|v| v.is_finite() && v.abs() <= 1.0e7)
            && self.yaw.is_finite()
            && self.pitch.is_finite()
            && self.pitch.abs() <= std::f32::consts::FRAC_PI_2
            && self.distance.is_finite()
            && (0.01..=1.0e7).contains(&self.distance)
    }
}
/// Checked perspective matrices for authored player views, shared by native
/// rendering and headless application observations.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayerViewProjection {
    pub eye: [f32; 3],
    pub view: [[f32; 4]; 4],
    pub projection: [[f32; 4]; 4],
}

fn player_view_camera(view: rot_scene::ResolvedPlayerView) -> Camera {
    Camera {
        target: Vec3::from_array(view.anchor),
        yaw: view.yaw,
        pitch: view.pitch,
        distance: view.distance,
        orthographic: false,
        flat: false,
    }
}

fn player_matrices(view: rot_scene::ResolvedPlayerView, aspect: f32) -> Option<(Mat4, Mat4, Mat4)> {
    if !(0.01..=100.0).contains(&aspect)
        || !(10.0..=120.0).contains(&view.vertical_fov_degrees)
        || !(0.1..=1000.0).contains(&view.distance)
        || !view.pitch.is_finite()
        || view.pitch.abs() > 89.0_f32.to_radians()
    {
        return None;
    }
    let camera = player_view_camera(view);
    if !camera.state().is_valid() {
        return None;
    }
    let (view, projection, overlay) =
        camera.matrices_with_lens(aspect, view.vertical_fov_degrees.to_radians(), Vec3::Y);
    (view.is_finite() && projection.is_finite() && overlay.is_finite())
        .then_some((view, projection, overlay))
}

pub fn player_view_projection(
    view: rot_scene::ResolvedPlayerView,
    aspect: f32,
) -> Option<PlayerViewProjection> {
    let camera = player_view_camera(view);
    let (view, projection, _) = player_matrices(view, aspect)?;
    Some(PlayerViewProjection {
        eye: (camera.target + camera.direction() * camera.distance).to_array(),
        view: view.to_cols_array_2d(),
        projection: projection.to_cols_array_2d(),
    })
}

fn transform_camera_matrices(
    camera: rot_scene::component_scene::TransformCameraPose,
    aspect: f32,
) -> Option<(Mat4, Mat4, Mat4)> {
    let aspect = camera.aspect_ratio.unwrap_or(aspect);
    if !(0.01..=100.0).contains(&aspect) {
        return None;
    }
    transform_camera_matrices_at_aspect(camera, aspect)
}

fn transform_camera_matrices_at_aspect(
    camera: rot_scene::component_scene::TransformCameraPose,
    aspect: f32,
) -> Option<(Mat4, Mat4, Mat4)> {
    if !aspect.is_finite() || aspect <= 0. {
        return None;
    }
    let eye = Vec3::from_array(camera.eye);
    let forward = Vec3::from_array(camera.forward);
    let up = Vec3::from_array(camera.up);
    if !eye.is_finite()
        || !forward.is_normalized()
        || !up.is_normalized()
        || forward.dot(up).abs() > 1.0e-4
    {
        return None;
    }
    use rot_scene::component_scene::TransformProjection;
    let view = Mat4::look_to_rh(eye, forward, up);
    let (projection, overlay) = match camera.projection {
        TransformProjection::Perspective {
            vertical_fov_degrees,
        } => {
            if !(10.0..=120.0).contains(&vertical_fov_degrees) {
                return None;
            }
            let fov = vertical_fov_degrees.to_radians();
            match camera.clip {
                None => (
                    Mat4::perspective_rh(fov, aspect, 0.1, 1000.0),
                    Mat4::perspective_rh_gl(fov, aspect, 0.1, 1000.0),
                ),
                Some(clip) => {
                    let near = f64::from(clip.near);
                    let fov = f64::from(vertical_fov_degrees).to_radians();
                    let aspect = f64::from(aspect);
                    if let Some(far) = clip.far {
                        let far = f64::from(far);
                        (
                            glam::DMat4::perspective_rh(fov, aspect, near, far).as_mat4(),
                            glam::DMat4::perspective_rh_gl(fov, aspect, near, far).as_mat4(),
                        )
                    } else {
                        let projection =
                            glam::DMat4::perspective_infinite_rh(fov, aspect, near).as_mat4();
                        let mut overlay = projection;
                        overlay.w_axis.z *= 2.;
                        (projection, overlay)
                    }
                }
            }
        }
        TransformProjection::Orthographic { vertical_size } => {
            let clip = camera.clip?;
            let near = f64::from(clip.near);
            let far = f64::from(clip.far?);
            if !(0.01..=10_000.).contains(&vertical_size) || near <= 0. || far <= near {
                return None;
            }
            let half_height = f64::from(vertical_size) * 0.5;
            let half_width = half_height * f64::from(aspect);
            (
                glam::DMat4::orthographic_rh(
                    -half_width,
                    half_width,
                    -half_height,
                    half_height,
                    near,
                    far,
                )
                .as_mat4(),
                glam::DMat4::orthographic_rh_gl(
                    -half_width,
                    half_width,
                    -half_height,
                    half_height,
                    near,
                    far,
                )
                .as_mat4(),
            )
        }
    };
    (view.is_finite() && projection.is_finite() && overlay.is_finite())
        .then_some((view, projection, overlay))
}

fn transform_camera_eye_mode(camera: rot_scene::component_scene::TransformCameraPose) -> [f32; 4] {
    use rot_scene::component_scene::TransformProjection;
    match camera.projection {
        TransformProjection::Perspective { .. } => {
            Vec3::from_array(camera.eye).extend(1.).to_array()
        }
        TransformProjection::Orthographic { .. } => {
            (-Vec3::from_array(camera.forward)).extend(0.).to_array()
        }
    }
}

pub fn transform_camera_projection(
    camera: rot_scene::component_scene::TransformCameraPose,
    aspect: f32,
) -> Option<PlayerViewProjection> {
    let (view, projection, _) = transform_camera_matrices(camera, aspect)?;
    Some(PlayerViewProjection {
        eye: camera.eye,
        view: view.to_cols_array_2d(),
        projection: projection.to_cols_array_2d(),
    })
}

/// Largest centered content rectangle in physical pixels. An odd spare pixel
/// falls on the right or bottom edge. Lua's screen conversions use the same
/// function.
fn camera_content_pixels(size: [u32; 2], aspect: Option<f32>) -> [u32; 4] {
    rot_scene::camera_screen::content_pixels(size, aspect)
}

/// Observe the same transform camera matrices and normalized content rectangle
/// painted by the player for an output of this physical size.
pub fn transform_camera_output_projection(
    camera: rot_scene::component_scene::TransformCameraPose,
    output: [u32; 2],
) -> Option<(PlayerViewProjection, [f32; 4])> {
    let [width, height] = output;
    if width == 0 || height == 0 {
        return None;
    }
    let projection = transform_camera_projection(camera, width as f32 / height as f32)?;
    let [x, y, w, h] = camera_content_pixels(output, camera.aspect_ratio);
    Some((
        projection,
        [
            x as f32 / width as f32,
            y as f32 / height as f32,
            w as f32 / width as f32,
            h as f32 / height as f32,
        ],
    ))
}

/// The Game view's size in physical pixels, snapped as the view snaps its
/// content, for Lua's screen conversions.
pub fn game_screen_pixels(rect: egui::Rect, dpi: f32) -> Option<[u32; 2]> {
    let size = (rect.max.to_vec2() * dpi).round() - (rect.min.to_vec2() * dpi).round();
    (size.x >= 1.0 && size.y >= 1.0).then_some([size.x as u32, size.y as u32])
}

pub fn transform_camera_viewport(
    rect: egui::Rect,
    dpi: f32,
    aspect: f32,
) -> Option<(egui::Rect, bool)> {
    let pixel_min = (rect.min.to_vec2() * dpi).round();
    let size = (rect.max.to_vec2() * dpi).round() - pixel_min;
    let output = [size.x as u32, size.y as u32];
    if output.contains(&0) {
        return None;
    }
    let [x, y, w, h] = camera_content_pixels(output, Some(aspect));
    let has_bars = [w, h] != output;
    if !has_bars {
        return Some((rect, false));
    }
    let min = ((pixel_min + egui::vec2(x as f32, y as f32)) / dpi).to_pos2();
    let max = ((pixel_min + egui::vec2((x + w) as f32, (y + h) as f32)) / dpi).to_pos2();
    Some((egui::Rect::from_min_max(min, max), true))
}

#[cfg(test)]
#[test]
fn player_view_keeps_vertical_fov_and_rejects_invalid_lenses() {
    let camera = rot_scene::ResolvedPlayerView {
        anchor: [0., 1., 0.],
        yaw: 0.,
        pitch: 0.,
        distance: 6.,
        vertical_fov_degrees: 60.,
    };
    let narrow = player_view_projection(camera, 4. / 3.).unwrap();
    let wide = player_view_projection(camera, 16. / 9.).unwrap();
    assert_eq!(narrow.eye, [0., 1., 6.]);
    assert_eq!(narrow.view, wide.view);
    assert_eq!(narrow.projection[1][1], wide.projection[1][1]);
    assert!((wide.projection[0][0] / narrow.projection[0][0] - 0.75).abs() < 1e-6);
    assert!(player_view_projection(camera, 0.).is_none());
    assert!(player_view_projection(camera, f32::NAN).is_none());
    assert!(player_view_projection(
        rot_scene::ResolvedPlayerView {
            distance: 0.,
            ..camera
        },
        1.
    )
    .is_none());
    assert!(player_view_projection(
        rot_scene::ResolvedPlayerView {
            vertical_fov_degrees: 179.,
            ..camera
        },
        1.
    )
    .is_none());
    assert!(player_view_projection(
        rot_scene::ResolvedPlayerView {
            pitch: 89.0_f32.to_radians(),
            ..camera
        },
        1.
    )
    .is_some());
    assert!(player_view_projection(
        rot_scene::ResolvedPlayerView {
            pitch: std::f32::consts::FRAC_PI_2,
            ..camera
        },
        1.
    )
    .is_none());
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ShadingMode {
    #[default]
    Lit,
    Unlit,
    Wireframe,
    Normals,
    Roughness,
    Metallic,
    Albedo,
    Ao,
    Depth,
    Clusters,
    Cascades,
}

impl ShadingMode {
    pub const ALL: [Self; 11] = [
        Self::Lit,
        Self::Unlit,
        Self::Wireframe,
        Self::Normals,
        Self::Roughness,
        Self::Metallic,
        Self::Albedo,
        Self::Ao,
        Self::Depth,
        Self::Clusters,
        Self::Cascades,
    ];

    pub const fn id(self) -> u32 {
        match self {
            Self::Lit => 0,
            Self::Unlit => 1,
            Self::Wireframe => 2,
            Self::Normals => 3,
            Self::Roughness => 4,
            Self::Metallic => 5,
            Self::Albedo => 6,
            Self::Ao => 7,
            Self::Depth => 8,
            Self::Clusters => 9,
            Self::Cascades => 10,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Lit => "Lit",
            Self::Unlit => "Unlit",
            Self::Wireframe => "Wireframe",
            Self::Normals => "Normals",
            Self::Roughness => "Roughness",
            Self::Metallic => "Metallic",
            Self::Albedo => "Albedo",
            Self::Ao => "AO",
            Self::Depth => "Depth",
            Self::Clusters => "Clusters",
            Self::Cascades => "Cascades",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "lit" => Some(Self::Lit),
            "unlit" => Some(Self::Unlit),
            "wireframe" => Some(Self::Wireframe),
            "normals" => Some(Self::Normals),
            "roughness" => Some(Self::Roughness),
            "metallic" => Some(Self::Metallic),
            "albedo" => Some(Self::Albedo),
            "ao" | "ambient_occlusion" => Some(Self::Ao),
            "depth" => Some(Self::Depth),
            "clusters" | "light_clusters" => Some(Self::Clusters),
            "cascades" | "shadow_cascades" => Some(Self::Cascades),
            _ => None,
        }
    }

    pub const fn next(self) -> Self {
        let next_idx = (self.id() as usize + 1) % Self::ALL.len();
        Self::ALL[next_idx]
    }

    pub const fn is_debug(self) -> bool {
        !matches!(self, Self::Lit)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewPreset {
    Front,
    Back,
    Left,
    Right,
    Top,
    Bottom,
    Isometric,
    Free,
}
/// Optional editor navigation. Keyboard movement requires focused viewport input
/// and RMB held; frontends must disable it while text, modal or gesture owns input.
/// Visible text for the shared viewport controls and warnings.
#[derive(Debug)]
pub struct ViewportWording {
    pub perspective: &'static str,
    pub orthographic: &'static str,
    pub projection_hint: &'static str,
    pub presets: &'static str,
    pub presets_hint: &'static str,
    pub reset: &'static str,
    pub fit: &'static str,
    pub fit_hint: &'static str,
    pub shading_hint: &'static str,
    pub shading_labels: [&'static str; 11],
    pub stats: &'static str,
    /// The 2D toggle on the view bar, and its tooltip.
    pub flat: &'static str,
    pub flat_hint: &'static str,
    pub colliders: &'static str,
    pub view_options: &'static str,
    pub stats_hint: &'static str,
    pub orientation_hint: &'static str,
    pub perspective_short: &'static str,
    pub orthographic_short: &'static str,
    pub frame_time: &'static str,
    pub fps: &'static str,
    pub gpu: &'static str,
    pub draw_calls: &'static str,
    pub triangles: &'static str,
    pub network: &'static str,
    pub fit_error: &'static str,
    pub light_error: &'static str,
    pub camera_error: &'static str,
    pub hierarchy_error: &'static str,
    pub preset_labels: [&'static str; 8],
}

static DEFAULT_VIEWPORT_WORDING: ViewportWording = ViewportWording {
    perspective: "Perspective",
    orthographic: "Orthographic",
    projection_hint: "Toggle perspective and orthographic projection.",
    presets: "View Presets",
    presets_hint: "Look along an axis, reset the camera or show view options",
    reset: "Reset Camera",
    fit: "Fit",
    fit_hint: "Frame the whole scene in the view",
    shading_hint: "Choose viewport shading or debug visualization mode.",
    shading_labels: [
        "Lit",
        "Unlit",
        "Wireframe",
        "Normals",
        "Roughness",
        "Metallic",
        "Albedo",
        "AO",
        "Depth",
        "Clusters",
        "Cascades",
    ],
    stats: "Stats",
    flat: "2D",
    flat_hint: "Hold the view flat along Z: no orbit or look; pan and zoom work.",
    colliders: "Colliders",
    view_options: "View Options",
    stats_hint: "Show frame time, FPS, draw calls and triangles.",
    orientation_hint: "Click an axis to align. Click the center to switch projection.",
    perspective_short: "Persp",
    orthographic_short: "Ortho",
    frame_time: "Frame",
    fps: "FPS",
    gpu: "GPU",
    draw_calls: "Draw Calls",
    triangles: "Triangles",
    network: "Network",
    fit_error: "Cannot frame this content. Reduce its scale or widen the viewport.",
    light_error: "Invalid lighting. Check the light settings.",
    camera_error: "Game camera unavailable. Check the camera and viewport size.",
    hierarchy_error: "Invalid hierarchy. Check the scene before opening it again.",
    preset_labels: [
        "Front (+Z)",
        "Back (−Z)",
        "Left (−X)",
        "Right (+X)",
        "Top (+Y)",
        "Bottom (−Y)",
        "Isometric",
        "Free Perspective",
    ],
};

/// Stable renderer slot within a host window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum ViewKey {
    #[default]
    Scene,
    Game,
    CameraPreview,
    /// The material editor's preview.
    MaterialPreview,
    /// A model in the asset Inspector.
    ModelPreview,
    /// The editor's further Scene views.
    Scene2,
    Scene3,
    Scene4,
}

impl ViewKey {
    const COUNT: usize = 8;
    const ALL: [Self; Self::COUNT] = [
        Self::Scene,
        Self::Game,
        Self::CameraPreview,
        Self::MaterialPreview,
        Self::ModelPreview,
        Self::Scene2,
        Self::Scene3,
        Self::Scene4,
    ];

    /// The editor's Scene views, the first one first.
    pub const SCENES: [Self; 4] = [Self::Scene, Self::Scene2, Self::Scene3, Self::Scene4];

    fn index(self) -> usize {
        self as usize
    }
}

pub fn view_metrics(render: &egui_wgpu::RenderState, key: ViewKey) -> Option<MetricsHandle> {
    let renderer = render.renderer.read();
    let resources = renderer.callback_resources.get::<Resources>()?;
    Some(resources.metrics[key.index()].clone())
}

/// The renderer's GPU allocations for a memory snapshot: each imported
/// texture and mesh, the built-in ones, and the render targets by name.
/// Call between frames on the thread that paints; it reads sizes the
/// renderer already holds and allocates only the list.
pub fn memory_rows(render: &egui_wgpu::RenderState) -> Option<profiler::memory::RendererMemory> {
    let renderer = render.renderer.read();
    Some(renderer.callback_resources.get::<Resources>()?.memory())
}

impl ViewKey {
    fn memory_name(self) -> &'static str {
        match self {
            Self::Scene => "Scene view",
            Self::Game => "Game view",
            Self::CameraPreview => "Camera preview",
            Self::MaterialPreview => "Material preview",
            Self::ModelPreview => "Model preview",
            Self::Scene2 => "Scene view 2",
            Self::Scene3 => "Scene view 3",
            Self::Scene4 => "Scene view 4",
        }
    }
}

impl Resources {
    fn memory(&self) -> profiler::memory::RendererMemory {
        use profiler::memory::{MemoryKind, MemoryRow, RendererMemory};
        let r = &self.shared;
        // Keys carry an allocation stamp after the asset ID; the editor and
        // Play may hold two copies of one asset, which share a row.
        let mut assets: BTreeMap<(MemoryKind, &str), u64> = BTreeMap::new();
        let meshes = r
            .meshes
            .iter()
            .map(|(key, mesh)| (MemoryKind::Mesh, key.as_str(), mesh.bytes));
        let textures = r
            .materials
            .texture_bytes()
            .map(|(key, bytes)| (MemoryKind::Texture, key, bytes));
        for (kind, key, bytes) in meshes.chain(textures) {
            *assets.entry((kind, authored_asset_id(key))).or_default() += bytes;
        }
        let mut rows = Vec::with_capacity(assets.len() + 16);
        rows.extend(
            assets
                .into_iter()
                .map(|((kind, id), bytes)| MemoryRow::asset(kind, id, bytes)),
        );
        // The same parts as the Tracked Assets track (`asset_metrics`).
        let (retired_mesh, retired_texture) = r.assets.retired_bytes(&r.meshes);
        let mut named = vec![
            (MemoryKind::Mesh, "Retiring meshes", retired_mesh),
            (MemoryKind::Texture, "Retiring textures", retired_texture),
            (
                MemoryKind::BuiltIn,
                "Built-in meshes",
                r.builtins.bytes()
                    + r.zero_uv.size()
                    + r.default_tangent.size()
                    + r.default_skin.size(),
            ),
            (
                MemoryKind::BuiltIn,
                "Fallback textures",
                r.materials.fallback_bytes(),
            ),
            (
                MemoryKind::RenderTarget,
                "Reflection probes",
                r.ibl_shared.local.bytes(),
            ),
            (
                MemoryKind::BuiltIn,
                "Simulated particles",
                (r.particle_pipelines.as_ref()).map_or(0, |shared| shared.simulated.bytes()),
            ),
            (
                MemoryKind::RenderTarget,
                "World canvases",
                r.world_ui.as_ref().map_or(0, |ui| ui.stats().bytes),
            ),
        ];
        let mut targets = Vec::new();
        for key in ViewKey::ALL {
            let Some(view) = &self.views[key.index()] else {
                continue;
            };
            let name = key.memory_name();
            let target = view.target.as_ref().map_or(0, |target| {
                format_target_bytes(target.size, target.samples, target.format)
            });
            let retiring = view.retiring_target.as_ref().map_or(0, |old| {
                format_target_bytes(old.target.size, old.target.samples, old.target.format)
            });
            let (shadows, retiring_shadows) = view.shadows.bytes();
            targets.push((format!("{name} color and depth"), target + retiring));
            let lights = view.lights_2d.as_ref().map_or(0, lights_2d::View::bytes);
            targets.push((format!("{name} 2D lights"), lights));
            targets.push((format!("{name} shadow maps"), shadows + retiring_shadows));
        }
        named.retain(|(_, _, bytes)| *bytes != 0);
        rows.extend(
            named
                .into_iter()
                .map(|(kind, name, bytes)| MemoryRow::named(kind, name, bytes)),
        );
        rows.extend(
            targets
                .into_iter()
                .filter(|(_, bytes)| *bytes != 0)
                .map(|(name, bytes)| MemoryRow::named(MemoryKind::RenderTarget, name, bytes)),
        );
        let tracked_assets = rows
            .iter()
            .filter(|row| matches!(row.kind, MemoryKind::Texture | MemoryKind::Mesh))
            .map(|row| row.bytes)
            .sum();
        RendererMemory {
            tracked_assets,
            rows,
        }
    }
}

#[derive(Clone, Debug)]
pub struct NavigationOptions {
    pub view_key: ViewKey,
    /// Increment when new content must not reuse the retained image for this slot.
    pub view_content_epoch: u64,
    pub wording: &'static ViewportWording,
    /// Presentation-only: the native compact shell supplies these controls.
    pub show_controls: bool,
    /// Presentation-only ground guide, depth-tested with the editor scene.
    pub show_editor_grid: bool,
    /// Opt-in editor contour. Default-off so application selection retains its
    /// existing appearance; this is transient presentation, never scene content.
    pub selection_feedback: bool,
    pub enabled: bool,
    pub keyboard_enabled: bool,
    pub frame_selected: bool,
    pub reset: bool,
    pub movement_speed: f32,
    pub camera: Option<CameraState>,
    /// Use the committed scene player view without replacing editor navigation.
    pub player_view: bool,
    pub toggle_projection: bool,
    /// The 2D toggle: the Front view is held flat. Turning it on snaps to
    /// Front, turning it off returns to the free perspective view.
    pub flat_view: bool,
    pub view_preset: Option<ViewPreset>,
    /// An optional frontend command in the Scene view's preset menu.
    pub capture_camera_label: Option<&'static str>,
    pub capture_camera_requested: bool,
    /// A frontend-owned Fit succeeded outside the shared geometry route.
    /// Consumed once to clear its old diagnostic, without claiming a shared Fit.
    pub clear_fit_error: bool,
    /// Top-left corner of the visible viewport for the overlaid view controls,
    /// when side panels cover part of the surface. Defaults to the surface corner.
    /// The orientation gizmo uses the surface's top-right corner.
    pub overlay_origin: Option<egui::Pos2>,
    /// Editor/runtime viewport shading and debug view mode (default `Lit`).
    pub shading_mode: ShadingMode,
    /// Optional display effect for this caller’s lit view.
    pub screen_color: Option<PreparedScreenColor>,
    /// The Screen Color Shaders of the frame's cameras and Post Process
    /// Volumes that are ready, by source. A view whose camera or volume
    /// names a source not here draws no effect until it is.
    pub screen_colors: ScreenColorSet,
    /// Depth of Field and Auto Exposure. An editor's Scene view turns them
    /// off, as Unity's does, so the creator edits a sharp, steady image.
    pub lens_effects: bool,
    /// Motion blur, off by default. A host turns it on for a game view
    /// only while Play runs and is not paused, so the Scene view, previews,
    /// render textures and a paused game stay sharp.
    pub motion_blur: bool,
    /// Temporal anti-aliasing may keep a history in this view. A host
    /// turns it on for the Game view it draws in its window; the Scene
    /// view, previews, render textures and captures stay off and draw FXAA
    /// in its place, so they stay repeatable.
    pub temporal_aa: bool,
    /// This draw is one of several whose average is the picture, for a run
    /// that draws pictures for files. Such a picture smooths its edges and
    /// blurs motion by its samples, so TAA, FXAA and motion blur stay off.
    pub picture: Option<PictureSample>,
    /// How objects change level of detail in this view. A host asks for a
    /// memory in the views it keeps drawing; an image drawn once has none.
    pub lod_switching: LodSwitching,
    /// Show the image already drawn while nothing in the view has changed,
    /// in place of drawing it again. Off by default: an editor turns it on
    /// for the Scene views nobody is using.
    pub keep_still: bool,
    /// Seconds for material shaders in this view, in place of the frame's
    /// Play clock. An editor sets it to animate materials while editing.
    pub shader_time: Option<f32>,
    /// The Stats overlay is open. Toggled by the Stats button in the view options.
    pub show_stats: bool,
    pub collider_overlay_available: bool,
    pub show_colliders: bool,
    /// Renderer counters for the Stats overlay (from `install`).
    pub metrics: Option<MetricsHandle>,
    /// CPU time of the previous editor frame, for the Stats overlay.
    pub frame_cpu_seconds: Option<f32>,
    /// The Stats overlay's Network row while the game is in a session.
    pub network: Option<String>,
    pub profiler: Option<profiler::Receipt>,
    pub frame_debugger: Option<frame_debugger::Request>,
    /// The surface may hold keyboard focus (a running game owns the keys).
    /// Off by default so Tab skips the viewport like any other surface.
    pub focusable: bool,
    /// The player's graphics quality for a game view. The default draws
    /// as before; the editor's Scene view always keeps it.
    pub quality: rot_scene::quality::ResolvedQuality,
    /// A Game view's fixed resolution: the whole view is drawn at this many
    /// pixels, whatever its size on screen, and the image is scaled to fit.
    /// Render scale applies on top, as in a built game.
    pub fixed_resolution: Option<[u32; 2]>,
    /// The fixed resolution is a project's Pixel Size: it is drawn at
    /// exactly that size, whatever the render scale, and a view that is a
    /// whole-number multiple of it shows it with no blending between pixels
    /// (`pixel_size_layout` gives that view).
    pub pixel_perfect: bool,
    /// Paints the frame's Canvases in the world. Without it they are not
    /// drawn.
    pub world_ui: Option<world_ui::WorldUi>,
    /// The project's packed pictures: sprites and tilemaps draw from these
    /// pages instead of the textures they name.
    pub atlases: Option<Arc<rot_assets::AtlasMap>>,
}

impl NavigationOptions {
    /// The quality a view draws with: a Pixel Size ignores render scale.
    fn drawn_quality(&self) -> rot_scene::quality::ResolvedQuality {
        let mut quality = self.quality;
        if self.pixel_perfect && self.fixed_resolution.is_some() {
            quality.render_scale = rot_scene::quality::RenderScale::FULL;
        }
        quality
    }
}
impl Default for NavigationOptions {
    fn default() -> Self {
        Self {
            view_key: ViewKey::default(),
            view_content_epoch: 0,
            wording: &DEFAULT_VIEWPORT_WORDING,
            show_controls: true,
            show_editor_grid: false,
            selection_feedback: false,
            enabled: true,
            keyboard_enabled: false,
            frame_selected: false,
            reset: false,
            movement_speed: 4.0,
            camera: None,
            player_view: false,
            toggle_projection: false,
            flat_view: false,
            view_preset: None,
            capture_camera_label: None,
            capture_camera_requested: false,
            clear_fit_error: false,
            overlay_origin: None,
            shading_mode: ShadingMode::Lit,
            screen_color: None,
            screen_colors: Default::default(),
            lens_effects: true,
            motion_blur: false,
            temporal_aa: false,
            picture: None,
            lod_switching: LodSwitching::Plain,
            keep_still: false,
            shader_time: None,
            show_stats: false,
            collider_overlay_available: false,
            show_colliders: false,
            metrics: None,
            frame_cpu_seconds: None,
            network: None,
            profiler: None,
            frame_debugger: None,
            focusable: false,
            quality: Default::default(),
            fixed_resolution: None,
            pixel_perfect: false,
            world_ui: None,
            atlases: None,
        }
    }
}
#[derive(Clone, Copy, Debug)]
struct Camera {
    target: Vec3,
    yaw: f32,
    pitch: f32,
    distance: f32,
    orthographic: bool,
    /// The 2D view: orbit and look do nothing; pan and zoom still move.
    flat: bool,
}
impl Default for Camera {
    fn default() -> Self {
        Self {
            target: Vec3::ZERO,
            yaw: 0.65,
            pitch: 0.45,
            distance: 8.0,
            orthographic: false,
            flat: false,
        }
    }
}
impl Camera {
    fn fit(
        scene: &Scene,
        meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
        aspect: f32,
    ) -> Option<Self> {
        Self::fit_objects(DrawScene::from(scene).objects(), meshes, aspect)
    }
    fn fit_objects<'a>(
        objects: impl Iterator<Item = (&'a Object, Mat4)>,
        meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
        aspect: f32,
    ) -> Option<Self> {
        Self::fit_objects_with_points(
            objects,
            std::iter::empty(),
            meshes,
            &rot_scene::tilemap::GeneratedMeshes::NONE,
            aspect,
        )
    }
    fn fit_objects_with_points<'a>(
        objects: impl Iterator<Item = (&'a Object, Mat4)>,
        points: impl Iterator<Item = DVec3>,
        meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
        generated: &rot_scene::tilemap::GeneratedMeshes,
        aspect: f32,
    ) -> Option<Self> {
        if !aspect.is_finite() || aspect <= 0.0 {
            return None;
        }
        let mut count = 0;
        let mut low = DVec3::splat(f64::INFINITY);
        let mut high = DVec3::splat(f64::NEG_INFINITY);
        for (object, matrix) in objects {
            count += 1;
            let matrix = matrix.as_dmat4();
            let mesh = object.mesh.as_deref().and_then(|id| generated.get(id));
            if let Some(mesh) = mesh.or_else(|| object_mesh(object, meshes)) {
                for vertex in &mesh.vertices {
                    let p = matrix.transform_point3(Vec3::from(vertex.position).as_dvec3());
                    if !p.is_finite() {
                        return None;
                    }
                    low = low.min(p);
                    high = high.max(p);
                }
            } else {
                for x in [-0.5, 0.5] {
                    for y in [-0.5, 0.5] {
                        for z in [-0.5, 0.5] {
                            let p = matrix.transform_point3(DVec3::new(x, y, z));
                            if !p.is_finite() {
                                return None;
                            }
                            low = low.min(p);
                            high = high.max(p);
                        }
                    }
                }
            }
        }
        for point in points {
            if !point.is_finite() {
                return None;
            }
            count += 1;
            low = low.min(point);
            high = high.max(point);
        }
        let (target, distance) = if count == 0 {
            (DVec3::ZERO, 8.0)
        } else {
            ((low + high) * 0.5, (high - low).length().max(1.0) * 1.5)
        };
        // The diagonal sphere fits vertically. Apply the actual portrait
        // aspect before narrowing, so rounding cannot admit an oversized fit.
        let distance = distance / f64::from(aspect.min(1.0));
        if !target.is_finite()
            || target.abs().max_element() > 1.0e7
            || !distance.is_finite()
            || !(0.01..=1.0e7).contains(&distance)
        {
            return None;
        }
        let camera = Self {
            target: target.as_vec3(),
            distance: distance as f32,
            ..Self::default()
        };
        camera.checked_matrices(aspect).map(|_| camera)
    }
    fn state(self) -> CameraState {
        CameraState {
            target: self.target.to_array(),
            yaw: self.yaw,
            pitch: self.pitch,
            distance: self.distance,
            orthographic: self.orthographic,
        }
    }
    fn from_state(state: CameraState) -> Self {
        Self {
            target: Vec3::from_array(state.target),
            yaw: state.yaw,
            pitch: state.pitch,
            distance: state.distance,
            orthographic: state.orthographic,
            flat: false,
        }
    }
    fn direction(self) -> Vec3 {
        Vec3::new(
            self.yaw.sin() * self.pitch.cos(),
            self.pitch.sin(),
            self.yaw.cos() * self.pitch.cos(),
        )
    }
    fn eye_mode(self) -> [f32; 4] {
        if self.orthographic {
            self.direction().extend(0.).to_array()
        } else {
            (self.target + self.direction() * self.distance)
                .extend(1.)
                .to_array()
        }
    }
    fn up(self) -> Vec3 {
        if self.direction().y.abs() > 0.999 {
            Vec3::Z
        } else {
            Vec3::Y
        }
    }
    fn set_preset(&mut self, preset: ViewPreset) {
        let (yaw, pitch) = match preset {
            ViewPreset::Front => (0.0, 0.0),
            ViewPreset::Back => (std::f32::consts::PI, 0.0),
            ViewPreset::Left => (-std::f32::consts::FRAC_PI_2, 0.0),
            ViewPreset::Right => (std::f32::consts::FRAC_PI_2, 0.0),
            ViewPreset::Top => (0.0, std::f32::consts::FRAC_PI_2),
            ViewPreset::Bottom => (0.0, -std::f32::consts::FRAC_PI_2),
            ViewPreset::Isometric => (
                std::f32::consts::FRAC_PI_4,
                (1.0_f32 / 2.0_f32.sqrt()).atan(),
            ),
            ViewPreset::Free => (0.65, 0.45),
        };
        self.yaw = yaw;
        self.pitch = pitch;
        self.orthographic = preset != ViewPreset::Free;
    }
    fn frame(&mut self, fitted: Self) {
        self.target = fitted.target;
        self.distance = fitted.distance;
    }
    fn checked_matrices(self, aspect: f32) -> Option<(Mat4, Mat4, Mat4)> {
        if !self.state().is_valid() || !aspect.is_finite() || aspect <= 0.0 {
            return None;
        }
        let (view, projection, overlay) = self.matrices(aspect);
        (view.is_finite() && projection.is_finite() && overlay.is_finite())
            .then_some((view, projection, overlay))
    }
    fn navigate(&mut self, delta: egui::Vec2, pan: bool, speed: f32, height: f32) {
        if pan {
            let right = self.up().cross(self.direction()).normalize();
            let up = self.direction().cross(right);
            let factor = 2.0 * self.distance * (22.5_f32.to_radians()).tan() / height.max(1.0)
                * (speed / 4.0);
            self.target += (-right * delta.x + up * delta.y) * factor;
        } else {
            self.yaw -= delta.x * 0.008;
            self.pitch = (self.pitch + delta.y * 0.008).clamp(-1.45, 1.45);
        }
    }
    /// Orbit around the pivot (Unity's Alt+left-drag).
    fn orbit(&mut self, delta: egui::Vec2) {
        if self.flat {
            return;
        }
        self.navigate(delta, false, 4.0, 1.0);
    }
    /// Turn the camera in place, keeping the eye fixed (Unity's right-drag).
    fn look(&mut self, delta: egui::Vec2) {
        if self.flat {
            return;
        }
        let eye = self.target + self.direction() * self.distance;
        self.navigate(delta, false, 4.0, 1.0);
        self.target = eye - self.direction() * self.distance;
    }
    /// Zoom by a factor of the pivot distance; positive `amount` moves closer.
    fn zoom(&mut self, amount: f32) {
        self.distance = (self.distance * (-amount).exp()).clamp(0.01, 1.0e7);
    }
    /// Holds the 2D view whatever moved the camera this frame.
    fn keep_flat(&mut self) {
        if self.flat {
            self.set_preset(ViewPreset::Front);
        }
    }
    /// Separate view and projections keep toolkit clip-depth conventions explicit.
    fn matrices(self, aspect: f32) -> (Mat4, Mat4, Mat4) {
        self.matrices_with_lens(aspect, 45.0_f32.to_radians(), self.up())
    }

    fn matrices_with_lens(self, aspect: f32, fov: f32, up: Vec3) -> (Mat4, Mat4, Mat4) {
        let direction = self.direction();
        let view = Mat4::look_to_rh(self.target + direction * self.distance, -direction, up);
        let near = self.distance * 0.001;
        let far = self.distance * 100.0;
        if self.orthographic {
            let height = self.distance * (fov * 0.5).tan();
            let width = height * aspect;
            (
                view,
                Mat4::orthographic_rh(-width, width, -height, height, near, far),
                Mat4::orthographic_rh_gl(-width, width, -height, height, near, far),
            )
        } else {
            (
                view,
                Mat4::perspective_rh(fov, aspect, near, far),
                Mat4::perspective_rh_gl(fov, aspect, near, far),
            )
        }
    }
}
#[cfg(test)]
mod assembly_gate_tests;

#[derive(Clone, Copy)]
struct DrawScene<'a> {
    scene: &'a Scene,
    reflection_probes: &'a [rot_scene::ResolvedReflectionProbe],
    light_probes: &'a [rot_scene::ResolvedLightProbe],
    /// Baked Light Probe Volumes; their files are read from the textures.
    light_probe_volumes: &'a [rot_scene::ResolvedLightProbeVolume],
    prepared: Option<&'a rot_scene::HierarchyDraw>,
    matrices: Option<&'a [Mat4]>,
    skin_matrices: &'a [Mat4],
    skin_ranges: &'a [(u32, u32)],
    lod_rows: Option<&'a rot_scene::MeshLodRows>,
    /// Rows that do not cast a shadow or are not drawn; none at defaults.
    shadow_rows: Option<&'a rot_scene::ShadowCastRows>,
    /// Rows that play a blend shape; none while every shape rests.
    shape_rows: Option<&'a rot_scene::ShapeRows>,
    /// Static Mesh Renderers, when the scene has a bake to draw on them.
    static_rows: Option<&'a rot_scene::StaticRows>,
    foliage: &'a [rot_scene::foliage::FoliageRow],
    /// Meshes built from components, read before `meshes` by mesh ID.
    generated: &'a rot_scene::tilemap::GeneratedMeshes,
    particles: Option<&'a Arc<rot_scene::particles::ParticleFrame>>,
    /// Sprite cells and Sorting Orders that differ from their materials.
    sprites: Option<&'a rot_scene::sprite::SpriteFrame>,
    unpickable: Option<&'a BTreeSet<String>>,
    transform_camera: Option<rot_scene::component_scene::TransformCameraPose>,
    camera_outputs: &'a [rot_scene::camera_output::CameraOutputView],
    excluded_objects: &'a [String],
    /// Seconds of Play for material shaders.
    shader_time: f32,
    /// The project's Shader Values and what each holds.
    shader_values: Option<&'a rot_scene::shader_values::ShaderValues>,
    /// Multiplies a mesh's height on screen before its LOD level is chosen.
    lod_bias: f32,
    /// The size in pixels of the picture this view shows, by which a terrain
    /// is drawn coarser far away. Zero draws every terrain as one mesh, and
    /// without an end to them it is drawn in full.
    pixels: [f32; 2],
    /// Which of its view's cameras this draws, for the memory of levels.
    lod_place: lod_memory::Place,
    /// The levels this camera showed; none takes each from its height.
    lod_memory: Option<&'a lod_memory::View>,
    /// The wind Foliage with a Wind Response sways in.
    wind: rot_scene::wind::Wind,
    /// Wind Zones where the frame places them.
    wind_zones: &'a [rot_scene::wind_zone::ZoneAt],
    /// The post-processing to draw: the scene's, or what a running game set.
    post_process: Option<&'a rot_scene::PostProcess>,
    /// Post Process Volumes; each view resolves them over `post_process`
    /// for its own camera (`post_volumes::for_view`).
    post_volumes: &'a [rot_scene::post_volume::VolumeFrame],
    flares: &'a [rot_scene::lens_flare::DrawFlare],
    /// Waters with Underwater on.
    waters: &'a [rot_scene::water_volume::DrawWater],
    /// The scene's Light 2Ds. None where nothing says what lights a Lit
    /// sprite, which then shows its own colours.
    lights_2d: Option<&'a [rot_scene::light_2d::DrawLight2d]>,
    /// Cameras whose Post-processing is not Scene, sorted by ID.
    camera_looks: &'a [rot_scene::camera_post::CameraLook],
    /// The Post-processing choice of the camera this view draws; None for
    /// the Scene view and for a camera that follows the scene.
    camera_post: Option<&'a rot_scene::camera_post::CameraPostProcessing>,
    /// The camera this view draws, by a hash of its component ID; motion
    /// blur starts again when it changes.
    camera_key: u64,
    /// Shapes a running game's scripts drew with `host.debug`.
    debug_shapes: Option<&'a Arc<rot_scene::debug_draw::DebugShapes>>,
    /// Motion blur or TAA may run in this view: collect each draw row's
    /// key and pose for motion vectors (`post_velocity`).
    motion_vectors: bool,
    /// Cameras that hide a layer, sorted by ID.
    camera_culling: &'a [rot_scene::camera_culling::CameraCulling],
    /// Objects' layers while a camera hides one or a light leaves one out;
    /// without them every object counts as Default.
    object_layers: Option<&'a rot_scene::camera_culling::ObjectLayers>,
    /// The layers the camera this view draws hides; 0 for the Scene view.
    hidden_layers: u32,
    /// The camera this view draws has Snap to Pixels.
    snaps_to_pixels: bool,
    /// Canvases in the world, and what paints them.
    ui_world: Option<&'a Arc<rot_scene::game_ui::world::UiWorldFrame>>,
    world_ui: Option<&'a world_ui::WorldUi>,
    /// Pages that hold pictures of sprites and tilemaps.
    atlases: Option<&'a rot_assets::AtlasMap>,
}

impl<'a> From<&'a Scene> for DrawScene<'a> {
    fn from(scene: &'a Scene) -> Self {
        Self {
            scene,
            reflection_probes: &scene.reflection_probes,
            light_probes: &scene.light_probes,
            light_probe_volumes: &[],
            prepared: None,
            matrices: None,
            skin_matrices: &[],
            skin_ranges: &[],
            lod_rows: None,
            shadow_rows: None,
            shape_rows: None,
            static_rows: None,
            foliage: &[],
            generated: &rot_scene::tilemap::GeneratedMeshes::NONE,
            particles: None,
            sprites: None,
            unpickable: None,
            transform_camera: None,
            camera_outputs: &[],
            excluded_objects: &[],
            shader_time: 0.0,
            shader_values: None,
            lod_bias: 1.0,
            pixels: [0.0; 2],
            lod_place: Default::default(),
            lod_memory: None,
            wind: scene.wind.unwrap_or_default(),
            wind_zones: &[],
            post_process: scene.post_process.as_ref(),
            post_volumes: &[],
            flares: &[],
            waters: &[],
            lights_2d: None,
            camera_looks: &[],
            camera_post: None,
            camera_key: 0,
            debug_shapes: None,
            motion_vectors: false,
            camera_culling: &[],
            object_layers: None,
            hidden_layers: 0,
            snaps_to_pixels: false,
            ui_world: None,
            world_ui: None,
            atlases: None,
        }
    }
}

impl<'a> DrawScene<'a> {
    fn from_frame(frame: &'a rot_scene::SceneDrawFrame) -> Self {
        let prepared = frame.hierarchy().map(Arc::as_ref);
        Self {
            reflection_probes: if frame.is_component_frame() {
                prepared.map_or(&[], rot_scene::HierarchyDraw::reflection_probes)
            } else {
                &frame.scene().reflection_probes
            },
            light_probes: if frame.is_component_frame() {
                prepared.map_or(&[], rot_scene::HierarchyDraw::light_probes)
            } else {
                &frame.scene().light_probes
            },
            light_probe_volumes: prepared
                .filter(|_| frame.is_component_frame())
                .map_or(&[], rot_scene::HierarchyDraw::light_probe_volumes),
            prepared,
            matrices: prepared.map(rot_scene::HierarchyDraw::matrices),
            skin_matrices: prepared.map_or(&[][..], rot_scene::HierarchyDraw::skin_matrices),
            skin_ranges: prepared.map_or(&[][..], rot_scene::HierarchyDraw::skin_ranges),
            lod_rows: prepared
                .map(rot_scene::HierarchyDraw::lod_rows)
                .filter(|rows| !rows.is_empty()),
            foliage: prepared.map_or(&[], rot_scene::HierarchyDraw::foliage_rows),
            shadow_rows: prepared
                .map(rot_scene::HierarchyDraw::shadow_rows)
                .filter(|rows| !rows.is_empty()),
            shape_rows: prepared
                .map(rot_scene::HierarchyDraw::shape_rows)
                .filter(|rows| !rows.is_empty()),
            static_rows: prepared
                .map(rot_scene::HierarchyDraw::static_rows)
                .filter(|rows| rows.has_baked()),
            generated: frame.generated_meshes(),
            particles: frame.particles(),
            sprites: frame.sprites().map(Arc::as_ref),
            shader_time: frame.shader_time(),
            shader_values: frame.shader_values().map(Arc::as_ref),
            lod_bias: 1.0,
            pixels: [0.0; 2],
            wind: frame.wind(),
            wind_zones: prepared.map_or(&[], rot_scene::HierarchyDraw::wind_zones),
            post_process: frame.post_process(),
            post_volumes: prepared.map_or(&[], rot_scene::HierarchyDraw::post_volumes),
            flares: prepared.map_or(&[], rot_scene::HierarchyDraw::flares),
            waters: prepared.map_or(&[], rot_scene::HierarchyDraw::waters),
            lights_2d: prepared.map(rot_scene::HierarchyDraw::lights_2d),
            camera_looks: prepared.map_or(&[], rot_scene::HierarchyDraw::camera_looks),
            camera_culling: prepared.map_or(&[], rot_scene::HierarchyDraw::camera_culling),
            object_layers: frame.object_layers().map(Arc::as_ref),
            camera_outputs: frame.camera_outputs(),
            debug_shapes: frame.debug_shapes().filter(|shapes| !shapes.is_empty()),
            ui_world: frame.ui_world(),
            ..frame.scene().into()
        }
    }

    /// A committed frame as one viewport draws it: with the surface's
    /// camera pose, if it set one, and the Post-processing choice of the
    /// camera the surface names, or else of the frame's active camera.
    fn for_viewport(frame: &'a rot_scene::SceneDrawFrame, surface: &ViewportSurface) -> Self {
        Self {
            transform_camera: surface.transform_camera.or(frame.transform_camera()),
            ..Self::from_frame(frame)
        }
        .for_camera(surface.view_camera.as_deref().or_else(|| {
            frame
                .active_camera()
                .map(|camera| camera.component_id.as_ref())
        }))
    }

    /// This draw as the camera with this component ID sees it: with its
    /// Post-processing choice, when that is not Scene, and without the
    /// layers it hides.
    fn for_camera(self, camera: Option<&str>) -> Self {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::hash::DefaultHasher::new();
        camera.hash(&mut hasher);
        Self {
            camera_post: camera
                .and_then(|id| rot_scene::camera_post::look_of(self.camera_looks, id)),
            camera_key: hasher.finish(),
            hidden_layers: rot_scene::camera_culling::hidden_of(self.camera_culling, camera),
            snaps_to_pixels: rot_scene::camera_screen::snaps_to_pixels(
                self.prepared
                    .map_or(&[], rot_scene::HierarchyDraw::pixel_snap),
                camera,
            ),
            ..self
        }
    }

    /// Whether this view leaves the object out: a render texture's
    /// exclusion, or a layer its camera hides.
    fn skips(&self, object: &str) -> bool {
        self.excluded_objects.iter().any(|id| id == object)
            || (self.hidden_layers != 0
                && self.object_layers.map_or_else(
                    || rot_scene::camera_culling::hides_without_layers(self.hidden_layers),
                    |layers| layers.hides(self.hidden_layers, object),
                ))
    }

    /// This view's place in game time, while the host draws motion blur or
    /// keeps a temporal anti-aliasing history in it.
    fn motion_frame(&self, navigation: &NavigationOptions) -> Option<post_motion::Frame> {
        (navigation.motion_blur || navigation.temporal_aa).then(|| post_motion::Frame {
            blur: navigation.motion_blur,
            temporal: navigation.temporal_aa,
            ..post_motion::Frame::new(
                material_shader::view_time(navigation.shader_time, self.shader_time),
                (self.camera_key, self.scene.id.as_str()),
            )
        })
    }

    #[cfg(test)]
    fn pickable_objects(self) -> impl Iterator<Item = (&'a Object, Mat4)> {
        self.objects()
            .filter(move |(object, _)| self.unpickable.is_none_or(|ids| !ids.contains(&object.id)))
    }

    /// The frame's baked lighting for instances with these rows.
    fn baked_lighting(
        self,
        textures: &BTreeMap<String, Arc<rot_assets::Texture>>,
        (rows, lightmaps): (Vec<static_light::Row>, static_light::Lightmaps),
    ) -> static_light::Plan {
        let texture = self
            .static_rows
            .and_then(rot_scene::StaticRows::texture)
            .and_then(|id| textures.get(id))
            .cloned();
        static_light::Plan::new(texture, rows, lightmaps)
    }

    fn objects(self) -> impl Iterator<Item = (&'a Object, Mat4)> {
        self.scene
            .objects
            .iter()
            .enumerate()
            .map(move |(index, object)| (object, self.row_matrix(index)))
    }

    /// The world matrix a row draws with.
    fn row_matrix(self, row: usize) -> Mat4 {
        let object = &self.scene.objects[row];
        let matrix = self
            .matrices
            .map_or_else(|| model(object), |matrices| matrices[row]);
        self.sprite_quad(object)
            .map_or(matrix, |quad| matrix * quad)
    }

    /// A sprite showing a frame of another size or pivot than its authored
    /// one: the change to its rectangle, so drawing, picking, culling and
    /// framing all use the rectangle drawn.
    fn sprite_quad(self, object: &Object) -> Option<Mat4> {
        let sprites = self.sprites?;
        let material = object.material.as_deref()?;
        if object.primitive != Some(rot_scene::Primitive::Plane) || !material.starts_with("sprite.")
        {
            return None;
        }
        sprites.get(material)?.quad_matrix()
    }

    /// The object's mesh: a generated one by its ID, else the asset's.
    fn mesh(
        self,
        object: &Object,
        meshes: &'a BTreeMap<String, Arc<rot_assets::Mesh>>,
    ) -> Option<&'a Arc<rot_assets::Mesh>> {
        let generated = self.generated;
        object
            .mesh
            .as_deref()
            .and_then(|id| generated.get(id))
            .or_else(|| object_mesh(object, meshes))
    }

    fn first_foliage(self) -> usize {
        self.scene.objects.len() - self.foliage.len()
    }

    fn ordinary_objects(self) -> impl Iterator<Item = (&'a Object, Mat4)> {
        self.objects().take(self.first_foliage())
    }

    fn foliage_groups(
        self,
    ) -> impl Iterator<Item = ((&'a Object, Mat4), &'a rot_scene::foliage::FoliageRow)> {
        self.objects().skip(self.first_foliage()).zip(self.foliage)
    }

    /// The plants each foliage group draws in one view: `None` for a group
    /// without a Draw Distance, which draws every plant in order as before.
    fn foliage_selections(
        self,
        meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
        view: &foliage_cull::FoliageView,
    ) -> Vec<Option<Vec<(u32, f32)>>> {
        self.foliage_groups()
            .map(|((object, world), row)| {
                row.draw_distance?;
                let local = self
                    .mesh(object, meshes)
                    .and_then(|mesh| frustum::mesh_local_bounds(mesh))
                    .or_else(|| {
                        object
                            .mesh
                            .is_none()
                            .then_some(object.primitive)
                            .flatten()
                            .map(primitives::builtin_bounds)
                    })
                    .unwrap_or(primitives::CUBE_BOUNDS);
                foliage_cull::select(row, world, local, view)
            })
            .collect()
    }

    /// Ordinary rows, then the foliage plants `selections` keeps.
    fn instanced_objects_selected<'s>(
        self,
        selections: &'s [Option<Vec<(u32, f32)>>],
    ) -> impl Iterator<Item = (usize, (&'a Object, Mat4))> + use<'a, 's> {
        let first = self.first_foliage();
        self.ordinary_objects()
            .enumerate()
            .chain(self.foliage_groups().enumerate().flat_map(
                move |(group, ((object, world), row))| {
                    let placements = row.placements.as_slice();
                    let chosen = selections.get(group).and_then(Option::as_deref);
                    let count = chosen.map_or(placements.len(), <[_]>::len);
                    (0..count).map(move |k| {
                        let matrix = match chosen {
                            None => world * placements[k].matrix(),
                            Some(chosen) => {
                                let (index, scale) = chosen[k];
                                let matrix = placements[index as usize].matrix();
                                if scale == 1.0 {
                                    world * matrix
                                } else {
                                    world * matrix * Mat4::from_scale(Vec3::splat(scale))
                                }
                            }
                        };
                        (first + group, (object, matrix))
                    })
                },
            ))
    }

    fn instanced_objects(self) -> impl Iterator<Item = (usize, (&'a Object, Mat4))> {
        self.instanced_objects_where(|_, _| true)
    }

    fn instanced_objects_where<F: Fn(usize, &Object) -> bool + Copy>(
        self,
        include: F,
    ) -> impl Iterator<Item = (usize, (&'a Object, Mat4))> + use<'a, F> {
        let first = self.first_foliage();
        self.ordinary_objects()
            .enumerate()
            .filter(move |(row, (object, _))| include(*row, object))
            .chain(
                self.foliage_groups()
                    .enumerate()
                    .filter(move |(group, ((object, _), _))| include(first + *group, object))
                    .flat_map(move |(group, ((object, world), row))| {
                        row.placements.as_slice().iter().map(move |placement| {
                            (first + group, (object, world * placement.matrix()))
                        })
                    }),
            )
    }

    fn foliage_fit_points<F: Fn(&Object) -> bool>(
        self,
        meshes: &'a BTreeMap<String, Arc<rot_assets::Mesh>>,
        include: F,
    ) -> impl Iterator<Item = DVec3> + use<'a, F> {
        self.foliage_groups()
            .filter(move |((object, _), _)| include(object))
            .flat_map(move |((object, world), row)| {
                let placements = &row.placements;
                let (center, extents) = object_mesh(object, meshes)
                    .and_then(|mesh| frustum::mesh_local_bounds(mesh))
                    .unwrap_or(primitives::CUBE_BOUNDS);
                let mut lo = Vec3::splat(f32::INFINITY);
                let mut hi = Vec3::splat(f32::NEG_INFINITY);
                for placement in placements.as_slice() {
                    let (center, extents) =
                        frustum::world_aabb(world * placement.matrix(), center, extents);
                    lo = lo.min(center - extents);
                    hi = hi.max(center + extents);
                }
                [lo.as_dvec3(), hi.as_dvec3()]
            })
    }

    /// The shape weights a row plays, or none while every shape rests.
    fn shape_weights(self, index: usize) -> Option<&'a rot_scene::ShapeWeights> {
        self.shape_rows.and_then(|rows| rows.row(index))
    }

    /// A row's vertices with its blend shapes played, before skinning; none
    /// while every shape of `mesh` rests.
    fn posed(self, index: usize, mesh: &rot_assets::Mesh) -> Option<Vec<rot_assets::Vertex>> {
        shape_gpu::posed(mesh, self.shape_weights(index))
    }

    /// A row's own levels of detail. A skinned row has none: it keeps its
    /// original mesh and validated joint palette.
    fn lod_levels(self, index: usize) -> Option<&'a rot_scene::MeshLods> {
        self.lod_rows
            .and_then(|rows| rows.row(index))
            .filter(|_| self.skin_ranges.get(index).is_none_or(|range| range.1 == 0))
    }

    fn geometry_at(
        self,
        index: usize,
        object: &'a Object,
        matrix: Mat4,
        meshes: &'a BTreeMap<String, Arc<rot_assets::Mesh>>,
        view_projection: Mat4,
        cache: &mut mesh_lod::MeshBoundsCache<'a>,
    ) -> (mesh_lod::EffectiveGeometry<'a>, Option<[Vec3; 2]>) {
        if let Some(rot_scene::MeshLods { levels, .. }) = self.lod_levels(index) {
            mesh_lod::select(
                object,
                levels,
                meshes,
                view_projection * matrix,
                self.lod_bias,
                cache,
            )
        } else {
            let mut base = mesh_lod::EffectiveGeometry::base(object, meshes);
            if base.mesh.is_none() {
                base.mesh = self.mesh(object, meshes);
            }
            (base, None)
        }
    }

    fn lod_fit_points<F: Fn(&Object) -> bool>(
        self,
        meshes: &'a BTreeMap<String, Arc<rot_assets::Mesh>>,
        include: F,
    ) -> impl Iterator<Item = DVec3> + use<'a, F> {
        let mut bounds = mesh_lod::MeshBoundsCache::new();
        self.lod_rows
            .into_iter()
            .flat_map(move |rows| self.objects().enumerate().map(move |row| (rows, row)))
            .filter_map(move |(rows, (index, (object, matrix)))| {
                if !include(object) || self.skin_ranges.get(index).is_some_and(|range| range.1 > 0)
                {
                    return None;
                }
                let [lo, hi] =
                    mesh_lod::level_bounds(&rows.row(index)?.levels, meshes, &mut bounds)?;
                let matrix = matrix.as_dmat4();
                Some(std::array::from_fn::<_, 8, _>(|index| {
                    let coordinates = std::array::from_fn(|axis| {
                        f64::from(if index & (1 << axis) == 0 {
                            lo[axis]
                        } else {
                            hi[axis]
                        })
                    });
                    matrix.transform_point3(DVec3::from_array(coordinates))
                }))
            })
            .flatten()
    }
}

fn instance_matrices(matrix: Mat4) -> (Mat4, Mat3) {
    (matrix, Mat3::from_mat4(matrix).inverse().transpose())
}

fn model(object: &Object) -> Mat4 {
    let t = &object.transform;
    Mat4::from_scale_rotation_translation(
        Vec3::from(t.scale),
        Quat::from_euler(EulerRot::ZYX, t.rotation[2], t.rotation[1], t.rotation[0]),
        Vec3::from(t.translation),
    )
}

/// Paint a procedural-only scene. Imported references use the diagnostic cube fallback.
/// Unity-style navigation (see `render_viewport_with_materials`); Fit restores bounds. Scene changes require valid data.
pub fn viewport(ui: &mut egui::Ui, scene: &Scene, selected: Option<&str>) -> Option<String> {
    viewport_with_assets(ui, scene, selected, &BTreeMap::new())
}

/// Paint registered meshes, grouping objects by stable asset ID and retaining GPU buffers.
/// Mesh snapshots must be immutable, validated AssetStore output with stable Arc identity.
/// Missing references fall back to a cube; hosts must display their asset diagnostics.
pub fn viewport_with_assets(
    ui: &mut egui::Ui,
    scene: &Scene,
    selected: Option<&str>,
    meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
) -> Option<String> {
    viewport_interactive(ui, scene, selected.as_slice(), meshes, true).picked
}

#[derive(Debug, Default)]
struct FrameEvidence {
    view_key: ViewKey,
    scene_callback_queued: bool,
    state: std::sync::atomic::AtomicU8,
    pending_surface_shader: std::sync::atomic::AtomicBool,
    configuration: std::sync::atomic::AtomicU64,
    generation: std::sync::atomic::AtomicU64,
    view_content_epoch: u64,
    /// The sample of a picture this draw is.
    picture: Option<PictureSample>,
    /// The host lets the view keep an unchanged image.
    keep_still: bool,
    profiler: Option<profiler::Receipt>,
    debugger: Option<Box<frame_debugger::Invocation>>,
}
/// Scalar-only evidence for one exact callback; no scene/asset/callback owner.
/// Fresh means its newly encoded scene was composited in paint, not that GPU
/// execution or presentation has completed. Hosts cannot mutate this receipt.
#[derive(Clone, Debug, Default)]
pub struct FrameReceipt(Arc<FrameEvidence>);
impl FrameReceipt {
    #[cfg(test)]
    fn scene_callback(
        view_key: ViewKey,
        profiler: Option<profiler::Receipt>,
        debugger: Option<frame_debugger::Invocation>,
    ) -> Self {
        Self(Arc::new(FrameEvidence {
            view_key,
            scene_callback_queued: true,
            profiler,
            debugger: debugger.map(Box::new),
            ..Default::default()
        }))
    }

    /// Stable renderer slot for the layout pass that produced this receipt.
    pub fn view_key(&self) -> ViewKey {
        self.0.view_key
    }

    /// This viewport queued a scene callback. Its resources must be installed
    /// before painting. This says nothing about whether the callback painted.
    pub fn scene_callback_queued(&self) -> bool {
        self.0.scene_callback_queued
    }

    fn is_fresh_encoded(&self) -> bool {
        self.0.state.load(std::sync::atomic::Ordering::Acquire) == 1
    }

    pub fn is_fresh_painted(&self) -> bool {
        self.0.state.load(std::sync::atomic::Ordering::Acquire) == 3
    }
    fn reset(&self) {
        self.0.state.store(0, std::sync::atomic::Ordering::Release);
        self.0
            .pending_surface_shader
            .store(false, std::sync::atomic::Ordering::Release);
    }
    fn encoded(&self, generation: u64, configuration: u64) {
        self.0
            .generation
            .store(generation, std::sync::atomic::Ordering::Release);
        self.0
            .configuration
            .store(configuration, std::sync::atomic::Ordering::Release);
        self.0.state.store(1, std::sync::atomic::Ordering::Release);
    }
    fn retained(&self, generation: u64, configuration: u64) {
        self.0
            .generation
            .store(generation, std::sync::atomic::Ordering::Release);
        self.0
            .configuration
            .store(configuration, std::sync::atomic::Ordering::Release);
        self.0.state.store(2, std::sync::atomic::Ordering::Release);
    }
    fn matches_configuration(&self, generation: u64, configuration: u64) -> bool {
        self.0.generation.load(std::sync::atomic::Ordering::Acquire) == generation
            && self
                .0
                .configuration
                .load(std::sync::atomic::Ordering::Acquire)
                == configuration
    }
    fn painted(&self) -> bool {
        self.0
            .state
            .compare_exchange(
                1,
                3,
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Acquire,
            )
            .is_ok()
    }
}

/// Scene viewport geometry and camera state for frontend-owned overlays.
pub struct ViewportInteraction {
    pub receipt: FrameReceipt,
    pub rect: egui::Rect,
    pub player_content: Option<egui::Rect>,
    pub response: egui::Response,
    /// Newly clicked surface; the host decides whether an overlay consumes the click.
    pub picked: Option<String>,
    /// A box select finished this frame: the objects inside the box, possibly
    /// none. The host decides how it combines with the current selection.
    pub box_selection: Option<Vec<String>>,
    /// This frame evaluated a shared Fit/Reset candidate, including initial Fit.
    pub fit_attempted: bool,
    /// A rejected Fit leaves the last valid view installed. Frontends may retain
    /// this same actionable diagnostic alongside their other editor errors.
    pub fit_error: Option<&'static str>,
    /// Right-handed view matrix, in column-major order.
    pub view: [[f32; 4]; 4],
    /// wgpu projection with clip depth 0..1, in column-major order.
    pub projection: [[f32; 4]; 4],
    /// Overlay-toolkit projection with clip depth -1..1, in column-major order.
    /// Its screen x/y coordinates match `projection`.
    pub gizmo_projection: [[f32; 4]; 4],
}

/// Shared creator-facing explanation for an out-of-domain framing candidate.
pub const FIT_ERROR: &str = DEFAULT_VIEWPORT_WORDING.fit_error;

/// Paint a scene and return the viewport response and camera for a subsequent overlay.
/// Every selected stable ID receives the existing material highlight. Disable navigation
/// during an overlay gesture to freeze orbit, zoom and Fit; hosts suppress consumed picks.
/// Scene and mesh validity/ownership requirements match `viewport_with_assets`.
pub fn viewport_interactive(
    ui: &mut egui::Ui,
    scene: &Scene,
    selected: &[&str],
    meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
    navigation_enabled: bool,
) -> ViewportInteraction {
    let mut navigation = NavigationOptions {
        enabled: navigation_enabled,
        ..Default::default()
    };
    viewport_with_navigation(ui, scene, selected, meshes, &mut navigation)
}

/// Navigation-enabled variant retaining the same renderer/GPU ownership.
pub fn viewport_with_navigation(
    ui: &mut egui::Ui,
    scene: &Scene,
    selected: &[&str],
    meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
    navigation: &mut NavigationOptions,
) -> ViewportInteraction {
    viewport_with_materials(ui, scene, selected, meshes, &BTreeMap::new(), navigation)
}

/// Allocated viewport with no borrowed scene data. Hosts register overlay input
/// after allocation and before camera/picking, then finish the same viewport.
pub struct ViewportSurface {
    pub rect: egui::Rect,
    pub response: egui::Response,
    pub input_owned: bool,
    allow_solid_sdr: bool,
    preview_particles: Option<Arc<rot_scene::particles::ParticleFrame>>,
    /// What an edited scene's materials read; a frame carries its own.
    preview_shader_values: Option<Arc<rot_scene::shader_values::ShaderValues>>,
    preview_shape: Option<(String, String, f32)>,
    /// The selected sprite's previewed frame: its material ID and draw.
    preview_sprite: Option<(String, rot_scene::sprite::SpriteDraw)>,
    transform_camera: Option<rot_scene::component_scene::TransformCameraPose>,
    /// The Camera component a player view draws, for its Post-processing;
    /// the frame's active camera when unset.
    view_camera: Option<String>,
    camera_id: egui::Id,
    error_id: egui::Id,
    camera: Camera,
    preserved_camera: Camera,
    fitted: bool,
    selected_fit: bool,
    fit_error: Option<&'static str>,
    navigation_enabled: bool,
    overlay_layer: egui::LayerId,
    gizmo: Option<Gizmo>,
    stats_anchor: Option<egui::Pos2>,
}

pub fn viewport_with_materials(
    ui: &mut egui::Ui,
    scene: &Scene,
    selected: &[&str],
    meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
    textures: &BTreeMap<String, Arc<rot_assets::Texture>>,
    navigation: &mut NavigationOptions,
) -> ViewportInteraction {
    let surface = allocate_viewport(ui, scene, selected, navigation);
    render_viewport_with_materials(ui, scene, selected, meshes, textures, navigation, surface)
}

/// Allocate scene chrome and the actual interaction rectangle before overlay input.
pub fn allocate_viewport(
    ui: &mut egui::Ui,
    scene: &Scene,
    selected: &[&str],
    navigation: &mut NavigationOptions,
) -> ViewportSurface {
    allocate_viewport_with_menus(ui, scene, selected, navigation, None)
}

/// Optional editor commands and remappable shortcut hints for the viewport overlay.
pub struct ViewportMenus<'a> {
    pub shortcut: &'a dyn Fn(ViewportShortcut) -> String,
    pub extra: &'a mut dyn FnMut(&mut egui::Ui),
    pub diagnostics: &'a mut dyn FnMut(&mut egui::Ui),
    /// Commands at the end of View Presets, after Set Game Camera from View.
    pub view_commands: &'a mut dyn FnMut(&mut egui::Ui),
    pub projection_label: &'a str,
    pub cycle_shading_label: &'a str,
}

#[derive(Clone, Copy)]
pub enum ViewportShortcut {
    Projection,
    Preset(ViewPreset),
    Shading(ShadingMode),
    CycleShading,
    CaptureCamera,
}

pub fn allocate_viewport_with_menus(
    ui: &mut egui::Ui,
    scene: &Scene,
    selected: &[&str],
    navigation: &mut NavigationOptions,
    mut menus: Option<ViewportMenus<'_>>,
) -> ViewportSurface {
    let navigation_enabled = navigation.enabled && !navigation.player_view;
    let camera_id = ui.scope_id().with(("rot-3d-camera", &scene.id));
    let error_id = camera_id.with("fit-error");
    let stored_camera = ui
        .ctx()
        .data_mut(|data| data.get_temp::<Camera>(camera_id))
        .filter(|camera| camera.state().is_valid());
    let previous = navigation
        .camera
        .filter(|state| state.is_valid())
        .map(Camera::from_state)
        .or(stored_camera);
    let mut fitted = previous.is_none() && !navigation.player_view;
    let preserved_camera = previous.unwrap_or_default();
    let mut camera = preserved_camera;
    let mut selected_fit = false;
    let mut fit_error = ui
        .ctx()
        .data_mut(|data| data.get_temp::<Option<&'static str>>(error_id))
        .flatten();
    if std::mem::take(&mut navigation.clear_fit_error) {
        fit_error = None;
    }
    if navigation_enabled && navigation.reset {
        let default = Camera::default();
        camera.yaw = default.yaw;
        camera.pitch = default.pitch;
        camera.orthographic = default.orthographic;
        fitted = true;
    }
    if navigation_enabled && navigation.frame_selected && !selected.is_empty() {
        selected_fit = true;
        fitted = true;
    }
    if navigation_enabled && navigation.toggle_projection {
        camera.orthographic = !camera.orthographic;
    }
    if navigation_enabled {
        if let Some(preset) = navigation.view_preset.take() {
            camera.set_preset(preset);
        }
    }
    if !navigation.player_view {
        let flat_id = camera_id.with("flat-view");
        let was_flat = ui
            .ctx()
            .data_mut(|data| data.get_temp::<bool>(flat_id))
            .unwrap_or(false);
        if navigation.flat_view != was_flat {
            camera.set_preset(if navigation.flat_view {
                ViewPreset::Front
            } else {
                ViewPreset::Free
            });
            ui.ctx()
                .data_mut(|data| data.insert_temp(flat_id, navigation.flat_view));
        }
        camera.flat = navigation.flat_view;
    }
    navigation.toggle_projection = false;
    navigation.reset = false;
    navigation.frame_selected = false;
    let (rect, response) = ui.allocate_exact_size(
        ui.available_size().max(egui::vec2(1.0, 1.0)),
        // A surface, not a control: Tab skips it unless a game owns the keys.
        if navigation.focusable {
            egui::Sense::click_and_drag()
        } else {
            egui::Sense::CLICK | egui::Sense::DRAG
        },
    );
    // Draw viewport controls above the scene and below floating windows.
    let layer = ui.layer_id();
    let overlay_layer = egui::LayerId::new(layer.order, ui.scope_id().with("rot-viewport-overlay"));
    // Controls start at the visible top-left; the gizmo sits at the surface's
    // top-right corner.
    let visible = egui::Rect::from_min_max(navigation.overlay_origin.unwrap_or(rect.min), rect.max)
        .intersect(rect);
    let gizmo_shown = navigation.show_controls
        && !navigation.player_view
        && navigation_enabled
        && visible.width() >= 240.0
        && visible.height() >= 160.0;
    let mut gizmo = None;
    let mut stats_anchor = None;
    if navigation.player_view && navigation.show_controls {
        let mut origin = visible.min + egui::vec2(8.0, 8.0);
        if navigation.collider_overlay_available {
            ui.ctx().set_sublayer(layer, overlay_layer);
            let mut overlay = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt("play-scene-view-options")
                    .layer_id(overlay_layer)
                    .max_rect(egui::Rect::from_min_max(origin, visible.max)),
            );
            let menu = overlay.menu_button(navigation.wording.view_options, |ui| {
                ui.checkbox(&mut navigation.show_colliders, navigation.wording.colliders);
                if let Some(menus) = menus.as_mut() {
                    (menus.diagnostics)(ui);
                }
                ui.checkbox(&mut navigation.show_stats, navigation.wording.stats);
            });
            origin.y = menu.response.rect.bottom() + 4.0;
        }
        if navigation.show_stats {
            ui.ctx().set_sublayer(layer, overlay_layer);
            stats_anchor = Some(origin);
        }
    }
    // View options float in the viewport's top-left corner (UX-STANDARDS §3).
    // Drawn after the surface so they sit on top for input.
    if navigation.show_controls && !navigation.player_view {
        ui.ctx().set_sublayer(layer, overlay_layer);
        let origin = visible.min + egui::vec2(8.0, 8.0);
        let overlay_right = if gizmo_shown {
            (visible.right() - (2.0 * GIZMO_RADIUS + 36.0)).max(origin.x + 120.0)
        } else {
            rect.right() - 8.0
        };
        let area =
            egui::Rect::from_min_max(origin, egui::pos2(overlay_right, rect.max.y)).intersect(rect);
        let layer = overlay_layer;
        let mut overlay = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("rot-viewport-overlay")
                .layer_id(layer)
                .max_rect(area)
                .layout(egui::Layout::left_to_right(egui::Align::Min).with_main_wrap(true)),
        );
        overlay.set_clip_rect(area);
        let ui = &mut overlay;
        ui.spacing_mut().item_spacing.x = 4.0;
        let wording = navigation.wording;
        let shortcut_label = menus.as_ref().map(|menus| menus.shortcut);
        let shortcut = |command| shortcut_label.map_or_else(String::new, |label| label(command));
        let projection = if camera.orthographic {
            wording.orthographic
        } else {
            wording.perspective
        };
        let projection_hint = shortcut(ViewportShortcut::Projection);
        {
            let changed = if let Some(menus) = &menus {
                let menu = ui.menu_button(projection, |ui| {
                    if ui
                        .add_enabled(
                            navigation_enabled,
                            egui::Button::new(menus.projection_label)
                                .shortcut_text(projection_hint),
                        )
                        .clicked()
                    {
                        ui.close();
                        true
                    } else {
                        false
                    }
                });
                menu.response.on_hover_text(wording.projection_hint);
                menu.inner
            } else {
                Some(
                    ui.add_enabled(navigation_enabled, egui::Button::new(projection))
                        .on_hover_text(wording.projection_hint)
                        .clicked(),
                )
            };
            if changed == Some(true) {
                camera.orthographic = !camera.orthographic;
            }
            let presets_menu = ui.menu_button(wording.presets, |ui| {
                let presets = [
                    ViewPreset::Front,
                    ViewPreset::Back,
                    ViewPreset::Left,
                    ViewPreset::Right,
                    ViewPreset::Top,
                    ViewPreset::Bottom,
                    ViewPreset::Isometric,
                    ViewPreset::Free,
                ];
                for (label, preset) in wording.preset_labels.into_iter().zip(presets) {
                    if ui
                        .add_enabled(
                            navigation_enabled,
                            egui::Button::new(label)
                                .shortcut_text(shortcut(ViewportShortcut::Preset(preset))),
                        )
                        .clicked()
                    {
                        camera.set_preset(preset);
                        ui.close();
                    }
                }
                if navigation.collider_overlay_available {
                    ui.separator();
                    ui.checkbox(&mut navigation.show_colliders, wording.colliders);
                    if let Some(menus) = menus.as_mut() {
                        (menus.diagnostics)(ui);
                    }
                }
                ui.separator();
                if ui
                    .add_enabled(navigation_enabled, egui::Button::new(wording.reset))
                    .clicked()
                {
                    // Applied at the start of the next frame.
                    navigation.reset = true;
                    ui.ctx().request_repaint();
                    ui.close();
                }
                if let Some(label) = navigation.capture_camera_label {
                    ui.separator();
                    if ui
                        .add_enabled(navigation_enabled, egui::Button::new(label))
                        .clicked()
                    {
                        navigation.capture_camera_requested = true;
                        ui.close();
                    }
                }
                if let Some(menus) = menus.as_mut() {
                    (menus.view_commands)(ui);
                }
            });
            presets_menu.response.on_hover_text(wording.presets_hint);
            if ui
                .add_enabled(navigation_enabled, egui::Button::new(wording.fit))
                .on_hover_text(wording.fit_hint)
                .clicked()
            {
                selected_fit = false;
                fitted = true;
            }
            let current_shading = wording.shading_labels[navigation.shading_mode.id() as usize];
            ui.menu_button(current_shading, |ui| {
                let groups: [&[ShadingMode]; 3] = [
                    &[ShadingMode::Lit, ShadingMode::Unlit, ShadingMode::Wireframe],
                    &[
                        ShadingMode::Normals,
                        ShadingMode::Roughness,
                        ShadingMode::Metallic,
                        ShadingMode::Albedo,
                        ShadingMode::Ao,
                    ],
                    &[
                        ShadingMode::Depth,
                        ShadingMode::Clusters,
                        ShadingMode::Cascades,
                    ],
                ];
                for (gi, group) in groups.into_iter().enumerate() {
                    if gi > 0 {
                        ui.separator();
                    }
                    for &mode in group {
                        let label = wording.shading_labels[mode.id() as usize];
                        if ui
                            .add(
                                egui::Button::selectable(navigation.shading_mode == mode, label)
                                    .shortcut_text(shortcut(ViewportShortcut::Shading(mode))),
                            )
                            .clicked()
                        {
                            navigation.shading_mode = mode;
                            ui.close();
                        }
                    }
                }
                if let Some(menus) = &menus {
                    ui.separator();
                    if ui
                        .add(
                            egui::Button::new(menus.cycle_shading_label)
                                .shortcut_text(shortcut(ViewportShortcut::CycleShading)),
                        )
                        .clicked()
                    {
                        navigation.shading_mode = navigation.shading_mode.next();
                        ui.close();
                    }
                }
            })
            .response
            .on_hover_text(wording.shading_hint);
            if ui
                .add(
                    egui::Button::selectable(navigation.show_stats, wording.stats)
                        .frame_when_inactive(true),
                )
                .on_hover_text(wording.stats_hint)
                .clicked()
            {
                navigation.show_stats = !navigation.show_stats;
            }
            if ui
                .add_enabled(
                    navigation_enabled,
                    egui::Button::selectable(navigation.flat_view, wording.flat)
                        .frame_when_inactive(true),
                )
                .on_hover_text(wording.flat_hint)
                .clicked()
            {
                navigation.flat_view = !navigation.flat_view;
            }
            if let Some(menus) = &mut menus {
                (menus.extra)(ui);
            }
            stats_anchor = Some(egui::pos2(origin.x, ui.min_rect().bottom() + 6.0));
        }
    }
    // The orientation gizmo sits in the top-right corner. It lives on the
    // surface's own layer, so panels drawn over the surface also cover it.
    if gizmo_shown {
        let center = egui::pos2(
            visible.right() - 8.0 - GIZMO_RADIUS - 10.0,
            visible.top() + 8.0 + GIZMO_RADIUS + 10.0,
        );
        let hit = egui::Rect::from_center_size(
            center + egui::vec2(0.0, 8.0),
            egui::vec2(2.0 * GIZMO_RADIUS + 20.0, 2.0 * GIZMO_RADIUS + 36.0),
        );
        // Mouse-only, like the surface: not a Tab stop. View Presets is
        // the keyboard route to the same views.
        let response = ui
            .interact(
                hit,
                ui.scope_id().with("orientation-gizmo"),
                egui::Sense::CLICK,
            )
            .on_hover_text(navigation.wording.orientation_hint);
        let target = response
            .hover_pos()
            .and_then(|pointer| gizmo_target(camera, center, pointer));
        if response.clicked() {
            match target {
                Some(GizmoTarget::Axis(preset)) => camera.set_preset(preset),
                Some(GizmoTarget::Center) if ui.input(|i| i.modifiers.shift) => {
                    camera.set_preset(ViewPreset::Free);
                }
                Some(GizmoTarget::Center) => camera.orthographic = !camera.orthographic,
                None => {}
            }
        }
        gizmo = Some(Gizmo {
            center,
            hovered: target,
        });
    }
    ViewportSurface {
        rect,
        response,
        input_owned: false,
        allow_solid_sdr: false,
        preview_particles: None,
        preview_shader_values: None,
        preview_shape: None,
        preview_sprite: None,
        transform_camera: None,
        view_camera: None,
        camera_id,
        error_id,
        camera,
        preserved_camera,
        fitted,
        selected_fit,
        fit_error,
        navigation_enabled,
        overlay_layer,
        gizmo,
        stats_anchor,
    }
}

const GIZMO_RADIUS: f32 = 30.0;

/// The orientation gizmo for one frame: where it is and what the pointer is over.
#[derive(Clone, Copy, Debug)]
struct Gizmo {
    center: egui::Pos2,
    hovered: Option<GizmoTarget>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GizmoTarget {
    Axis(ViewPreset),
    Center,
}

/// The six axis ends of the orientation gizmo, back to front: preset, label,
/// screen position, depth toward the viewer, and whether it is a positive axis.
fn gizmo_axes(
    camera: Camera,
    center: egui::Pos2,
) -> [(ViewPreset, &'static str, egui::Pos2, f32, bool); 6] {
    let view = Mat4::look_to_rh(Vec3::ZERO, -camera.direction(), camera.up());
    let mut axes = [
        (ViewPreset::Right, "X", Vec3::X, true),
        (ViewPreset::Left, "", Vec3::NEG_X, false),
        (ViewPreset::Top, "Y", Vec3::Y, true),
        (ViewPreset::Bottom, "", Vec3::NEG_Y, false),
        (ViewPreset::Front, "Z", Vec3::Z, true),
        (ViewPreset::Back, "", Vec3::NEG_Z, false),
    ]
    .map(|(preset, label, axis, positive)| {
        let v = view.transform_vector3(axis);
        (
            preset,
            label,
            center + egui::vec2(v.x, -v.y) * GIZMO_RADIUS,
            v.z,
            positive,
        )
    });
    axes.sort_by(|a, b| a.3.total_cmp(&b.3));
    axes
}

fn gizmo_target(camera: Camera, center: egui::Pos2, pointer: egui::Pos2) -> Option<GizmoTarget> {
    // Front-most first; an axis pointing at the viewer sits on the center and
    // yields it to the projection toggle.
    let axis = gizmo_axes(camera, center)
        .into_iter()
        .rev()
        .filter(|(_, _, end, _, _)| end.distance(center) > GIZMO_RADIUS * 0.3)
        .find(|(_, _, end, _, _)| end.distance(pointer) <= 10.0)
        .map(|(preset, ..)| GizmoTarget::Axis(preset));
    axis.or_else(|| {
        let label = egui::Rect::from_center_size(
            center + egui::vec2(0.0, GIZMO_RADIUS + 16.0),
            egui::vec2(56.0, 16.0),
        );
        (pointer.distance(center) <= 9.0 || label.contains(pointer)).then_some(GizmoTarget::Center)
    })
}

fn axis_color(preset: ViewPreset) -> egui::Color32 {
    match preset {
        ViewPreset::Right | ViewPreset::Left => egui::Color32::from_rgb(222, 72, 60),
        ViewPreset::Top | ViewPreset::Bottom => egui::Color32::from_rgb(130, 200, 60),
        _ => egui::Color32::from_rgb(60, 130, 235),
    }
}

fn paint_gizmo(
    painter: &egui::Painter,
    visuals: &egui::Visuals,
    camera: Camera,
    gizmo: Gizmo,
    wording: &ViewportWording,
) {
    let center = gizmo.center;
    if gizmo.hovered.is_some() {
        painter.circle_filled(
            center,
            GIZMO_RADIUS + 12.0,
            visuals.extreme_bg_color.gamma_multiply(0.6),
        );
    }
    for (preset, label, end, _, positive) in gizmo_axes(camera, center) {
        let color = axis_color(preset);
        let hovered = gizmo.hovered == Some(GizmoTarget::Axis(preset));
        if positive {
            painter.line_segment([center, end], egui::Stroke::new(2.0, color));
            painter.circle_filled(end, 8.0, color);
            painter.text(
                end,
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::proportional(11.0),
                egui::Color32::from_gray(20),
            );
        } else {
            painter.circle(
                end,
                6.0,
                color.gamma_multiply(0.35),
                egui::Stroke::new(1.0, color),
            );
        }
        if hovered {
            painter.circle_stroke(
                end,
                if positive { 9.5 } else { 7.5 },
                egui::Stroke::new(1.5, egui::Color32::WHITE),
            );
        }
    }
    let center_hovered = gizmo.hovered == Some(GizmoTarget::Center);
    painter.circle_filled(
        center,
        if center_hovered { 6.0 } else { 4.5 },
        if center_hovered {
            egui::Color32::WHITE
        } else {
            egui::Color32::from_gray(190)
        },
    );
    let caption = if camera.orthographic {
        wording.orthographic_short
    } else {
        wording.perspective_short
    };
    let text_color = if center_hovered {
        visuals.strong_text_color()
    } else {
        visuals.text_color()
    };
    let galley =
        painter.layout_no_wrap(caption.into(), egui::FontId::proportional(12.0), text_color);
    let center = center + egui::vec2(0.0, GIZMO_RADIUS + 16.0);
    let plate = egui::Rect::from_center_size(center, galley.size() + egui::vec2(8.0, 2.0));
    painter.rect_filled(
        plate,
        visuals.widgets.inactive.corner_radius,
        visuals.panel_fill,
    );
    painter.galley(center - galley.size() * 0.5, galley, text_color);
}

/// Typical room for the renderer statistics at the default UI scale.
pub const STATS_OVERLAY_SIZE: egui::Vec2 = egui::vec2(170., 90.);

pub fn paint_viewport_stats(ui: &egui::Ui, anchor: egui::Pos2, navigation: &NavigationOptions) {
    let triangles = navigation.metrics.as_ref().map_or(0, |metrics| {
        metrics
            .lock()
            .expect("metrics lock")
            .color_submitted_indices
            / 3
    });
    paint_stats(ui.painter(), ui.visuals(), anchor, navigation, triangles);
}

/// Unity-style Stats: frame time and the FPS it allows, GPU scene time when
/// timestamps are available, draw calls and triangles.
fn paint_stats(
    painter: &egui::Painter,
    visuals: &egui::Visuals,
    anchor: egui::Pos2,
    navigation: &NavigationOptions,
    triangles: u64,
) {
    let (draw_calls, gpu_us) = navigation.metrics.as_ref().map_or((None, None), |metrics| {
        let metrics = metrics.lock().expect("metrics lock");
        (
            Some(metrics.draw_calls + metrics.shadow_draw_calls),
            metrics.last_gpu_scene_us,
        )
    });
    let dash = || "—".to_string();
    let frame_ms = navigation
        .frame_cpu_seconds
        .filter(|seconds| *seconds > 0.0)
        .map(|seconds| seconds * 1000.0);
    let wording = navigation.wording;
    let rows = [
        (
            wording.frame_time,
            frame_ms.map_or_else(dash, |ms| format!("{ms:.1} ms")),
        ),
        (
            wording.fps,
            frame_ms.map_or_else(dash, |ms| format!("{:.0}", 1000.0 / ms)),
        ),
        (
            wording.gpu,
            gpu_us.map_or_else(dash, |us| format!("{:.2} ms", us / 1000.0)),
        ),
        (
            wording.draw_calls,
            draw_calls.map_or_else(dash, |calls| calls.to_string()),
        ),
        (wording.triangles, format_count(triangles)),
    ];
    let font = egui::FontId::monospace(12.0);
    let network = navigation.network.iter().map(|row| (wording.network, row));
    let text: String = rows
        .iter()
        .map(|(label, value)| (*label, value))
        .chain(network)
        .map(|(label, value)| format!("{label:<11}{value:>9}"))
        .collect::<Vec<_>>()
        .join("\n");
    let galley = painter.layout_no_wrap(text, font, visuals.text_color());
    let frame = egui::Rect::from_min_size(anchor, galley.size() + egui::vec2(16.0, 12.0));
    painter.rect_filled(frame, 4.0, visuals.extreme_bg_color.gamma_multiply(0.85));
    painter.galley(anchor + egui::vec2(8.0, 6.0), galley, visuals.text_color());
}

fn format_count(count: u64) -> String {
    match count {
        0..1_000 => count.to_string(),
        1_000..1_000_000 => format!("{:.1}k", count as f64 / 1.0e3),
        _ => format!("{:.2}M", count as f64 / 1.0e6),
    }
}

/// Stable IDs of objects with any vertex (or their center) inside `selection`,
/// projected through the same matrices the frame was drawn with.
fn objects_in_rect(
    draw: DrawScene<'_>,
    meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
    view_projection: Mat4,
    rect: egui::Rect,
    selection: egui::Rect,
) -> Vec<String> {
    let inside = |matrix: Mat4, point: Vec3| {
        let clip = view_projection * matrix * point.extend(1.0);
        if clip.w <= 1.0e-6 {
            return false;
        }
        let ndc = clip.truncate() / clip.w;
        if !(0.0..=1.0).contains(&ndc.z) {
            return false;
        }
        selection.contains(egui::pos2(
            rect.left() + (ndc.x + 1.0) * 0.5 * rect.width(),
            rect.top() + (1.0 - ndc.y) * 0.5 * rect.height(),
        ))
    };
    const CUBE: [Vec3; 9] = [
        Vec3::ZERO,
        Vec3::new(-0.5, -0.5, -0.5),
        Vec3::new(0.5, -0.5, -0.5),
        Vec3::new(-0.5, 0.5, -0.5),
        Vec3::new(0.5, 0.5, -0.5),
        Vec3::new(-0.5, -0.5, 0.5),
        Vec3::new(0.5, -0.5, 0.5),
        Vec3::new(-0.5, 0.5, 0.5),
        Vec3::new(0.5, 0.5, 0.5),
    ];
    let mut mesh_bounds = mesh_lod::MeshBoundsCache::new();
    let mut selected_groups = BTreeSet::new();
    draw.instanced_objects()
        .filter(|(_, (object, _))| draw.unpickable.is_none_or(|ids| !ids.contains(&object.id)))
        .filter(|(index, (object, matrix))| {
            if *index >= draw.first_foliage() && selected_groups.contains(&object.id) {
                return false;
            }
            let matrix = *matrix;
            let (geometry, _) = draw.geometry_at(
                *index,
                object,
                matrix,
                meshes,
                view_projection,
                &mut mesh_bounds,
            );
            let selected = match geometry.mesh {
                Some(mesh) => {
                    let posed = draw.posed(*index, mesh);
                    inside(matrix, Vec3::ZERO)
                        || posed
                            .as_ref()
                            .unwrap_or(&mesh.vertices)
                            .iter()
                            .any(|vertex| inside(matrix, Vec3::from(vertex.position)))
                }
                None => CUBE.iter().any(|point| inside(matrix, *point)),
            };
            if selected && *index >= draw.first_foliage() {
                selected_groups.insert(object.id.clone());
            }
            selected
        })
        .map(|(_, (object, _))| object.id.clone())
        .collect()
}

impl ViewportSurface {
    /// Permit an egui fill for a geometry-free SDR scene while its renderer is
    /// deferred. The fill does not publish scene-callback capture evidence.
    pub fn allow_solid_sdr(&mut self) {
        self.allow_solid_sdr = true;
    }

    /// Apply the authored renderer visibility of the exact behavior frame being drawn.
    /// Place the optional Stats overlay below the host's viewport controls.
    pub fn set_stats_anchor(&mut self, anchor: egui::Pos2) {
        self.stats_anchor = Some(anchor);
    }

    /// Supply the selected system's transient Scene-view snapshot.
    pub fn set_preview_particles(
        &mut self,
        frame: Option<Arc<rot_scene::particles::ParticleFrame>>,
    ) {
        self.preview_particles = frame;
    }

    /// Draw one blend shape at a weight the scene does not hold yet: a Mesh
    /// Renderer's component ID, the shape and its weight. A slider held in
    /// the Inspector shows here before it is let go.
    pub fn set_preview_shape(&mut self, shape: Option<(String, String, f32)>) {
        self.preview_shape = shape;
    }

    /// Draw an edited scene's materials with the project's Shader Values. A
    /// draw frame carries its own and does not read these.
    pub fn set_preview_shader_values(
        &mut self,
        values: Option<Arc<rot_scene::shader_values::ShaderValues>>,
    ) {
        self.preview_shader_values = values;
    }

    /// Draw one sprite, by material ID, with a previewed frame instead of
    /// its authored one. The scene is not changed.
    pub fn set_preview_sprite(&mut self, sprite: Option<(String, rot_scene::sprite::SpriteDraw)>) {
        self.preview_sprite = sprite;
    }

    pub fn set_transform_camera(
        &mut self,
        camera: Option<rot_scene::component_scene::TransformCameraPose>,
    ) {
        self.transform_camera = camera;
    }

    /// The Camera component this player view draws, such as the camera
    /// Camera Preview shows, so its Post-processing applies.
    pub fn set_view_camera(&mut self, camera: Option<&str>) {
        self.view_camera = camera.map(str::to_owned);
    }
}

/// Finish an allocated viewport after the host has registered overlay ownership.
pub fn render_viewport_with_materials(
    ui: &mut egui::Ui,
    scene: &Scene,
    selected: &[&str],
    meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
    textures: &BTreeMap<String, Arc<rot_assets::Texture>>,
    navigation: &mut NavigationOptions,
    surface: ViewportSurface,
) -> ViewportInteraction {
    render_draw_scene(
        ui,
        DrawScene {
            transform_camera: surface.transform_camera,
            ..scene.into()
        },
        selected,
        meshes,
        textures,
        navigation,
        surface,
    )
}

/// Paint the exact prepared pose data from one committed runtime frame.
pub fn render_viewport_draw_frame(
    ui: &mut egui::Ui,
    frame: &rot_scene::SceneDrawFrame,
    selected: &[&str],
    meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
    textures: &BTreeMap<String, Arc<rot_assets::Texture>>,
    navigation: &mut NavigationOptions,
    surface: ViewportSurface,
) -> ViewportInteraction {
    render_viewport_draw_frame_to(
        ui,
        frame,
        selected,
        meshes,
        textures,
        navigation,
        surface,
        game_capture::DrawOutput::Window,
    )
}

#[allow(clippy::too_many_arguments)]
fn render_viewport_draw_frame_to(
    ui: &mut egui::Ui,
    frame: &rot_scene::SceneDrawFrame,
    selected: &[&str],
    meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
    textures: &BTreeMap<String, Arc<rot_assets::Texture>>,
    navigation: &mut NavigationOptions,
    surface: ViewportSurface,
    output: game_capture::DrawOutput<'_>,
) -> ViewportInteraction {
    render_draw_scene_to(
        ui,
        DrawScene::for_viewport(frame, &surface),
        selected,
        meshes,
        textures,
        navigation,
        surface,
        output,
    )
}

fn render_draw_scene(
    ui: &mut egui::Ui,
    draw: DrawScene<'_>,
    selected: &[&str],
    meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
    textures: &BTreeMap<String, Arc<rot_assets::Texture>>,
    navigation: &mut NavigationOptions,
    surface: ViewportSurface,
) -> ViewportInteraction {
    render_draw_scene_to(
        ui,
        draw,
        selected,
        meshes,
        textures,
        navigation,
        surface,
        game_capture::DrawOutput::Window,
    )
}

#[allow(clippy::too_many_arguments)]
fn render_draw_scene_to(
    ui: &mut egui::Ui,
    draw: DrawScene<'_>,
    selected: &[&str],
    meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
    textures: &BTreeMap<String, Arc<rot_assets::Texture>>,
    navigation: &mut NavigationOptions,
    surface: ViewportSurface,
    output: game_capture::DrawOutput<'_>,
) -> ViewportInteraction {
    let draw = DrawScene {
        lod_bias: navigation.quality.lod_bias.get(),
        // The Scene view draws every layer; its camera feeds still cull.
        hidden_layers: if navigation.player_view {
            draw.hidden_layers
        } else {
            0
        },
        ..draw
    };
    let scene = draw.scene;
    let mut player_content = None;
    let mut paint_bars = false;
    let player_view = if navigation.player_view {
        let aspect = surface.rect.aspect_ratio();
        let camera = if let Some(camera) = draw.transform_camera {
            let content = if let Some(authored_aspect) = camera.aspect_ratio {
                transform_camera_viewport(
                    surface.rect,
                    ui.ctx().pixels_per_point(),
                    authored_aspect,
                )
            } else {
                Some((surface.rect, false))
            };
            content
                .and_then(|(content, has_bars)| {
                    player_content = Some(content);
                    paint_bars = has_bars;
                    // Snap to Pixels: the grid of the pixels this content is
                    // drawn at, a fixed resolution's or the screen's.
                    let drawn = match navigation.fixed_resolution {
                        Some(size) => Some(fixed_draw_size(size, surface.rect, content)),
                        None => game_screen_pixels(content, ui.ctx().pixels_per_point()),
                    };
                    transform_camera_matrices(snapped_pose(&draw, camera, drawn), aspect)
                })
                .map(|matrices| (matrices, transform_camera_eye_mode(camera)))
        } else {
            let view = match draw.prepared {
                Some(prepared) => prepared.player_view(),
                None => scene.resolve_player_view().ok().flatten(),
            };
            view.and_then(|view| {
                player_matrices(view, aspect)
                    .map(|matrices| (matrices, player_view_camera(view).eye_mode()))
            })
        };
        match camera {
            Some(view) => Some(view),
            None => {
                let message = navigation.wording.camera_error;
                ui.colored_label(egui::Color32::RED, message);
                return ViewportInteraction {
                    receipt: FrameReceipt(Arc::new(FrameEvidence {
                        view_key: navigation.view_key,
                        ..Default::default()
                    })),
                    rect: surface.rect,
                    player_content: None,
                    response: surface.response,
                    picked: None,
                    fit_attempted: false,
                    fit_error: Some(message),
                    view: Mat4::IDENTITY.to_cols_array_2d(),
                    projection: Mat4::IDENTITY.to_cols_array_2d(),
                    gizmo_projection: Mat4::IDENTITY.to_cols_array_2d(),
                    box_selection: None,
                };
            }
        }
    } else {
        None
    };
    // Resolve once for this invocation. This private render input never enters
    // persistence/export: Scene remains the owner of authored local topology.
    let mut resolved_input;
    let mut expanded_selection = Vec::new();
    if !scene.hierarchy.is_empty() && !selected.is_empty() {
        // Selection strings belong to the original scene, not the temporary map.
        for id in scene
            .objects
            .iter()
            .map(|o| o.id.as_str())
            .chain(scene.lighting.lights().map(|(id, _)| id))
        {
            let mut current = id;
            loop {
                if selected.contains(&current) {
                    expanded_selection.push(id);
                    break;
                }
                let Some(parent) = scene.hierarchy.parents.get(current) else {
                    break;
                };
                current = parent;
            }
        }
    }
    let scene = if scene.hierarchy.is_empty() || draw.prepared.is_some() {
        scene
    } else {
        let poses = match scene.resolve_poses() {
            Ok(poses) => poses,
            Err(error) => {
                ui.colored_label(
                    egui::Color32::RED,
                    format!("Hierarchy render refused: {error}"),
                );
                let (view, projection, gizmo_projection) =
                    surface.camera.matrices(surface.rect.aspect_ratio());
                return ViewportInteraction {
                    receipt: FrameReceipt(Arc::new(FrameEvidence {
                        view_key: navigation.view_key,
                        ..Default::default()
                    })),
                    rect: surface.rect,
                    player_content: None,
                    response: surface.response,
                    picked: None,
                    fit_attempted: false,
                    fit_error: Some(navigation.wording.hierarchy_error),
                    view: view.to_cols_array_2d(),
                    projection: projection.to_cols_array_2d(),
                    gizmo_projection: gizmo_projection.to_cols_array_2d(),
                    box_selection: None,
                };
            }
        };
        resolved_input = scene.clone();
        for object in &mut resolved_input.objects {
            object.transform = poses.transforms[&object.id].clone();
        }
        if let rot_scene::Lighting::Authored { lights, .. } = &mut resolved_input.lighting {
            for (id, light) in lights {
                light.transform = poses.transforms[id].clone();
            }
        }
        &resolved_input
    };
    let draw = DrawScene { scene, ..draw };
    let selected = if expanded_selection.is_empty() {
        selected
    } else {
        expanded_selection.as_slice()
    };
    let ViewportSurface {
        rect,
        response,
        input_owned,
        allow_solid_sdr,
        camera_id,
        error_id,
        mut camera,
        preserved_camera,
        fitted,
        selected_fit,
        mut fit_error,
        navigation_enabled,
        overlay_layer,
        gizmo,
        stats_anchor,
        ..
    } = surface;
    if fitted {
        let include = |object: &Object| !selected_fit || selected.contains(&object.id.as_str());
        let fit = Camera::fit_objects_with_points(
            draw.ordinary_objects()
                .filter(|(object, _)| include(object)),
            draw.lod_fit_points(meshes, include)
                .chain(draw.foliage_fit_points(meshes, include)),
            meshes,
            draw.generated,
            rect.aspect_ratio(),
        );
        let candidate = fit
            .map(|fit| {
                let mut candidate = camera;
                candidate.frame(fit);
                candidate
            })
            .filter(|candidate| candidate.checked_matrices(rect.aspect_ratio()).is_some());
        if let Some(candidate) = candidate {
            camera = candidate;
            fit_error = None;
        } else {
            camera = preserved_camera;
            fit_error = Some(navigation.wording.fit_error);
        }
    }
    let accepted_camera = camera;
    let speed = navigation.movement_speed.clamp(0.05, 1000.0);
    // Unity's Scene view scheme: Alt+left-drag orbits, middle-drag pans,
    // right-drag looks around (orbits in an orthographic view), Alt+right-drag
    // and the wheel zoom, and the wheel changes fly speed while the right
    // button is held. Shift speeds up zoom and flight.
    let navigating = navigation_enabled && !input_owned;
    let (alt, shift, delta, flying) = ui.input(|i| {
        (
            i.modifiers.alt,
            i.modifiers.shift,
            i.pointer.delta(),
            i.pointer.button_down(egui::PointerButton::Secondary),
        )
    });
    let boost = if shift { 4.0 } else { 1.0 };
    if navigating {
        if response.dragged_by(egui::PointerButton::Middle) {
            camera.navigate(delta, true, 4.0, rect.height());
        } else if alt && response.dragged_by(egui::PointerButton::Primary) {
            camera.orbit(delta);
        } else if alt && response.dragged_by(egui::PointerButton::Secondary) {
            camera.zoom((delta.x + delta.y) * 0.005 * boost);
        } else if response.dragged_by(egui::PointerButton::Secondary) {
            if camera.orthographic {
                camera.orbit(delta);
            } else {
                camera.look(delta);
            }
        }
    }
    if navigating && (response.hovered() || response.dragged()) {
        // Unsmoothed, so a wheel turn that changed fly speed never spills
        // into a zoom after the right button is released.
        let scroll: f32 = ui.input(|input| {
            input
                .events
                .iter()
                .map(|event| match event {
                    egui::Event::MouseWheel { unit, delta, .. } => {
                        delta.y
                            * match unit {
                                egui::MouseWheelUnit::Point => 1.0,
                                egui::MouseWheelUnit::Line => 50.0,
                                egui::MouseWheelUnit::Page => rect.height(),
                            }
                    }
                    _ => 0.0,
                })
                .sum()
        });
        if scroll != 0.0 && flying {
            navigation.movement_speed = (speed * (scroll * 0.003).exp()).clamp(0.05, 1000.0);
        } else if scroll != 0.0 {
            camera.zoom(scroll * 0.002 * boost);
        }
        if navigation.keyboard_enabled && flying && ui.input(|i| i.focused) {
            let movement = ui.input(|i| {
                Vec3::new(
                    f32::from(u8::from(i.key_down(egui::Key::D)))
                        - f32::from(u8::from(i.key_down(egui::Key::A))),
                    f32::from(u8::from(i.key_down(egui::Key::E)))
                        - f32::from(u8::from(i.key_down(egui::Key::Q))),
                    f32::from(u8::from(i.key_down(egui::Key::S)))
                        - f32::from(u8::from(i.key_down(egui::Key::W))),
                )
            });
            if movement != Vec3::ZERO {
                let direction = camera.direction();
                let right = camera.up().cross(direction).normalize();
                let dt = ui.input(|i| i.stable_dt).min(0.05);
                camera.target +=
                    (right * movement.x + Vec3::Y * movement.y + direction * movement.z)
                        .normalize_or_zero()
                        * speed
                        * boost
                        * dt;
                ui.ctx().request_repaint();
            }
        }
    }
    camera.keep_flat();
    let ((view, projection, gizmo_projection), camera_eye_mode) = if let Some(camera) = player_view
    {
        fit_error = None;
        camera
    } else {
        let matrices = match camera.checked_matrices(rect.aspect_ratio()) {
            Some(matrices) => matrices,
            None => {
                camera = accepted_camera;
                camera.matrices(rect.aspect_ratio())
            }
        };
        navigation.camera = Some(camera.state());
        ui.ctx()
            .data_mut(|data| data.insert_temp(camera_id, camera));
        ui.ctx()
            .data_mut(|data| data.insert_temp(error_id, fit_error));
        (matrices, camera.eye_mode())
    };
    let view_projection = projection * view;
    let picked = if !navigation.player_view && !input_owned && response.clicked() {
        response.interact_pointer_pos().and_then(|p| {
            pick_seen(
                draw,
                meshes,
                Some(textures),
                view_projection,
                [
                    (p.x - rect.left()) / rect.width() * 2.0 - 1.0,
                    1.0 - (p.y - rect.top()) / rect.height() * 2.0,
                ],
            )
        })
    } else {
        None
    };
    // Box select: a plain left-drag that starts on the surface. It is dropped
    // as soon as a gizmo, panel or other overlay takes the pointer.
    let box_id = camera_id.with("box-select");
    let mut box_origin = ui.ctx().data(|data| data.get_temp::<egui::Pos2>(box_id));
    if response.drag_started_by(egui::PointerButton::Primary) && !alt {
        box_origin = ui.input(|i| i.pointer.press_origin());
    }
    if !navigating || navigation.player_view {
        box_origin = None;
    }
    let mut box_selection = None;
    if let Some(origin) = box_origin {
        let (current, held) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down()));
        let selection = egui::Rect::from_two_pos(origin, current.unwrap_or(origin));
        if held {
            let painter = ui.painter().with_clip_rect(rect);
            let accent = ui.visuals().selection.bg_fill;
            painter.rect(
                selection,
                0.0,
                accent.gamma_multiply(0.2),
                egui::Stroke::new(1.0, accent),
                egui::StrokeKind::Inside,
            );
        } else {
            box_selection = Some(objects_in_rect(
                draw,
                meshes,
                view_projection,
                rect,
                selection,
            ));
            box_origin = None;
        }
    }
    ui.ctx().data_mut(|data| match box_origin {
        Some(origin) => {
            data.insert_temp(box_id, origin);
        }
        None => data.remove::<egui::Pos2>(box_id),
    });
    let start = Instant::now();
    let (lighting, shadow, invalid_lighting) = pack_view_lighting(draw, textures);
    let shadow_enabled = shadow.is_some() || !lighting.local_shadow_casters.is_empty();
    // Volumes resolve for this view only; `draw` keeps the frame's own
    // settings so camera feeds resolve for their own cameras.
    let view_post = post_volumes::for_single_view(draw, navigation, view);
    let post = view_post.as_ref().or(draw.post_process);
    let view_screen_color = post_volumes::single_view_screen_color(draw, navigation, view);
    let world_ui = navigation.world_ui.clone();
    let atlases = navigation.atlases.clone();
    let draw = DrawScene {
        shader_time: material_shader::view_time(navigation.shader_time, draw.shader_time),
        motion_vectors: post_velocity::wanted(post, navigation),
        world_ui: world_ui.as_ref(),
        atlases: atlases.as_deref(),
        ..draw
    };
    let draw_rect = player_content.unwrap_or(rect);
    let draw = DrawScene {
        // Never fewer than are drawn: a fixed size may be larger than what
        // shows it, and a capture larger than both.
        pixels: {
            let shown = draw_rect.size() * ui.ctx().pixels_per_point();
            let fixed = navigation
                .fixed_resolution
                .map_or([0, 0], |size| fixed_draw_size(size, rect, draw_rect));
            [shown.x.max(fixed[0] as f32), shown.y.max(fixed[1] as f32)]
        },
        ..draw
    };
    let lod_memory = lod_memory::begin(
        ui.ctx(),
        navigation,
        &draw,
        view_projection,
        camera_eye_mode,
    );
    let remembering = DrawScene {
        lod_memory: lod_memory.as_ref(),
        ..draw
    };
    let PreparedDraws {
        groups,
        particles,
        culled_objects,
        triangles,
        debug_sources,
        baked_starts,
        velocity,
        shapes,
        lights_2d,
    } = if navigation.frame_debugger.is_some() {
        build_draw_groups_for_capture(
            &remembering,
            scene,
            meshes,
            textures,
            selected,
            navigation.selection_feedback,
            view_projection,
            camera_eye_mode,
            shadow_enabled,
        )
    } else {
        build_draw_groups::<false>(
            &remembering,
            scene,
            meshes,
            textures,
            selected,
            navigation.selection_feedback,
            view_projection,
            camera_eye_mode,
            shadow_enabled,
        )
    };
    if let Some(memory) = lod_memory {
        memory.finish();
    }
    if paint_bars {
        ui.painter().rect_filled(rect, 0., egui::Color32::BLACK);
    }
    let show_editor_grid = navigation.show_editor_grid && !navigation.player_view;
    let receipt = if allow_solid_sdr
        && output.is_window()
        && scene.objects.is_empty()
        && particles.is_none()
        && groups.is_empty()
        && draw.ui_world.is_none()
        && draw.debug_shapes.is_none()
        && scene.display.is_legacy()
        && scene.sky.is_none()
        && !show_editor_grid
        && navigation.shading_mode == ShadingMode::Lit
        && navigation.frame_debugger.is_none()
        && navigation.screen_color.is_none()
        && navigation.screen_colors.is_empty()
    {
        paint_solid_sdr(ui, draw_rect, scene.background);
        FrameReceipt(Arc::new(FrameEvidence {
            view_key: navigation.view_key,
            ..Default::default()
        }))
    } else {
        let debugger =
            navigation
                .frame_debugger
                .as_ref()
                .map(|request| frame_debugger::Invocation {
                    request: request.clone(),
                    frame: ui.ctx().cumulative_frame_nr(),
                    rect: draw_rect,
                    clip: ui.painter().clip_rect(),
                    sources: debug_sources,
                });
        let receipt = FrameReceipt(Arc::new(FrameEvidence {
            view_key: navigation.view_key,
            view_content_epoch: navigation.view_content_epoch,
            keep_still: navigation.keep_still,
            scene_callback_queued: true,
            picture: navigation.picture,
            profiler: navigation.profiler.clone(),
            debugger: debugger.map(Box::new),
            ..Default::default()
        }));
        let inv_camera = if view_projection.determinant().abs() > 1e-12 {
            view_projection.inverse().to_cols_array()
        } else {
            Mat4::IDENTITY.to_cols_array()
        };
        let mut groups = groups;
        for group in &mut groups {
            group.qualify_assets();
        }
        let render_context = output.render_context(ui.ctx());
        let producers = camera_texture::TexturePackets::build(
            draw,
            meshes,
            textures,
            navigation,
            render_context,
            groups
                .iter()
                .any(|group| group.binding.render_texture.is_some()),
        );
        // Material surface functions read the seconds of Play from the
        // ambient colour's spare lane, and the Shader Values from their own
        // rows. Scenes without one upload nothing new.
        let mut lighting = lighting;
        material_shader::set_view_values(&mut lighting, &groups, navigation, &draw);
        lighting.lights_2d = lights_2d.map(Arc::new);
        let callback = Arc::new(SceneCallback {
            receipt: receipt.clone(),
            groups,
            particles,
            skin_matrices: shape_gpu::matrices(draw.skin_matrices, &shapes),
            camera: view_projection.to_cols_array(),
            inv_camera,
            cluster_camera: ClusterCamera::from_matrices(view, projection),
            camera_view: view.to_cols_array(),
            camera_projection: projection.to_cols_array(),
            show_editor_grid,
            camera_eye_mode,
            display: scene.display,
            background: scene.background,
            sky: scene.sky,
            sky_image: resolve_sky_image(scene, textures),
            reflection_probes: local_reflections::Plan::new(draw.reflection_probes, textures),
            light_probes: light_probes::Plan::with_volumes(
                draw.light_probes,
                draw.light_probe_volumes,
                textures,
            ),
            baked_lighting: draw.baked_lighting(textures, baked_starts),
            fog: scene.fog,
            post_process: post.cloned().map(|mut post| {
                if !navigation.lens_effects {
                    post.depth_of_field.enabled = false;
                    post.auto_exposure.enabled = false;
                }
                post
            }),
            motion: draw.motion_frame(navigation),
            flares: flares::ViewFlares::new(
                &draw,
                textures,
                (view, projection),
                material_shader::view_time(navigation.shader_time, draw.shader_time),
                navigation.player_view,
            ),
            underwater: underwater::ViewWater::new(
                &draw,
                (view, projection),
                material_shader::view_time(navigation.shader_time, draw.shader_time),
            ),
            velocity,
            post_extras: post_extras::Input::new(
                post,
                textures,
                material_shader::view_time(navigation.shader_time, draw.shader_time),
            ),
            shading_mode: navigation.shading_mode,
            screen_color: view_screen_color,
            lighting,
            size: draw_rect.size(),
            cpu_us: start.elapsed().as_secs_f64() * 1.0e6,
            culled_objects,
            shadow,
            context: render_context.clone(),
            prepared: std::sync::atomic::AtomicBool::new(false),
            debug_lines: debug_lines::with_pieces(draw.debug_shapes),
            quality: navigation.drawn_quality(),
            fixed_size: navigation.fixed_resolution.map(|size| FixedSize {
                size: fixed_draw_size(size, rect, draw_rect),
                pixel_perfect: navigation.pixel_perfect,
            }),
            shadow_distance: scene.shadow_distance,
            wind: foliage_wind::uniform(
                draw.wind,
                material_shader::view_time(navigation.shader_time, draw.shader_time),
            ),
        });
        let callback = if let Some(producers) = producers {
            render_views::RegisteredCallback::TexturedScene(callback, Arc::new(producers))
        } else {
            render_views::RegisteredCallback::Scene(callback)
        };
        let window = output.is_window();
        output.submit(ui.painter(), draw_rect, callback);
        if let Some(shapes) = draw.debug_shapes.filter(|_| window) {
            debug_lines::paint_labels(ui.painter(), draw_rect, view_projection, shapes);
        }
        receipt
    };
    if invalid_lighting {
        ui.painter().text(
            rect.left_bottom() + egui::vec2(8.0, -8.0),
            egui::Align2::LEFT_BOTTOM,
            navigation.wording.light_error,
            egui::FontId::proportional(13.0),
            egui::Color32::YELLOW,
        );
    }
    if let Some(error) = fit_error {
        let painter = ui.painter().with_clip_rect(rect);
        let position = rect.left_top() + egui::vec2(8.0, 8.0);
        let galley = painter.layout(
            error.into(),
            egui::TextStyle::Body.resolve(ui.style()),
            ui.visuals().warn_fg_color,
            (rect.width() - 16.0).max(1.0),
        );
        painter.rect_filled(
            egui::Rect::from_min_size(
                position - egui::vec2(4.0, 4.0),
                galley.size() + egui::vec2(8.0, 8.0),
            ),
            4.0,
            ui.visuals().extreme_bg_color,
        );
        painter.galley(position, galley, ui.visuals().warn_fg_color);
    }
    if let Some(gizmo) = gizmo {
        paint_gizmo(
            &ui.painter().with_clip_rect(rect),
            ui.visuals(),
            camera,
            gizmo,
            navigation.wording,
        );
    }
    let painter = ui.ctx().layer_painter(overlay_layer).with_clip_rect(rect);
    if let (true, Some(anchor)) = (navigation.show_stats, stats_anchor) {
        ui.ctx().set_sublayer(ui.layer_id(), overlay_layer);
        paint_stats(&painter, ui.visuals(), anchor, navigation, triangles);
        // Live numbers at a few updates per second; nothing while closed.
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(250));
    }
    ViewportInteraction {
        receipt,
        rect,
        player_content,
        response,
        picked,
        box_selection,
        fit_attempted: fitted,
        fit_error,
        view: view.to_cols_array_2d(),
        projection: projection.to_cols_array_2d(),
        gizmo_projection: gizmo_projection.to_cols_array_2d(),
    }
}

fn pack_view_lighting(
    draw: DrawScene<'_>,
    textures: &BTreeMap<String, Arc<rot_assets::Texture>>,
) -> (PackedLighting, Option<rot_scene::SunShadow>, bool) {
    let scene = draw.scene;
    let (mut lighting, invalid_lighting) = match PackedLighting::try_pack(
        draw.prepared
            .map_or(&scene.lighting, rot_scene::HierarchyDraw::lighting),
    ) {
        Ok(packet) => (packet, false),
        Err(_) => (PackedLighting::authored_dark(), true),
    };
    lighting.shapes.cookies.resolve(textures);
    let shadow = if invalid_lighting {
        None
    } else {
        scene
            .lighting
            .lights()
            .find_map(|(_, light)| match &light.kind {
                rot_scene::LightKind::Directional { shadow } if light.enabled && shadow.enabled => {
                    Some(*shadow)
                }
                _ => None,
            })
    };
    (lighting, shadow, invalid_lighting)
}

/// One mesh a row draws: its level of detail, or one of the two it fades
/// between.
struct Drawn<'a> {
    mesh: Option<&'a Arc<rot_assets::Mesh>>,
    key: Option<&'a str>,
    primitive: Option<rot_scene::Primitive>,
    imported: bool,
    /// The renderer's own geometry, which a lighting bake covers.
    base_geometry: bool,
    /// The pixels it draws while it fades, and whether it is the level left.
    fade: Option<(lod_fade::Share, bool)>,
}

struct PreparedDraws {
    groups: Vec<DrawGroup>,
    particles: Option<ParticleDraws>,
    culled_objects: usize,
    triangles: u64,
    debug_sources: Option<Arc<[frame_debugger::InstanceSource]>>,
    /// Each instance's baked rows, in instance order, and the lightmaps
    /// they name; empty when the frame draws no bake.
    baked_starts: (Vec<static_light::Row>, static_light::Lightmaps),
    /// Each row's key and pose, when the view may draw motion vectors.
    velocity: Option<Arc<post_velocity::Rows>>,
    /// The rows of active blend shapes, which follow the joints.
    shapes: Vec<Mat4>,
    /// What lights the Lit draws; none without one.
    lights_2d: Option<lights_2d::ViewLights2d>,
}

/// The transparent draws that are not meshes, and their order among those
/// that are.
struct ParticleDraws {
    /// None when a view has Canvases in the world and no particles.
    snapshot: Option<Arc<rot_scene::particles::ParticleFrame>>,
    draws: Vec<particles::Draw>,
    world_ui: Option<world_ui::ViewDraws>,
    // Mesh draws are coalesced only when adjacent in this order.
    transparent: Vec<particles::TransparentDraw>,
}

#[cold]
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn build_draw_groups_for_capture(
    draw: &DrawScene<'_>,
    scene: &Scene,
    meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
    textures: &BTreeMap<String, Arc<rot_assets::Texture>>,
    selected: &[&str],
    selection_feedback: bool,
    view_projection: Mat4,
    camera_eye_mode: [f32; 4],
    shadow_enabled: bool,
) -> PreparedDraws {
    build_draw_groups::<true>(
        draw,
        scene,
        meshes,
        textures,
        selected,
        selection_feedback,
        view_projection,
        camera_eye_mode,
        shadow_enabled,
    )
}

#[allow(clippy::too_many_arguments)]
fn build_draw_groups<const CAPTURE: bool>(
    draw: &DrawScene<'_>,
    scene: &Scene,
    meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
    textures: &BTreeMap<String, Arc<rot_assets::Texture>>,
    selected: &[&str],
    selection_feedback: bool,
    view_projection: Mat4,
    camera_eye_mode: [f32; 4],
    shadow_enabled: bool,
) -> PreparedDraws {
    if draw.foliage.iter().any(|row| row.draw_distance.is_some()) {
        let mut view = foliage_cull::FoliageView::new(
            view_projection,
            camera_eye_mode,
            shadow_enabled,
            draw.lod_bias,
        );
        view.wind_strength = draw.wind.strength + foliage_wind::most_lean(draw.wind_zones);
        let selections = draw.foliage_selections(meshes, &view);
        build_draw_groups_for_rows::<CAPTURE>(
            draw,
            scene,
            meshes,
            textures,
            selected,
            selection_feedback,
            view_projection,
            camera_eye_mode,
            shadow_enabled,
            draw.instanced_objects_selected(&selections),
        )
    } else if draw.foliage.is_empty() {
        build_draw_groups_for_rows::<CAPTURE>(
            draw,
            scene,
            meshes,
            textures,
            selected,
            selection_feedback,
            view_projection,
            camera_eye_mode,
            shadow_enabled,
            draw.objects().enumerate(),
        )
    } else {
        build_draw_groups_for_rows::<CAPTURE>(
            draw,
            scene,
            meshes,
            textures,
            selected,
            selection_feedback,
            view_projection,
            camera_eye_mode,
            shadow_enabled,
            draw.instanced_objects(),
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn build_draw_groups_for_rows<'a, const CAPTURE: bool>(
    draw: &DrawScene<'a>,
    scene: &Scene,
    meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
    textures: &BTreeMap<String, Arc<rot_assets::Texture>>,
    selected: &[&str],
    selection_feedback: bool,
    view_projection: Mat4,
    camera_eye_mode: [f32; 4],
    shadow_enabled: bool,
    rows: impl Iterator<Item = (usize, (&'a Object, Mat4))>,
) -> PreparedDraws {
    if draw.lod_rows.is_some_and(|rows| !rows.is_empty()) {
        build_draw_groups_inner::<CAPTURE, true>(
            draw,
            scene,
            meshes,
            textures,
            selected,
            selection_feedback,
            view_projection,
            camera_eye_mode,
            shadow_enabled,
            rows,
        )
    } else {
        build_draw_groups_inner::<CAPTURE, false>(
            draw,
            scene,
            meshes,
            textures,
            selected,
            selection_feedback,
            view_projection,
            camera_eye_mode,
            shadow_enabled,
            rows,
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn build_draw_groups_inner<'a, const CAPTURE: bool, const HAS_LOD: bool>(
    draw: &DrawScene<'a>,
    scene: &Scene,
    meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
    textures: &BTreeMap<String, Arc<rot_assets::Texture>>,
    selected: &[&str],
    selection_feedback: bool,
    view_projection: Mat4,
    camera_eye_mode: [f32; 4],
    shadow_enabled: bool,
    rows: impl Iterator<Item = (usize, (&'a Object, Mat4))>,
) -> PreparedDraws {
    let frustum = frustum::Frustum::from_view_projection(view_projection);
    let occluder_view =
        (!CAPTURE && (cfg!(test) || occlusion::enabled_from_env())).then(|| view_projection.row(3));
    let mut mesh_bounds = mesh_lod::MeshBoundsCache::new();
    let mut lod_tracker = draw.lod_memory.map(lod_memory::View::tracker);
    type JointBoundsCache<'a> = BTreeMap<&'a str, Option<Vec<Option<(Vec3, Vec3)>>>>;
    let mut mesh_joint_bounds: JointBoundsCache<'_> = BTreeMap::new();
    let mut culled_objects = 0usize;
    // Wind Zones have rows before the shapes', in a view with plants to lean.
    let mut zones = match draw.foliage.iter().any(|row| row.wind_response > 0.0) {
        true => {
            foliage_wind::Zones::new(draw.wind_zones, draw.shader_time, draw.skin_matrices.len())
        }
        false => Default::default(),
    };
    let mut shape_rows = std::mem::take(&mut zones.rows);
    let first_foliage = draw.first_foliage();
    let terrain_view = (draw.pixels[0] > 0.0 && draw.pixels[1] > 0.0).then(|| {
        terrain_detail::DetailView::new(
            view_projection,
            camera_eye_mode,
            draw.pixels,
            draw.lod_bias,
        )
    });
    // Baked lighting draws only with its texture loaded.
    let baked_texels = draw.static_rows.and_then(|rows| {
        let texture = textures.get(rows.texture()?)?;
        let mip = texture.mips.first()?;
        (texture.format == rot_assets::TextureFormat::Rgba16Float)
            .then(|| u64::from(mip.width) * u64::from(mip.height))
    });
    let mut baked_starts = Vec::new();
    let mut lightmaps = static_light::Lightmaps::default();
    let draws_lightmaps = draw
        .static_rows
        .is_some_and(|rows| rows.layout() == lightmap_layout::LAYOUT_VERSION);
    // Before the groups, whose keys borrow the resolved sources.
    let resolved_materials =
        shader_variant::resolved_materials(&scene.materials, draw.shader_values);
    let mut grouped = BTreeMap::new();
    // Particles drawn as meshes have rows after the plan's.
    let plan_rows = draw.scene.objects.len();
    let particle_frame = draw.particles.map(Arc::as_ref);
    // Motion vectors key each row and, like capture, need the row each
    // instance came from.
    let mut velocity = draw.motion_vectors.then(|| {
        post_velocity::RowsBuilder::new(plan_rows + particle_meshes::rows(particle_frame))
    });
    let track = CAPTURE || velocity.is_some();
    // With no materials every binding is the same, single-sided and opaque.
    // Dropping those constant fields preserves the full key's sort order.
    // Capture still pairs the full keys with the recorded source indices.
    let no_materials = !track && scene.materials.is_empty();
    let mut unbound_groups = BTreeMap::new();
    // Both sides of the cross-fades, after every other opaque group so
    // those keep their order.
    let mut fading = BTreeMap::new();
    // Terrains drawn in chunks, each a group of its own.
    let mut terrains = BTreeMap::new();
    let mut source_groups = track.then(BTreeMap::new);
    let mut source_order = track.then(Vec::new);
    let mut blended = Vec::new();
    let mut triangles = 0u64;
    let eye_vec = Vec3::from_slice(&camera_eye_mode[..3]);
    let is_perspective = camera_eye_mode[3] > 0.5;
    let transparent_depth = |world_pos: Vec3| {
        if is_perspective {
            (world_pos - eye_vec).length_squared()
        } else {
            -world_pos.dot(eye_vec)
        }
    };
    let make_instance = |mut color: [f32; 4],
                         matrix: Mat4,
                         skin_range: (u32, u32),
                         material: Option<&rot_scene::OpaqueMaterial>,
                         binding: &BindingKey<&str>,
                         base_color: [f32; 4],
                         is_selected: bool| {
        let (matrix, normal) = instance_matrices(matrix);
        if is_selected {
            for channel in &mut color[..3] {
                *channel = (*channel * 0.65 + 0.35).min(1.0);
            }
        }
        let alpha_cutoff = match material.map(|m| m.alpha_mode) {
            Some(rot_scene::AlphaMode::Mask) => material.map_or(0.5, |m| m.alpha_cutoff),
            Some(rot_scene::AlphaMode::Blend) => -2.0,
            _ => -1.0,
        };
        let mut normal_rows = normal.to_cols_array_2d().map(|c| [c[0], c[1], c[2], 0.0]);
        normal_rows[0][3] = f32::from_bits(skin_range.0);
        normal_rows[1][3] = f32::from_bits(skin_range.1);
        normal_rows[2][3] = terrain_layers::flag(material);
        Instance {
            model: matrix.to_cols_array_2d(),
            normal: normal_rows,
            color,
            base_color,
            emission_color: material.map_or([0.0; 4], |material| {
                let intensity = material.emission_intensity;
                [
                    material.emission_color[0] * intensity,
                    material.emission_color[1] * intensity,
                    material.emission_color[2] * intensity,
                    f32::from(u8::from(
                        material.emissive_texture.is_some() && !binding.missing_emissive,
                    )),
                ]
            }),
            uv_transform: material.map_or([1.0, 1.0, 0.0, 0.0], |material| {
                let [x, y] = material.uv_tiling;
                let [u, v] = material.uv_offset;
                [x, y, u, v]
            }),
            pbr_params: material.map_or([0.0, 1.0, 1.0, 1.0], |material| {
                [
                    material.metallic,
                    material.normal_scale,
                    material.occlusion_strength,
                    material.opacity,
                ]
            }),
            pbr_maps: material.map_or([0.0, 0.0, 0.0, -1.0], |material| {
                [
                    f32::from(u8::from(
                        material.metallic_texture.is_some() && !binding.missing_metallic,
                    )),
                    // A terrain's normal stack is RGB, whatever its Normal map is.
                    match binding.normal.filter(|_| !binding.missing_normal) {
                        _ if binding.layer_normals.iter().any(Option::is_some) => 1.0,
                        Some(id)
                            if textures.get(id).is_some_and(|source| {
                                source.format == rot_assets::TextureFormat::Bc5Unorm
                            }) =>
                        {
                            2.0
                        }
                        Some(_) => 1.0,
                        None => 0.0,
                    },
                    f32::from(u8::from(
                        material.occlusion_texture.is_some() && !binding.missing_occlusion,
                    )),
                    alpha_cutoff,
                ]
            }),
            response: match material.map(|material| material.response) {
                Some(rot_scene::MaterialResponse::Dielectric { roughness }) => [
                    1.,
                    roughness,
                    f32::from(u8::from(
                        material.is_some_and(|m| m.roughness_texture.is_some()),
                    )),
                    f32::from(u8::from(selection_feedback && is_selected)),
                ],
                response => [
                    if matches!(
                        response,
                        Some(
                            rot_scene::MaterialResponse::Unlit | rot_scene::MaterialResponse::Lit2d
                        )
                    ) {
                        2.
                    } else {
                        0.
                    },
                    0.,
                    0.,
                    f32::from(u8::from(selection_feedback && is_selected)),
                ],
            },
        }
    };
    let make_group = |key: Option<&str>,
                      primitive: Option<rot_scene::Primitive>,
                      binding: BindingKey<&str>,
                      double_sided: bool,
                      alpha_mode: rot_scene::AlphaMode,
                      mesh: Option<&Arc<rot_assets::Mesh>>,
                      casts_shadows: bool| DrawGroup {
        casts_shadows,
        key: key.map(str::to_owned),
        double_sided,
        alpha_mode,
        primitive,
        texture: binding
            .texture
            .filter(|_| !binding.missing)
            .and_then(
                |id| match draw.atlases.and_then(|atlases| atlases.page(id)) {
                    Some(page) => Some(&page.texture),
                    None => textures.get(id),
                },
            )
            .cloned(),
        roughness: binding
            .roughness
            .and_then(|id| {
                (!binding.missing_roughness)
                    .then(|| textures.get(id))
                    .flatten()
            })
            .cloned(),
        metallic: binding
            .metallic
            .and_then(|id| {
                (!binding.missing_metallic)
                    .then(|| textures.get(id))
                    .flatten()
            })
            .cloned(),
        normal: binding
            .normal
            .and_then(|id| {
                (!binding.missing_normal)
                    .then(|| textures.get(id))
                    .flatten()
            })
            .cloned(),
        emissive: binding
            .emissive
            .and_then(|id| {
                (!binding.missing_emissive)
                    .then(|| textures.get(id))
                    .flatten()
            })
            .cloned(),
        occlusion: binding
            .occlusion
            .and_then(|id| {
                (!binding.missing_occlusion)
                    .then(|| textures.get(id))
                    .flatten()
            })
            .cloned(),
        layers: terrain_layers::sources(&binding, textures),
        layer_normals: terrain_layers::normal_sources(&binding, textures),
        binding: binding.into_owned(),
        mesh: mesh.cloned(),
        lod_bounds: None,
        occluder_hint: Default::default(),
        fade: Default::default(),
        terrain: None,
        instances: Vec::new(),
        range: 0..0,
        visible_range: 0..0,
    };
    for (order_idx, (object, matrix)) in rows {
        // Every ordinary row counts, drawn or not, so a row keeps its key
        // while another of its object's rows is hidden. Foliage plants
        // draw no motion vectors.
        let occurrence = velocity
            .as_mut()
            .filter(|_| order_idx < first_foliage)
            .map(|velocity| velocity.occurrence(&object.id));
        // Before the shadow check: a left-out object casts nothing here.
        if draw.skips(&object.id) {
            continue;
        }
        let cast = draw
            .shadow_rows
            .map_or(rot_scene::CastShadows::On, |rows| rows.row(order_idx));
        // Shadows Only casts without being drawn; the Scene view draws a
        // selected one as usual so it can be found and edited.
        let cast_only = cast == rot_scene::CastShadows::ShadowsOnly
            && !(selection_feedback && selected.contains(&object.id.as_str()));
        if cast_only && !shadow_enabled {
            continue;
        }
        let material = object.material.as_ref().and_then(|id| {
            resolved_materials
                .get(id.as_str())
                .or_else(|| scene.materials.get(id))
        });
        let alpha_mode = material.map_or(rot_scene::AlphaMode::Opaque, |m| m.alpha_mode);
        let mut remembered = false;
        // Blended draws cannot share pixels with a dither pattern.
        let mut fades_between = None;
        let mut leaving = None;
        let (mesh, key, primitive, imported, lod_bounds, base_geometry) = if HAS_LOD {
            let levels = lod_tracker
                .as_mut()
                .and_then(|tracker| Some((tracker, draw.lod_levels(order_idx)?)));
            let (geometry, bounds) = if let Some((tracker, lods)) = levels {
                let may_fade = lods.cross_fade && alpha_mode != rot_scene::AlphaMode::Blend;
                fades_between = may_fade.then_some(&lods.levels);
                let selected = mesh_lod::select_with(
                    object,
                    &lods.levels,
                    meshes,
                    view_projection * matrix,
                    draw.lod_bias,
                    &mut mesh_bounds,
                    |wanted| {
                        remembered = true;
                        let position = matrix.w_axis.truncate();
                        tracker.choose(&object.id, position, wanted, may_fade)
                    },
                );
                leaving = selected.leaving;
                (selected.geometry, selected.bounds)
            } else {
                draw.geometry_at(
                    order_idx,
                    object,
                    matrix,
                    meshes,
                    view_projection,
                    &mut mesh_bounds,
                )
            };
            (
                geometry.mesh,
                geometry.mesh.and(geometry.asset),
                geometry.primitive,
                geometry.asset.is_some(),
                bounds,
                geometry.is_base_of(object),
            )
        } else {
            let mesh = draw.mesh(object, meshes);
            let key = mesh.and(object.mesh.as_deref());
            let primitive = object.mesh.is_none().then_some(object.primitive).flatten();
            (mesh, key, primitive, object.mesh.is_some(), None, true)
        };
        let raw_skin = draw.skin_ranges.get(order_idx).copied().unwrap_or((0, 0));
        let skin_range = if raw_skin.1 > 0
            && mesh.is_some_and(|m| m.has_complete_skinning())
            && (raw_skin.0 as usize)
                .checked_add(raw_skin.1 as usize)
                .is_some_and(|end| end <= draw.skin_matrices.len())
        {
            raw_skin
        } else {
            (0, 0)
        };
        let weights = draw.shape_weights(order_idx);
        let shaped = shape_gpu::Active::new(mesh, weights);
        let shape_pad = shaped.as_ref().map_or(Vec3::ZERO, |shaped| shaped.pad());
        let bones = draw.skin_matrices.len();
        let shape_row = shaped.map(|shaped| shaped.push(bones, &mut shape_rows));
        let skinned_aabb = if skin_range.1 > 0 {
            if let (Some(id), Some(mesh)) = (key, mesh) {
                let jb = mesh_joint_bounds
                    .entry(id)
                    .or_insert_with(|| frustum::mesh_joint_bounds(mesh))
                    .as_deref();
                let end = skin_range.0 as usize + skin_range.1 as usize;
                jb.and_then(|jb| {
                    let padded = shape_row.map(|_| shape_gpu::pad_joints(jb, shape_pad));
                    let jb = padded.as_deref().unwrap_or(jb);
                    frustum::skinned_world_aabb(jb, &draw.skin_matrices[skin_range.0 as usize..end])
                })
            } else {
                None
            }
        } else {
            None
        };
        let mut occluder_extent = 0.;
        // A Foliage plant with a Wind Response: it sways in the vertex stage.
        let sway = order_idx
            .checked_sub(first_foliage)
            .and_then(|group| draw.foliage.get(group))
            .map(|row| row.wind_response)
            .filter(|response| *response > 0.0);
        let local_bounds =
            (skinned_aabb.is_none() && (frustum.is_some() || sway.is_some())).then(|| {
                let (center, extents) = match (lod_bounds, key, mesh, primitive) {
                    (Some([lo, hi]), _, _, _) => ((lo + hi) * 0.5, (hi - lo) * 0.5),
                    (_, Some(id), Some(mesh), _) => mesh_bounds
                        .entry(id)
                        .or_insert_with(|| frustum::mesh_local_bounds(mesh))
                        .unwrap_or(primitives::CUBE_BOUNDS),
                    (_, _, _, Some(primitive)) => primitives::builtin_bounds(primitive),
                    _ => primitives::CUBE_BOUNDS,
                };
                (center, extents + shape_pad)
            });
        // A material that moves vertices may take them up to
        // MAX_VERTEX_OFFSET outside the rest shape on each axis; water up
        // to its Wave Height.
        let vertex_pad = material.map_or(0.0, material_shader::vertex_reach);
        // Before culling, so an object that comes into view knows where
        // it was. Blended draws and moved vertices draw no vectors.
        if let (Some(velocity), Some(occurrence)) = (velocity.as_mut(), occurrence) {
            if alpha_mode != rot_scene::AlphaMode::Blend && vertex_pad == 0.0 {
                velocity.record(order_idx, &object.id, occurrence, matrix, skin_range);
                if let (Some(row), Some(mesh)) = (shape_row, mesh) {
                    velocity.record_shapes(row, mesh);
                }
            }
        }
        let visible = frustum.as_ref().is_none_or(|frustum| {
            let (world_center, world_extents) = match (skinned_aabb, local_bounds) {
                (Some((center, extents)), _) => (center, extents + Vec3::splat(vertex_pad)),
                (None, Some(local_bounds)) => {
                    let (center, mut extents) =
                        frustum::world_aabb(matrix, local_bounds.0, local_bounds.1);
                    if let Some(response) = sway {
                        let lean =
                            foliage_wind::reach(draw.wind, &zones, response, 2.0 * extents.y);
                        extents += Vec3::new(lean, 0.0, lean);
                    }
                    (center, extents + Vec3::splat(vertex_pad))
                }
                (None, None) => unreachable!("local bounds are found when culling"),
            };
            let visible = frustum.intersects_aabb(world_center, world_extents);
            if let Some(depth) = occluder_view.filter(|_| {
                visible && alpha_mode == rot_scene::AlphaMode::Opaque && vertex_pad == 0.0
            }) {
                let clip_w = depth.dot(world_center.extend(1.));
                if clip_w > 0. {
                    occluder_extent = world_extents.max_element() / clip_w;
                }
            }
            visible
        });
        if !visible {
            culled_objects += 1;
        }
        let visible = visible && !cast_only;
        if !visible {
            leaving = None;
            if let Some(tracker) = lod_tracker.as_mut().filter(|_| remembered) {
                tracker.unseen();
            }
        }
        if !visible
            && (!shadow_enabled || alpha_mode == rot_scene::AlphaMode::Blend || !cast.casts())
        {
            if let Some(tracker) = lod_tracker.as_mut().filter(|_| remembered) {
                tracker.forget();
            }
            continue;
        }
        let drawn = Drawn {
            mesh,
            key,
            primitive,
            imported,
            base_geometry,
            fade: leaving.map(|(_, arriving)| (arriving, false)),
        };
        let left = leaving.map(|(geometry, arriving)| Drawn {
            mesh: geometry.mesh,
            key: geometry.mesh.and(geometry.asset),
            primitive: geometry.primitive,
            imported: geometry.asset.is_some(),
            base_geometry: geometry.is_base_of(object),
            fade: Some((arriving.other(), true)),
        });
        // A terrain, unless its own LOD list, a Foliage group, baked light,
        // blending or a material that moves its vertices says how it is drawn.
        let mut terrain = match (&terrain_view, mesh) {
            (Some(view), Some(mesh))
                if imported
                    && order_idx < first_foliage
                    && draw.lod_levels(order_idx).is_none()
                    && !(baked_texels.is_some()
                        && (draw.static_rows.and_then(|rows| rows.row(order_idx)))
                            .is_some_and(|row| row.baked.is_some()))
                    && skin_range.1 == 0
                    && alpha_mode != rot_scene::AlphaMode::Blend
                    && vertex_pad == 0.0
                    && !material.is_some_and(|material| {
                        matches!(material.response, rot_scene::MaterialResponse::Lit2d)
                    }) =>
            {
                terrain_draw::TerrainDraw::new(mesh, matrix, view, frustum.as_ref(), visible)
            }
            _ => None,
        };
        for drawn in std::iter::once(drawn).chain(left) {
            let Drawn {
                mesh,
                key,
                primitive,
                imported,
                base_geometry,
                fade,
            } = drawn;
            if visible {
                triangles += match &terrain {
                    Some(terrain) => terrain.triangles_in_view(),
                    None => mesh.map_or(12, |mesh| mesh.indices.len() as u64 / 3),
                };
            }
            let baked = match (baked_texels, draw.static_rows) {
                (Some(texels), Some(rows)) if visible => baked_start(
                    rows.row(order_idx).and_then(|row| row.baked),
                    texels,
                    mesh,
                    imported,
                    base_geometry && skin_range.1 == 0,
                    material,
                    draws_lightmaps.then_some(&mut lightmaps),
                ),
                _ => static_light::Row::NONE,
            };
            let share = fade.map(|(share, _)| share);
            let is_leaving = fade.is_some_and(|(_, leaving)| leaving);
            // The level arrived at casts the pair's shadow.
            let casts = cast.casts() && !is_leaving;
            let mut binding = draw_material_binding(imported, mesh, material);
            let packed = draw.atlases.and_then(|atlases| {
                let id = binding.texture.filter(|_| !binding.missing)?;
                rot_scene::sprite::draws_picture(object.material.as_deref()?)
                    .then(|| atlases.get(id, textures.get(id)))
                    .flatten()
            });
            if let Some(packed) = packed {
                binding.texture = Some(&packed.page.id);
                binding.sampling = material_gpu::page_sampling(binding.sampling, &packed.page);
            }
            let double_sided = material.is_some_and(|material| material.double_sided);
            let mut base_color = object.color;
            if let Some(material) = material {
                for (channel, tint) in base_color[..3].iter_mut().zip(material.tint) {
                    *channel *= tint;
                }
            }
            let is_selected =
                visible && !selected.is_empty() && selected.contains(&object.id.as_str());
            base_color[3] = if is_selected { 0.35 } else { 0.0 };
            let mut instance = make_instance(
                object.color,
                matrix,
                skin_range,
                material,
                &binding,
                base_color,
                is_selected,
            );
            if let (Some(response), Some((center, extents))) = (sway, local_bounds) {
                instance.color = foliage_wind::tag(response, center.y - extents.y, &zones);
            }
            if let Some(share) = share {
                instance.normal[0][3] = share.lane();
            }
            // The level left behind has blocks of its own.
            let shape_row = if is_leaving {
                shape_gpu::Active::new(mesh, weights)
                    .map(|shaped| shaped.push(bones, &mut shape_rows))
            } else {
                shape_row
            };
            if let Some(row) = shape_row {
                shape_gpu::set_row(&mut instance, row);
            }
            if let Some(layers) = draw.object_layers {
                let flag = &mut instance.normal[2][3];
                *flag = light_layers::tag(*flag, layers.layer_of(&object.id));
            }
            let sprite = draw
                .sprites
                .and_then(|sprites| sprites.get(object.material.as_deref()?));
            if let Some(uv) = sprite.and_then(|sprite| sprite.uv_transform) {
                instance.uv_transform = uv;
            }
            if let Some(packed) = packed {
                instance.uv_transform = packed.compose(instance.uv_transform);
            }
            if alpha_mode == rot_scene::AlphaMode::Blend {
                // A sprite with a 2D rig sorts by its rectangle, as one
                // without does, however its bones bend it.
                let world_pos = (skinned_aabb.filter(|_| object.primitive.is_none()))
                    .map_or_else(|| matrix.w_axis.truncate(), |(c, _)| c);
                let depth = transparent_depth(world_pos);
                blended.push((
                    sprite.map_or(0, |sprite| sprite.sorting_order),
                    depth,
                    order_idx,
                    key,
                    primitive,
                    binding,
                    double_sided,
                    mesh,
                    instance,
                ));
            } else {
                let group_key = (key, primitive, binding, double_sided, alpha_mode, casts);
                if track {
                    let (visible_sources, hidden_sources): &mut (Vec<usize>, Vec<usize>) =
                        source_groups
                            .as_mut()
                            .expect("armed draw sources")
                            .entry((
                                fade.map(|_| is_leaving),
                                terrain.is_some().then_some(order_idx),
                                group_key,
                            ))
                            .or_default();
                    if visible {
                        visible_sources.push(order_idx);
                    } else {
                        hidden_sources.push(order_idx);
                    }
                }
                let create = || {
                    (
                        make_group(
                            key,
                            primitive,
                            binding,
                            double_sided,
                            alpha_mode,
                            mesh,
                            casts,
                        ),
                        Vec::new(),
                        Vec::new(),
                    )
                };
                let entry = if let (Some(_), Some(memory)) = (share, draw.lod_memory) {
                    let entry = fading.entry((is_leaving, group_key)).or_insert_with(create);
                    entry.0.fade = if is_leaving {
                        lod_fade::GroupFade::Leaving(memory.refusal.clone())
                    } else {
                        lod_fade::GroupFade::Arriving(memory.refusal.clone())
                    };
                    entry
                } else if let Some(terrain) = terrain.take() {
                    let entry = terrains
                        .entry((order_idx, group_key))
                        .or_insert_with(create);
                    entry.0.terrain = Some(terrain);
                    entry
                } else if no_materials {
                    unbound_groups
                        .entry((key, primitive, casts))
                        .or_insert_with(create)
                } else {
                    grouped.entry(group_key).or_insert_with(create)
                };
                if HAS_LOD {
                    if let Some(levels) = fades_between
                        .filter(|_| visible && draw.lod_memory.is_some_and(lod_memory::View::fades))
                    {
                        let base = mesh_lod::EffectiveGeometry::base(object, meshes);
                        entry.0.fade.expect(base, levels, meshes);
                    }
                    if let Some([lo, hi]) = lod_bounds {
                        entry.0.lod_bounds =
                            Some(entry.0.lod_bounds.map_or([lo, hi], |[old_lo, old_hi]| {
                                [old_lo.min(lo), old_hi.max(hi)]
                            }));
                    }
                }
                if visible {
                    if !is_selected && share.is_none() {
                        entry
                            .0
                            .occluder_hint
                            .consider(occluder_extent, entry.0.instances.len());
                    }
                    entry.0.instances.push(instance);
                    if baked_texels.is_some() {
                        entry.2.push(baked);
                    }
                } else {
                    entry.1.push(instance);
                }
            }
        }
    }
    // Particles drawn as meshes: the same groups, batched by system.
    let skips = |owner: &str| draw.skips(owner);
    for (system, particles, first_row) in particle_meshes::systems(particle_frame, plan_rows, skips)
    {
        let look = &*system.draw;
        let mesh = look.mesh.as_deref().and_then(|id| meshes.get(id));
        let key = mesh.and(look.mesh.as_deref());
        let imported = look.mesh.is_some();
        let material = look.material.as_ref().and_then(|id| {
            resolved_materials
                .get(id.as_str())
                .or_else(|| scene.materials.get(id))
        });
        let alpha_mode = material.map_or(rot_scene::AlphaMode::Opaque, |m| m.alpha_mode);
        let blend = alpha_mode == rot_scene::AlphaMode::Blend;
        let casts = look.cast_shadows && !blend;
        let double_sided = material.is_some_and(|material| material.double_sided);
        let binding = draw_material_binding(imported, mesh, material);
        let [r, g, b] = material.map_or([1.0; 3], |material| material.tint);
        let mut like = make_instance(
            [1.0; 4],
            Mat4::IDENTITY,
            (0, 0),
            material,
            &binding,
            [r, g, b, 0.0],
            false,
        );
        if let (Some(layers), Some(owner)) = (draw.object_layers, system.owner_id.as_deref()) {
            let flag = &mut like.normal[2][3];
            *flag = light_layers::tag(*flag, layers.layer_of(owner));
        }
        let bounds = match (key, mesh, look.primitive) {
            (Some(id), Some(mesh), _) => mesh_bounds
                .entry(id)
                .or_insert_with(|| frustum::mesh_local_bounds(mesh))
                .unwrap_or(primitives::CUBE_BOUNDS),
            (_, _, Some(primitive)) => primitives::builtin_bounds(primitive),
            _ => primitives::CUBE_BOUNDS,
        };
        let vertex_pad = material.map_or(0.0, material_shader::vertex_reach);
        let velocity_key = particle_meshes::key(system);
        let mut batch = particle_meshes::Batch::default();
        for (index, particle) in particles.iter().enumerate() {
            let row = first_row + index;
            let model = particle_meshes::matrix(particle);
            if let Some(velocity) = velocity.as_mut().filter(|_| !blend && vertex_pad == 0.0) {
                velocity.record_hashed(row, velocity_key, particle.id, model, (0, 0));
            }
            let visible = particle_meshes::in_view(frustum.as_ref(), model, bounds, vertex_pad);
            if visible {
                triangles += mesh.map_or(12, |mesh| mesh.indices.len() as u64 / 3);
            } else {
                culled_objects += 1;
                if !shadow_enabled || !casts {
                    continue;
                }
            }
            let instance = particle_meshes::instance(&like, particle, model);
            if blend {
                blended.push((
                    0,
                    transparent_depth(Vec3::from_array(particle.position)),
                    row,
                    key,
                    look.primitive,
                    binding,
                    double_sided,
                    mesh,
                    instance,
                ));
            } else if visible {
                batch.visible.push(instance);
                if track {
                    batch.visible_rows.push(row);
                }
            } else {
                batch.hidden.push(instance);
                if track {
                    batch.hidden_rows.push(row);
                }
            }
        }
        if batch.is_empty() {
            continue;
        }
        let group_key = (
            key,
            look.primitive,
            binding,
            double_sided,
            alpha_mode,
            casts,
        );
        if track {
            let (visible, hidden) = source_groups
                .as_mut()
                .expect("armed draw sources")
                .entry((None, None, group_key))
                .or_default();
            visible.append(&mut batch.visible_rows);
            hidden.append(&mut batch.hidden_rows);
        }
        let create = || {
            (
                make_group(
                    key,
                    look.primitive,
                    binding,
                    double_sided,
                    alpha_mode,
                    mesh,
                    casts,
                ),
                Vec::new(),
                Vec::new(),
            )
        };
        let entry = if no_materials {
            unbound_groups
                .entry((key, look.primitive, casts))
                .or_insert_with(create)
        } else {
            grouped.entry(group_key).or_insert_with(create)
        };
        if baked_texels.is_some() {
            entry.2.resize(
                entry.0.instances.len() + batch.visible.len(),
                static_light::Row::NONE,
            );
        }
        entry.0.instances.append(&mut batch.visible);
        entry.1.append(&mut batch.hidden);
    }
    let mut offset = 0;
    let mut finish_group =
        |(mut group, shadow_only, baked): (DrawGroup, Vec<Instance>, Vec<static_light::Row>)| {
            let visible_len = group.instances.len() as u32;
            if baked_texels.is_some() {
                baked_starts.extend(baked);
                baked_starts.resize(
                    baked_starts.len() + shadow_only.len(),
                    static_light::Row::NONE,
                );
            }
            group.instances.extend(shadow_only);
            group.visible_range = offset..offset + visible_len;
            group.range = offset..offset + group.instances.len() as u32;
            offset = group.range.end;
            group
        };
    let mut groups: Vec<DrawGroup> = if track {
        let sources = source_groups.as_mut().expect("armed draw sources");
        let order = source_order.as_mut().expect("armed draw order");
        grouped
            .into_iter()
            .map(|(key, group)| ((None, None, key), group))
            .chain(
                fading
                    .into_iter()
                    .map(|((leaving, key), group)| ((Some(leaving), None, key), group)),
            )
            .chain(
                terrains
                    .into_iter()
                    .map(|((row, key), group)| ((None, Some(row), key), group)),
            )
            .map(|(key, group)| {
                let (visible, shadow) = sources.remove(&key).expect("sources for each group");
                order.extend(visible);
                order.extend(shadow);
                finish_group(group)
            })
            .collect()
    } else if no_materials {
        unbound_groups
            .into_values()
            .chain(fading.into_values())
            .chain(terrains.into_values())
            .map(finish_group)
            .collect()
    } else {
        grouped
            .into_values()
            .chain(fading.into_values())
            .chain(terrains.into_values())
            .map(finish_group)
            .collect()
    };
    use particles::TransparentDraw;
    let particle_draws = particles::draws(
        draw.particles.map(Arc::as_ref),
        textures,
        |owner| draw.skips(owner),
        transparent_depth,
    );
    let world_ui = world_ui::draws(
        draw.ui_world,
        draw.world_ui,
        view_projection,
        camera_eye_mode,
        |owner| draw.skips(owner),
        transparent_depth,
    );
    // Particles sort by depth among draws of Sorting Order 0; a Canvas in
    // the world sorts by its Sort Order, as a sprite does.
    let mut others: Vec<_> = (particle_draws.iter().enumerate())
        .map(|(index, draw)| (0, draw.depth, TransparentDraw::Particles(index)))
        .collect();
    if let Some(world_ui) = &world_ui {
        others.extend(
            (world_ui.draws.iter().enumerate()).map(|(index, draw)| {
                (draw.sort_order, draw.depth, TransparentDraw::WorldUi(index))
            }),
        );
        others.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.total_cmp(&a.1)));
    }
    let has_others = !others.is_empty();
    let mut transparent = Vec::new();
    let mut others = others.into_iter().peekable();
    let lights_2d = lights_2d::Lanes::plan(
        draw,
        view_projection,
        (blended.iter())
            .filter(|(.., binding, _, _, _)| binding.lit_2d)
            .map(|(order, ..)| *order),
    );
    if !blended.is_empty() {
        // Sorting Order first, so a higher order draws later and on top;
        // then farther before nearer; then plan order.
        blended.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| b.1.total_cmp(&a.1))
                .then_with(|| a.2.cmp(&b.2))
        });
        for (
            sorting_order,
            depth,
            order_idx,
            key,
            primitive,
            binding,
            double_sided,
            mesh,
            mut instance,
        ) in blended
        {
            if let Some(lights) = lights_2d.as_ref().filter(|_| binding.lit_2d) {
                // A sprite has no emission; `lit_sprites.wgsl` reads its light
                // there, so draws with different lights still share a batch.
                instance.emission_color = lights.lane(sorting_order);
            }
            if track {
                source_order
                    .as_mut()
                    .expect("armed draw order")
                    .push(order_idx);
            }
            // Mesh Hierarchy order and particle snapshot order both remain stable at ties.
            while let Some((_, _, other)) = others.next_if(|(order, other_depth, _)| {
                sorting_order > *order
                    || (sorting_order == *order && other_depth.total_cmp(&depth).is_gt())
            }) {
                transparent.push(other);
            }
            let same_last = matches!(transparent.last(), None | Some(TransparentDraw::Mesh(_)))
                && groups.last().is_some_and(|last| {
                    last.alpha_mode == rot_scene::AlphaMode::Blend
                        && last.key.as_deref() == key
                        && last.primitive == primitive
                        && last.double_sided == double_sided
                        && last.binding.as_borrowed() == binding
                });
            if baked_texels.is_some() {
                baked_starts.push(static_light::Row::NONE);
            }
            if same_last {
                let last = groups.last_mut().expect("checked");
                last.instances.push(instance);
                last.range.end += 1;
                last.visible_range.end += 1;
                offset += 1;
            } else {
                let mut group = make_group(
                    key,
                    primitive,
                    binding,
                    double_sided,
                    rot_scene::AlphaMode::Blend,
                    mesh,
                    false,
                );
                group.instances.push(instance);
                group.range = offset..offset + 1;
                group.visible_range = group.range.clone();
                offset += 1;
                if has_others {
                    transparent.push(TransparentDraw::Mesh(groups.len()));
                }
                groups.push(group);
            }
        }
    }
    transparent.extend(others.map(|(_, _, other)| other));
    triangles += particle_draws
        .iter()
        .map(particles::Draw::triangles)
        .sum::<u64>()
        + world_ui.as_ref().map_or(0, |ui| 2 * ui.draws.len() as u64);
    let particles = has_others.then(|| ParticleDraws {
        snapshot: draw
            .particles
            .filter(|_| !particle_draws.is_empty())
            .cloned(),
        draws: particle_draws,
        world_ui,
        transparent,
    });
    let velocity = velocity.map(|velocity| {
        let order = source_order.as_deref().expect("armed draw order");
        Arc::new(velocity.finish(order, draw.skin_matrices, &shape_rows))
    });
    let debug_sources = if CAPTURE {
        let order = source_order.expect("armed draw order");
        let objects = &draw.scene.objects;
        let mut intern = BTreeMap::<&str, Arc<str>>::new();
        let mut used = 0usize;
        let mut sources = Vec::new();
        for index in order {
            let (owner, material) = match objects.get(index) {
                Some(object) => (object.id.as_str(), object.material.as_deref()),
                None => particle_meshes::owner(particle_frame, index - plan_rows).map_or(
                    ("", None),
                    |system| {
                        let owner = system.owner_id.as_deref().unwrap_or_default();
                        (owner, system.draw.material.as_deref())
                    },
                ),
            };
            used = used.saturating_add(
                std::mem::size_of::<frame_debugger::InstanceSource>()
                    + owner.len()
                    + material.map_or(0, str::len),
            );
            if used > 4 * 1024 * 1024 {
                break;
            }
            sources.push(frame_debugger::InstanceSource {
                object: intern.entry(owner).or_insert_with(|| owner.into()).clone(),
                material: material.map(|id| intern.entry(id).or_insert_with(|| id.into()).clone()),
            });
        }
        Some(Arc::from(sources))
    } else {
        None
    };
    PreparedDraws {
        groups,
        particles,
        culled_objects,
        triangles,
        debug_sources,
        baked_starts: (baked_starts, lightmaps),
        velocity,
        shapes: shape_rows,
        lights_2d: lights_2d.map(|lanes| lanes.lights),
    }
}

/// The first texel of a drawn instance's baked light, or none, and its
/// lightmap when `lightmaps` is given. Only LOD 0 of a static, unskinned,
/// opaque metallic-roughness renderer bakes, and only while its vertex count
/// matches the bake's entry.
fn baked_start(
    span: Option<rot_scene::BakedSpan>,
    texels: u64,
    mesh: Option<&Arc<rot_assets::Mesh>>,
    imported: bool,
    base_geometry: bool,
    material: Option<&rot_scene::OpaqueMaterial>,
    lightmaps: Option<&mut static_light::Lightmaps>,
) -> static_light::Row {
    let Some(span) = span else {
        return static_light::Row::NONE;
    };
    let lit = material.is_some_and(|material| {
        matches!(
            material.response,
            rot_scene::MaterialResponse::Dielectric { .. }
        ) && material.alpha_mode != rot_scene::AlphaMode::Blend
            && material.terrain_layers.is_empty()
    });
    // A missing imported mesh draws as the cube and was never baked.
    let (vertices, mesh) = match mesh {
        Some(mesh) => (
            mesh.vertices.len(),
            static_light::MeshRef::Shared(Arc::clone(mesh)),
        ),
        None if !imported => (builtin_cube().vertices.len(), static_light::MeshRef::Cube),
        None => return static_light::Row::NONE,
    };
    if !lit
        || !base_geometry
        || vertices != span.vertices as usize
        || u64::from(span.offset) + u64::from(span.vertices) > texels
    {
        return static_light::Row::NONE;
    }
    let map = match (span.lightmap, lightmaps) {
        (Some(entry), Some(lightmaps))
            if u64::from(entry.offset) + u64::from(entry.width) * u64::from(entry.height)
                <= texels =>
        {
            lightmaps.add(mesh, entry)
        }
        _ => static_light::NONE,
    };
    static_light::Row {
        start: span.offset,
        map,
    }
}

// Built-in primitives resolve to shared engine geometry. The cube stays None so
// it keeps exact slab picking and box Fit bounds; a missing asset falls back to it.
fn object_mesh<'a>(
    object: &Object,
    meshes: &'a BTreeMap<String, Arc<rot_assets::Mesh>>,
) -> Option<&'a Arc<rot_assets::Mesh>> {
    match (&object.mesh, object.primitive) {
        // Only a sprite with a 2D rig has both: it is the Plane until the
        // rig's mesh is there.
        (Some(id), Some(primitive)) => meshes.get(id).or_else(|| Some(builtin_mesh(primitive))),
        (Some(id), None) => meshes.get(id),
        (None, Some(primitive)) => Some(builtin_mesh(primitive)),
        (None, None) => None,
    }
}

// The default Cube uses its own GPU mesh. A missing imported mesh uses that
// same geometry as a fallback, but must keep its missing-UV diagnostics.
fn draw_mesh_has_complete_uvs(imported: bool, mesh: Option<&Arc<rot_assets::Mesh>>) -> bool {
    mesh.map_or(!imported, |mesh| mesh.has_complete_uvs())
}

fn draw_mesh_has_complete_tangents(imported: bool, mesh: Option<&Arc<rot_assets::Mesh>>) -> bool {
    mesh.map_or(!imported, |mesh| mesh.has_complete_tangents())
}

fn draw_material_binding<'a>(
    imported: bool,
    mesh: Option<&Arc<rot_assets::Mesh>>,
    material: Option<&'a rot_scene::OpaqueMaterial>,
) -> BindingKey<&'a str> {
    let Some(material) = material else {
        return BindingKey {
            sampling: 1,
            ..Default::default()
        };
    };
    let has_uvs = material.has_any_texture() && draw_mesh_has_complete_uvs(imported, mesh);
    let complete_tangents = draw_mesh_has_complete_tangents(imported, mesh);
    let has_tangents = material.normal_texture.is_some() && complete_tangents;
    let layer_normals = terrain_layers::normal_ids(material, has_uvs && complete_tangents);
    BindingKey {
        texture: material.base_color_texture.as_deref(),
        render_texture: material
            .base_color_render_texture
            .as_ref()
            .map(|name| material_gpu::RenderTargetId(name.0.as_str())),
        roughness: material.roughness_texture.as_deref(),
        metallic: material.metallic_texture.as_deref(),
        normal: material.normal_texture.as_deref(),
        emissive: material.emissive_texture.as_deref(),
        occlusion: material.occlusion_texture.as_deref(),
        layers: terrain_layers::ids(material, has_uvs),
        layer_normals,
        surface: material.surface_shader.as_deref(),
        parameters: terrain_layers::binding_parameters(material, &layer_normals),
        missing_roughness: material.roughness_texture.is_some() && !has_uvs,
        missing_metallic: material.metallic_texture.is_some() && !has_uvs,
        missing_normal: material.normal_texture.is_some() && (!has_uvs || !has_tangents),
        missing_emissive: material.emissive_texture.is_some() && !has_uvs,
        missing_occlusion: material.occlusion_texture.is_some() && !has_uvs,
        missing: (material.base_color_texture.is_some()
            || material.base_color_render_texture.is_some())
            && !has_uvs,
        sampling: u8::from(material.filter == rot_scene::TextureFilter::Linear)
            | (u8::from(material.address == rot_scene::TextureAddress::Clamp) << 1),
        lit_2d: material.response == rot_scene::MaterialResponse::Lit2d,
    }
}

/// Whether the object's authored geometry has complete texture coordinates.
pub fn object_has_complete_uvs(
    object: &Object,
    meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
) -> bool {
    draw_mesh_has_complete_uvs(object.mesh.is_some(), object_mesh(object, meshes))
}

/// Restricted frontends reuse the renderer's exact projection, hierarchy and
/// triangle/slab picker, never a browser-owned geometric approximation.
pub fn pick_at(
    scene: &Scene,
    meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
    state: CameraState,
    rect: egui::Rect,
    position: egui::Pos2,
) -> Option<String> {
    if !rect.is_positive() || !rect.contains(position) || !state.is_valid() {
        return None;
    }
    let (view, projection, _) = Camera::from_state(state).checked_matrices(rect.aspect_ratio())?;
    let poses = scene.resolve_poses().ok()?;
    let mut resolved = scene.clone();
    for object in &mut resolved.objects {
        object.transform = poses.transforms[&object.id].clone();
    }
    pick(
        &resolved,
        meshes,
        projection * view,
        (position.x - rect.left()) / rect.width() * 2. - 1.,
        1. - (position.y - rect.top()) / rect.height() * 2.,
    )
}

/// Fit all geometry while preserving the current native camera orientation.
pub fn frame_scene(
    scene: &Scene,
    meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
    state: CameraState,
    aspect: f32,
) -> Option<CameraState> {
    let poses = scene.resolve_poses().ok()?;
    let mut resolved = scene.clone();
    for object in &mut resolved.objects {
        object.transform = poses.transforms[&object.id].clone();
    }
    let mut camera = Camera::from_state(state);
    camera.frame(Camera::fit(&resolved, meshes, aspect)?);
    camera.checked_matrices(aspect)?;
    Some(camera.state())
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex {
    position: [f32; 3],
    normal: [f32; 3],
    color: [u16; 4],
}

const MESH_POSITION_ATTRIBUTE: wgpu::VertexAttribute = wgpu::vertex_attr_array![0 => Float32x3][0];
const MESH_COLOR_ATTRIBUTE: wgpu::VertexAttribute = wgpu::VertexAttribute {
    format: wgpu::VertexFormat::Unorm16x4,
    offset: std::mem::offset_of!(Vertex, color) as u64,
    shader_location: 6,
};
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SkinVertex {
    joints: [u16; 4],
    weights: [f32; 4],
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Instance {
    model: [[f32; 4]; 4],
    normal: [[f32; 4]; 3],
    color: [f32; 4],
    base_color: [f32; 4],
    response: [f32; 4],
    emission_color: [f32; 4],
    uv_transform: [f32; 4],
    pbr_params: [f32; 4],
    pbr_maps: [f32; 4],
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HdrSampleCounts {
    /// Bitmask of supported HDR sample counts (bits 1, 2, 4) compatible with
    /// every pass attachment (`HDR_COLOR`, `SELECTION_MASK`, `DEPTH`) and the
    /// configured sample-count limit.
    mask: u8,
}

impl HdrSampleCounts {
    fn from_flags(
        color_and_mask: wgpu::TextureFormatFeatureFlags,
        depth: wgpu::TextureFormatFeatureFlags,
        limit: u32,
    ) -> Self {
        let mut mask = 1u8;
        let resolve = color_and_mask.contains(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_RESOLVE);
        for count in [2u32, 4u32] {
            if count <= limit
                && resolve
                && color_and_mask.sample_count_supported(count)
                && depth.sample_count_supported(count)
            {
                mask |= count as u8;
            }
        }
        Self { mask }
    }

    fn single(count: u32) -> Self {
        let mask = match count {
            2 => 1 | 2,
            4 => 1 | 4,
            _ => 1,
        };
        Self { mask }
    }

    fn choose(self, requested: u32) -> u32 {
        [4u32, 2, 1]
            .into_iter()
            .find(|&count| count <= requested && (self.mask & (count as u8)) != 0)
            .unwrap_or(1)
    }

    fn max(self) -> u32 {
        self.choose(4)
    }

    /// The samples a view draws with: its anti-aliasing setting, no more
    /// than `limit` (the startup count, or the player's quality level).
    fn for_view(self, anti_aliasing: Option<rot_scene::AntiAliasing>, limit: u32) -> u32 {
        self.choose(self.for_anti_aliasing(anti_aliasing).min(limit))
    }

    fn for_anti_aliasing(self, anti_aliasing: Option<rot_scene::AntiAliasing>) -> u32 {
        match anti_aliasing {
            Some(rot_scene::AntiAliasing::Msaa2x) => self.choose(2),
            Some(
                rot_scene::AntiAliasing::Fxaa
                | rot_scene::AntiAliasing::Taa
                | rot_scene::AntiAliasing::Off,
            ) => 1,
            _ => self.max(),
        }
    }
}

fn choose_samples(
    color: wgpu::TextureFormatFeatureFlags,
    depth: wgpu::TextureFormatFeatureFlags,
    requested: u32,
) -> u32 {
    HdrSampleCounts::from_flags(color, depth, requested).max()
}
fn supported_samples(adapter: &wgpu::Adapter, device: &wgpu::Device, requested: u32) -> u32 {
    let flags = |format: wgpu::TextureFormat| {
        let adapter_flags = adapter.get_texture_format_features(format).flags;
        if device
            .features()
            .contains(wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES)
        {
            adapter_flags
        } else {
            adapter_flags & format.guaranteed_format_features(device.features()).flags
        }
    };
    choose_samples(
        flags(COLOR) & flags(SELECTION_MASK),
        flags(DEPTH),
        requested,
    )
}
fn supported_hdr_sample_counts(
    adapter: &wgpu::Adapter,
    device: &wgpu::Device,
    requested: u32,
) -> Option<HdrSampleCounts> {
    let features = |format: wgpu::TextureFormat| {
        let actual = adapter.get_texture_format_features(format);
        let guaranteed = format.guaranteed_format_features(device.features());
        if device
            .features()
            .contains(wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES)
        {
            actual
        } else {
            wgpu::TextureFormatFeatures {
                allowed_usages: actual.allowed_usages & guaranteed.allowed_usages,
                flags: actual.flags & guaranteed.flags,
            }
        }
    };
    let color = features(HDR_COLOR);
    let mask = features(SELECTION_MASK);
    let depth = features(DEPTH);
    let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
    if !color.allowed_usages.contains(usage)
        || !color
            .flags
            .contains(wgpu::TextureFormatFeatureFlags::FILTERABLE)
        || !mask.allowed_usages.contains(usage)
        || !depth
            .allowed_usages
            .contains(wgpu::TextureUsages::RENDER_ATTACHMENT)
    {
        return None;
    }
    Some(HdrSampleCounts::from_flags(
        color.flags & mask.flags,
        depth.flags,
        requested,
    ))
}
#[cfg(test)]
fn supported_hdr_samples(
    adapter: &wgpu::Adapter,
    device: &wgpu::Device,
    requested: u32,
) -> Option<u32> {
    supported_hdr_sample_counts(adapter, device, requested).map(HdrSampleCounts::max)
}
fn format_target_bytes(size: [u32; 2], samples: u32, format: wgpu::TextureFormat) -> u64 {
    let color = if format == HDR_COLOR { 8 } else { 4 };
    let mask = 1;
    let bytes_per_pixel = if samples == 1 {
        color + mask + 4
    } else {
        color + mask + (color + mask + 4) * samples
    };
    u64::from(size[0])
        .saturating_mul(u64::from(size[1]))
        .saturating_mul(u64::from(bytes_per_pixel))
}
#[cfg(test)]
fn target_bytes(size: [u32; 2], samples: u32) -> u64 {
    format_target_bytes(size, samples, COLOR)
}
#[cfg(test)]
fn target_size(size: egui::Vec2, pixels_per_point: f32, max: u32, samples: u32) -> [u32; 2] {
    format_target_size(size, pixels_per_point, max, samples, COLOR)
}
fn format_target_size(
    size: egui::Vec2,
    pixels_per_point: f32,
    max: u32,
    samples: u32,
    format: wgpu::TextureFormat,
) -> [u32; 2] {
    let width = (f64::from(size.x) * f64::from(pixels_per_point))
        .round()
        .max(1.0);
    let height = (f64::from(size.y) * f64::from(pixels_per_point))
        .round()
        .max(1.0);
    let pixels = MAX_TARGET_BYTES / format_target_bytes([1, 1], samples, format);
    let scale = 1.0_f64
        .min(f64::from(max) / width)
        .min(f64::from(max) / height)
        .min((pixels as f64 / (width * height)).sqrt());
    let width = (width * scale).floor().max(1.0) as u32;
    let height = (height * scale).floor().max(1.0) as u32;
    [width.min((pixels / u64::from(height)) as u32), height]
}

/// The pixels a fixed Game resolution gives the scene image drawn into
/// `draw` inside the view `rect`: the whole size when they are the same
/// rect, otherwise the same pixels per point on each axis, as a camera's own
/// aspect letterboxes the image inside a window of that size.
fn fixed_draw_size(size: [u32; 2], rect: egui::Rect, draw: egui::Rect) -> [u32; 2] {
    if draw == rect || !rect.is_positive() {
        return size;
    }
    let scale = [
        size[0] as f32 / rect.width(),
        size[1] as f32 / rect.height(),
    ];
    [
        (draw.width() * scale[0]).round().max(1.) as u32,
        (draw.height() * scale[1]).round().max(1.) as u32,
    ]
}

/// The pose a view draws from: rounded to the grid of its `drawn` pixels
/// when its camera has Snap to Pixels, otherwise `camera` as it is.
fn snapped_pose(
    draw: &DrawScene<'_>,
    camera: rot_scene::component_scene::TransformCameraPose,
    drawn: Option<[u32; 2]>,
) -> rot_scene::component_scene::TransformCameraPose {
    match drawn.filter(|_| draw.snaps_to_pixels) {
        Some(drawn) => rot_scene::camera_screen::snap_to_pixels(camera, drawn),
        None => camera,
    }
}

/// A fixed Game resolution for one scene image.
#[derive(Clone, Copy, Debug, PartialEq)]
struct FixedSize {
    size: [u32; 2],
    /// A Pixel Size: read without blending when shown in whole steps.
    pixel_perfect: bool,
}

/// Whether `drawn` physical pixels show `size` in whole-number steps: the
/// same multiple of at least one on both axes.
fn whole_multiple(drawn: [u32; 2], size: [u32; 2]) -> bool {
    size.iter().all(|&edge| edge > 0)
        && drawn[0].is_multiple_of(size[0])
        && drawn[1].is_multiple_of(size[1])
        && drawn[0] / size[0] == drawn[1] / size[1]
        && drawn[0] >= size[0]
}

/// A fixed resolution through the same byte and edge limits as any other
/// target: exactly as asked when it fits, otherwise the largest size that
/// fits at the same ratio.
fn fit_fixed_size(
    size: [u32; 2],
    max_edge: u32,
    samples: u32,
    format: wgpu::TextureFormat,
) -> [u32; 2] {
    format_target_size(
        egui::vec2(size[0] as f32, size[1] as f32),
        1.0,
        max_edge,
        samples,
        format,
    )
}

struct Target {
    color: wgpu::TextureView,
    multisample: Option<wgpu::TextureView>,
    selection_mask: wgpu::TextureView,
    selection_mask_msaa: Option<wgpu::TextureView>,
    depth: wgpu::TextureView,
    sampler: wgpu::Sampler,
    bind: wgpu::BindGroup,
    post_generation: u64,
    size: [u32; 2],
    format: wgpu::TextureFormat,
    samples: u32,
    /// The composite reads this image without blending between pixels.
    nearest: bool,
}

impl Target {
    fn rebuild_composite_bind(
        &mut self,
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        display_uniform: &wgpu::Buffer,
        post: &post_gpu::PostOutputs<'_>,
    ) {
        self.bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("scene composite"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(
                        post.scene_view.unwrap_or(&self.color),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: display_uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&self.selection_mask),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(post.bloom_view),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(post.ao_view),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(post.exposure_view),
                },
            ],
        });
        self.post_generation = post.view_generation;
    }
}
struct RetiringTarget {
    target: Target,
    completed: Arc<std::sync::atomic::AtomicBool>,
}

fn scene_clear_rgb(editor_grid: bool, background: Option<rot_scene::BackgroundColor>) -> [f64; 3] {
    background.map_or_else(
        || {
            if editor_grid {
                [0.016; 3]
            } else {
                [0.025, 0.035, 0.055]
            }
        },
        |background| background.linear().map(f64::from),
    )
}

fn paint_solid_sdr(
    ui: &egui::Ui,
    rect: egui::Rect,
    background: Option<rot_scene::BackgroundColor>,
) {
    let [r, g, b] = scene_clear_rgb(false, background).map(|value| value as f32);
    let pixels_per_point = ui.ctx().pixels_per_point();
    let round = |pos: egui::Pos2| {
        egui::pos2(
            (pos.x * pixels_per_point).round() / pixels_per_point,
            (pos.y * pixels_per_point).round() / pixels_per_point,
        )
    };
    // Match the scene callback's physical-pixel bounds without feathering the
    // edges into the letterbox. Egui applies its normal framebuffer color conversion.
    let mut mesh = egui::Mesh::default();
    mesh.add_colored_rect(
        egui::Rect::from_min_max(round(rect.min), round(rect.max)),
        egui::Rgba::from_rgb(r, g, b).into(),
    );
    ui.painter().add(egui::Shape::mesh(mesh));
}

impl Target {
    fn color_attachment(
        &self,
        editor_grid: bool,
        background: Option<rot_scene::BackgroundColor>,
    ) -> wgpu::RenderPassColorAttachment<'_> {
        let [r, g, b] = scene_clear_rgb(editor_grid, background);
        wgpu::RenderPassColorAttachment {
            view: self.multisample.as_ref().unwrap_or(&self.color),
            resolve_target: self.multisample.as_ref().map(|_| &self.color),
            depth_slice: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a: 1.0 }),
                // The resolved single-sample image is always stored by the resolve.
                store: if self.multisample.is_some() {
                    wgpu::StoreOp::Discard
                } else {
                    wgpu::StoreOp::Store
                },
            },
        }
    }
    fn selection_mask_attachment(&self) -> wgpu::RenderPassColorAttachment<'_> {
        wgpu::RenderPassColorAttachment {
            view: self
                .selection_mask_msaa
                .as_ref()
                .unwrap_or(&self.selection_mask),
            resolve_target: self
                .selection_mask_msaa
                .as_ref()
                .map(|_| &self.selection_mask),
            depth_slice: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: if self.selection_mask_msaa.is_some() {
                    wgpu::StoreOp::Discard
                } else {
                    wgpu::StoreOp::Store
                },
            },
        }
    }
}
mod camera_presentation;
mod camera_texture;
mod game_capture;
mod render_views;
mod screen_color;
mod screen_depth;
mod screen_reflections;
pub use camera_presentation::{game_camera_content, render_game_draw_frame};
mod game_ui_views;
pub use game_capture::{
    queue_game_capture, GameCaptureImage, GameCaptureInput, GameCaptureOverlay,
    GameCaptureOverlayLayout, GameCaptureWorld,
};
pub use game_ui_views::{game_ui_views, GameUiView};
pub use pixel_size::{pixel_size_layout, PixelSizeLayout};
pub use post_extras::{lookup_table, LookupProblem};
use render_views::{Resources, ViewResources};
pub use rot_scene::MAX_SCREEN_COLOR_BYTES;
pub use screen_color::{
    frame_screen_colors, prepare_screen_color, validate_screen_color, PreparedScreenColor,
    ScreenColorCache, ScreenColorSet,
};

struct SharedResources {
    builtin_sdr: ScenePipelines,
    hdr_pipelines: BTreeMap<u32, ScenePipelines>,
    /// By sample count and local lighting variant, never the plain one.
    local_pipelines: BTreeMap<(u32, LocalVariant), ScenePipelines>,
    /// Pipelines for materials with a surface function, made during prepare.
    surface_banks: material_shader::SurfaceBanks,
    /// Pipelines for objects fading between levels of detail.
    lod_fades: lod_fade::FadeBanks,
    /// Shadow cutouts of Mask materials whose function declares `alpha`.
    shadow_masks: shadow_gpu::MaskBanks,
    wireframe_supported: bool,
    wireframe_sdr: Option<ScenePipelines>,
    wireframe_hdr: BTreeMap<u32, ScenePipelines>,
    debug_sdr: Option<ScenePipelines>,
    selection_sdr: SelectionPipelines,
    selection_hdr: BTreeMap<u32, SelectionPipelines>,
    hdr_samples: Option<HdrSampleCounts>,
    requested_samples: u32,
    pipeline: ScenePipelines,
    composite_layout: wgpu::BindGroupLayout,
    composite: wgpu::RenderPipeline,
    /// The bind group layouts of a view's depth for a Screen Color Shader
    /// that reads it.
    screen_depth: screen_depth::Layouts,
    /// Made the first time a view turns on a post effect after the tonemapper.
    post_extras: Option<post_extras::Shared>,
    /// Made the first time a view runs temporal anti-aliasing.
    taa: Option<post_taa::TaaShared>,
    /// Made with the first Lens Flare drawn.
    flares: Option<flares::FlareShared>,
    /// Made with the first view under water.
    underwater: Option<underwater::Shared>,
    /// Made for the first Lit sprite or tilemap.
    lights_2d: Option<lights_2d::Shared>,
    light_shafts: Option<light_shafts::Shared>,
    /// Empty until a view mirrors its own picture.
    screen_reflections: screen_reflections::Shared,
    /// Made the first time a view draws motion vectors.
    velocity: post_velocity::Shared,
    output_format: wgpu::TextureFormat,
    builtins: BuiltinMeshes,
    zero_uv: wgpu::Buffer,
    default_tangent: wgpu::Buffer,
    default_skin: wgpu::Buffer,
    meshes: BTreeMap<String, GpuMesh>,
    /// For single-sample and multisampled targets; see `pipeline_layout`.
    pipeline_layouts: [wgpu::PipelineLayout; 2],
    materials: MaterialGpu,
    assets: asset_gpu::AssetGpu,
    builtin_appearance: bool,
    /// The scene shader moves vertices by the blend shapes.
    draws_shapes: bool,
    occlusion_enabled: bool,
    /// The blend shapes of the meshes drawn with one.
    shapes: shape_gpu::Buffer,
    instance_layout: wgpu::BindGroupLayout,
    camera_layout: wgpu::BindGroupLayout,
    editor_grid_sdr: Option<wgpu::RenderPipeline>,
    editor_grid_hdr: BTreeMap<u32, wgpu::RenderPipeline>,
    sample_count: u32,
    lighting_layouts: LightingLayouts,
    cluster_shared: cluster_gpu::ClusterGpuShared,
    ibl_shared: ibl_gpu::IblGpuShared,
    shadows_shared: shadow_gpu::ShadowGpuShared,
    post_shared: post_gpu::PostGpuShared,
    particle_pipelines: Option<particles::ParticleGpuShared>,
    /// Made the first time a view shows a Canvas in the world.
    world_ui: Option<world_ui::Shared>,
    metrics: [MetricsHandle; ViewKey::COUNT],
    /// Made on the first frame with `host.debug` line pieces.
    debug_lines: Option<debug_lines::DebugLinesShared>,
}
impl SharedResources {
    fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        output: wgpu::TextureFormat,
        sample_count: u32,
    ) -> Self {
        let composite_shader = device.create_shader_module(wgpu::include_wgsl!("composite.wgsl"));
        // The fragment stage reads an instance's model matrix for a
        // material's `object_position`.
        let instance_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: wgpu::BufferSize::new(size_of::<Instance>() as u64),
            },
            count: None,
        };
        let skin_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: wgpu::BufferSize::new(size_of::<Mat4>() as u64),
            },
            count: None,
        };
        let camera_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fixed scene camera ABI"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(96),
                    },
                    count: None,
                },
                instance_entry(1),
                skin_entry(2),
                shape_gpu::layout_entry(3),
            ],
        });
        let instance_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shared storage instances"),
            entries: &[instance_entry(0), skin_entry(1), shape_gpu::layout_entry(2)],
        });
        let materials = MaterialGpu::new(device, queue);
        let ibl_shared = ibl_gpu::IblGpu::shared(device, queue);
        let cluster_shared = ClusterGpu::shared(device);
        let lighting_layouts = LightingLayouts::new(device, queue);
        let shadows_shared =
            shadow_gpu::ShadowGpu::shared(device, queue, &instance_layout, &materials.layout);
        let shadow_layout = &shadows_shared.layout;
        let post_shared = post_gpu::PostGpu::shared(device, queue);
        // One for single-sample targets and one for multisampled ones: the
        // scene depth binding differs.
        let pipeline_layouts = lighting_layouts.layouts.each_ref().map(|lighting_layout| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("fixed scene ABI"),
                bind_group_layouts: &[
                    Some(&camera_layout),
                    Some(&materials.layout),
                    Some(lighting_layout),
                    Some(shadow_layout),
                ],
                immediate_size: 0,
            })
        });
        let pipeline = scene_pipeline(
            device,
            &pipeline_layouts[usize::from(sample_count > 1)],
            default_shader(),
            sample_count,
        );
        let selection_sdr = selection_pipelines(device, &camera_layout, sample_count);
        let tex_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let composite_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene composite ABI"),
            entries: &[
                tex_entry(0),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        // The display packet: five vec4 rows.
                        min_binding_size: wgpu::BufferSize::new(80),
                    },
                    count: None,
                },
                tex_entry(3),
                tex_entry(4),
                tex_entry(5),
                // The adapted auto exposure in stops: one R32Float texel.
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let composite_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("scene composite pipeline layout"),
                bind_group_layouts: &[Some(&composite_layout)],
                immediate_size: 0,
            });
        let composite = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Rot Engine scene composite"),
            layout: Some(&composite_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &composite_shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &composite_shader,
                entry_point: Some(if output.is_srgb() {
                    "fs_display"
                } else {
                    "fs_display_gamma"
                }),
                compilation_options: Default::default(),
                targets: &[Some(output.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let builtins = BuiltinMeshes {
            cube: GpuMesh::new(device, None, builtin_cube()),
            sphere: GpuMesh::new(device, None, builtin_mesh(rot_scene::Primitive::Sphere)),
            capsule: GpuMesh::new(device, None, builtin_mesh(rot_scene::Primitive::Capsule)),
            plane: GpuMesh::new(device, None, builtin_mesh(rot_scene::Primitive::Plane)),
            cylinder: GpuMesh::new(device, None, builtin_mesh(rot_scene::Primitive::Cylinder)),
            triangular_prism: GpuMesh::new(
                device,
                None,
                builtin_mesh(rot_scene::Primitive::TriangularPrism),
            ),
        };
        // Constant fallback attributes serve meshes without authored UVs or
        // tangents. This fixed overhead is separate from imported asset budgets.
        let zero_uv = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("shared constant zero UV"),
            contents: bytemuck::bytes_of(&[0.0_f32; 2]),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let default_tangent = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("shared constant default tangent"),
            contents: bytemuck::bytes_of(&[1.0_f32, 0.0, 0.0, 1.0]),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let default_skin = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("shared constant default skin"),
            contents: bytemuck::bytes_of(&SkinVertex {
                joints: [0; 4],
                weights: [1.0, 0.0, 0.0, 0.0],
            }),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let mesh_bytes =
            builtins.bytes() + zero_uv.size() + default_tangent.size() + default_skin.size();
        let metrics = std::array::from_fn(|_| {
            Arc::new(Mutex::new(Metrics {
                mesh_bytes,
                mesh_uploads: 1 + rot_scene::Primitive::ALL.len() as u64,
                mesh_upload_bytes: mesh_bytes,
                lighting_bytes: LIGHTING_BYTES,
                lighting_uploads: 1,
                lighting_upload_bytes: LIGHTING_BYTES,
                timestamp_enabled: device.features().contains(wgpu::Features::TIMESTAMP_QUERY),
                sample_count,
                ..Default::default()
            }))
        });
        Self {
            builtin_sdr: pipeline.clone(),
            hdr_pipelines: BTreeMap::new(),
            local_pipelines: BTreeMap::new(),
            surface_banks: Default::default(),
            lod_fades: Default::default(),
            shadow_masks: Default::default(),
            wireframe_supported: device
                .features()
                .contains(wgpu::Features::POLYGON_MODE_LINE),
            wireframe_sdr: None,
            wireframe_hdr: BTreeMap::new(),
            debug_sdr: None,
            selection_sdr,
            selection_hdr: BTreeMap::new(),
            hdr_samples: None,
            requested_samples: sample_count,
            pipeline,
            screen_depth: screen_depth::Layouts::new(device),
            composite_layout,
            composite,
            post_extras: None,
            taa: None,
            flares: None,
            underwater: None,
            lights_2d: None,
            light_shafts: None,
            screen_reflections: Default::default(),
            velocity: Default::default(),
            output_format: output,
            builtins,
            zero_uv,
            default_tangent,
            default_skin,
            meshes: BTreeMap::new(),
            pipeline_layouts,
            materials,
            assets: Default::default(),
            builtin_appearance: true,
            draws_shapes: true,
            occlusion_enabled: occlusion::enabled_from_env(),
            shapes: shape_gpu::Buffer::new(device),
            instance_layout,
            camera_layout,
            editor_grid_sdr: None,
            editor_grid_hdr: BTreeMap::new(),
            sample_count,
            lighting_layouts,
            cluster_shared,
            ibl_shared,
            shadows_shared,
            post_shared,
            particle_pipelines: None,
            world_ui: None,
            metrics,
            debug_lines: None,
        }
    }
    fn enable_hdr_counts(&mut self, device: &wgpu::Device, samples: HdrSampleCounts) {
        self.hdr_samples = Some(samples);
        self.ensure_hdr_pipelines(device, samples.max());
    }
    fn enable_hdr(&mut self, device: &wgpu::Device, samples: u32) {
        self.enable_hdr_counts(device, HdrSampleCounts::single(samples));
    }
    /// The bank for a material's surface function, when `base` is an HDR bank.
    fn surface_pipelines(&self, base: &ScenePipelines, source: &str) -> Option<&ScenePipelines> {
        let target = self
            .hdr_pipelines
            .iter()
            .find(|(_, bank)| bank.same(base))
            .map(|(&samples, _)| (samples, LocalVariant::default()))
            .or_else(|| {
                self.local_pipelines
                    .iter()
                    .find(|(_, bank)| bank.same(base))
                    .map(|(&key, _)| key)
            })?;
        self.surface_banks.get_for(target, source).or_else(|| {
            // Keep a material's authored functions while its other variants
            // warm. Local shaders also respect the view's disabled flags.
            LocalVariant::ALL
                .into_iter()
                .filter(|&variant| variant != target.1)
                .find_map(|variant| self.surface_banks.get_for((target.0, variant), source))
                // A material whose switch changed keeps the look it had.
                .or_else(|| self.surface_banks.stand_in(target, source))
        })
    }
    fn ensure_local_pipelines(
        &mut self,
        device: &wgpu::Device,
        samples: u32,
        variant: LocalVariant,
    ) {
        self.local_pipelines
            .entry((samples, variant))
            .or_insert_with(|| {
                scene_pipeline::scene_pipeline_lazy(
                    device,
                    &self.pipeline_layouts[usize::from(samples > 1)],
                    surface_shader_variant(variant),
                    samples,
                    HDR_COLOR,
                    false,
                    false,
                )
            });
    }
    /// The scene pipeline layout for a target of `samples`.
    fn pipeline_layout(&self, samples: u32) -> &wgpu::PipelineLayout {
        &self.pipeline_layouts[usize::from(samples > 1)]
    }

    fn ensure_hdr_pipelines(&mut self, device: &wgpu::Device, samples: u32) {
        self.hdr_pipelines.entry(samples).or_insert_with(|| {
            scene_pipeline_format(
                device,
                &self.pipeline_layouts[usize::from(samples > 1)],
                surface_shader(),
                samples,
                HDR_COLOR,
            )
        });
        self.selection_hdr
            .entry(samples)
            .or_insert_with(|| selection_pipelines(device, &self.camera_layout, samples));
    }
    fn ensure_debug_pipelines(
        &mut self,
        device: &wgpu::Device,
        applied_hdr: bool,
        samples: u32,
        use_hw_wireframe: bool,
        needs_debug_sdr: bool,
    ) {
        if use_hw_wireframe {
            if applied_hdr {
                self.wireframe_hdr.entry(samples).or_insert_with(|| {
                    scene_pipeline_format_mode(
                        device,
                        &self.pipeline_layouts[usize::from(samples > 1)],
                        surface_shader(),
                        samples,
                        HDR_COLOR,
                        wgpu::PolygonMode::Line,
                        true,
                    )
                });
            } else if self.wireframe_sdr.is_none() {
                self.wireframe_sdr = Some(scene_pipeline_format_mode(
                    device,
                    &self.pipeline_layouts[usize::from(samples > 1)],
                    surface_shader(),
                    samples,
                    COLOR,
                    wgpu::PolygonMode::Line,
                    true,
                ));
            }
        } else if needs_debug_sdr && self.debug_sdr.is_none() {
            self.debug_sdr = Some(scene_pipeline_format_mode(
                device,
                &self.pipeline_layouts[usize::from(samples > 1)],
                surface_shader(),
                samples,
                COLOR,
                wgpu::PolygonMode::Fill,
                false,
            ));
        }
    }
    fn asset_metrics(&self) {
        let (retired_mesh, retired_texture) = self.assets.retired_bytes(&self.meshes);
        let live_mesh = self.meshes.values().map(|mesh| mesh.bytes).sum();
        let source_mesh = self.meshes.values().map(|mesh| mesh.source_bytes).sum();
        let live_texture = self.materials.bytes() - self.materials.fallback_bytes();
        for handle in &self.metrics {
            let mut metrics = handle.lock().expect("metrics lock");
            metrics.asset_pending = self.assets.pending();
            metrics.asset_epoch_phase = self.assets.phase();
            metrics.asset_source_mesh_bytes = source_mesh;
            metrics.asset_live_mesh_bytes = live_mesh;
            metrics.asset_retired_mesh_bytes = retired_mesh;
            metrics.asset_live_texture_bytes = live_texture;
            metrics.asset_retired_texture_bytes = retired_texture;
        }
    }
    fn arm_assets(&mut self, queue: &wgpu::Queue, ctx: &egui::Context) -> Result<bool, String> {
        let result = self.assets.arm(queue, ctx);
        self.asset_metrics();
        result
    }
}
fn camera_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    camera: &wgpu::Buffer,
    instances: &wgpu::Buffer,
    skin_matrices: &wgpu::Buffer,
    shapes: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("camera"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: camera.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: instances.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: skin_matrices.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: shapes.as_entire_binding(),
            },
        ],
    })
}
fn instance_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    instances: &wgpu::Buffer,
    skin_matrices: &wgpu::Buffer,
    shapes: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("shared storage instances"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: instances.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: skin_matrices.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: shapes.as_entire_binding(),
            },
        ],
    })
}
fn skin_matrices_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
    let mut data = vec![Mat4::IDENTITY.to_cols_array(); capacity];
    if data.is_empty() {
        data.push(Mat4::IDENTITY.to_cols_array());
    }
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("scene skin matrices"),
        contents: bytemuck::cast_slice(&data),
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
    })
}
fn instance_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("scene instances"),
        size: (capacity * size_of::<Instance>()) as u64,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}
#[derive(Clone)]
struct SelectionPipelines {
    sided: [[wgpu::RenderPipeline; 2]; 2],
}
impl SelectionPipelines {
    fn for_sided(&self, double_sided: bool, has_skin: bool) -> &wgpu::RenderPipeline {
        &self.sided[usize::from(double_sided)][usize::from(has_skin)]
    }
}
fn selection_pipelines(
    device: &wgpu::Device,
    camera_layout: &wgpu::BindGroupLayout,
    sample_count: u32,
) -> SelectionPipelines {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("Rot Engine selection mask ABI"),
        bind_group_layouts: &[Some(camera_layout)],
        immediate_size: 0,
    });
    let shader = device.create_shader_module(wgpu::include_wgsl!("selection_mask.wgsl"));
    let attributes = wgpu::vertex_attr_array![0 => Float32x3];
    let skin_attributes = wgpu::vertex_attr_array![4 => Uint16x4, 5 => Float32x4];
    SelectionPipelines {
        sided: [false, true].map(|double_sided| {
            [0_u64, size_of::<SkinVertex>() as u64].map(|skin_stride| {
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("Rot Engine decoupled selection mask"),
                    layout: Some(&layout),
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some("vs"),
                        compilation_options: Default::default(),
                        buffers: &[
                            Some(wgpu::VertexBufferLayout {
                                array_stride: size_of::<Vertex>() as u64,
                                step_mode: wgpu::VertexStepMode::Vertex,
                                attributes: &attributes,
                            }),
                            Some(wgpu::VertexBufferLayout {
                                array_stride: skin_stride,
                                step_mode: wgpu::VertexStepMode::Vertex,
                                attributes: &skin_attributes,
                            }),
                        ],
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some("fs"),
                        compilation_options: Default::default(),
                        targets: &[Some(SELECTION_MASK.into())],
                    }),
                    primitive: wgpu::PrimitiveState {
                        cull_mode: (!double_sided).then_some(wgpu::Face::Back),
                        ..Default::default()
                    },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: DEPTH,
                        depth_write_enabled: Some(false),
                        depth_compare: Some(wgpu::CompareFunction::LessEqual),
                        stencil: Default::default(),
                        bias: Default::default(),
                    }),
                    multisample: wgpu::MultisampleState {
                        count: sample_count,
                        ..Default::default()
                    },
                    multiview_mask: None,
                    cache: None,
                })
            })
        }),
    }
}
fn validated_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    source: &str,
    sample_count: u32,
) -> Result<ScenePipelines, String> {
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    // Compile all stream and culling variants before publishing a shader.
    let candidate = scene_pipeline(device, layout, source, sample_count);
    if let Some(error) = pollster::block_on(scope.pop()) {
        return Err(format!(
            "scene shader rejected; previous pipeline retained: {error}"
        ));
    }
    Ok(candidate)
}
fn scene_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    source: &str,
    sample_count: u32,
) -> ScenePipelines {
    scene_pipeline_format(device, layout, source, sample_count, COLOR)
}
fn scene_pipeline_format(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    source: &str,
    sample_count: u32,
    format: wgpu::TextureFormat,
) -> ScenePipelines {
    scene_pipeline_format_mode(
        device,
        layout,
        source,
        sample_count,
        format,
        wgpu::PolygonMode::Fill,
        false,
    )
}
/// Whether a frame's scene pass splits in two: only when a blended draw's
/// material function reads the opaque scene's depth. Each draw is its
/// alpha mode and whether it reads the depth.
fn split_scene_pass(mut draws: impl Iterator<Item = (rot_scene::AlphaMode, bool)>) -> bool {
    draws.any(|(mode, reads_depth)| mode == rot_scene::AlphaMode::Blend && reads_depth)
}

/// Engine-owned geometry: fixed renderer overhead outside the imported asset
/// admission total and the 64-asset closure.
struct BuiltinMeshes {
    cube: GpuMesh,
    sphere: GpuMesh,
    capsule: GpuMesh,
    triangular_prism: GpuMesh,
    cylinder: GpuMesh,
    plane: GpuMesh,
}
impl BuiltinMeshes {
    fn get(&self, primitive: Option<rot_scene::Primitive>) -> &GpuMesh {
        match primitive {
            None => &self.cube,
            Some(rot_scene::Primitive::Sphere) => &self.sphere,
            Some(rot_scene::Primitive::Capsule) => &self.capsule,
            Some(rot_scene::Primitive::TriangularPrism) => &self.triangular_prism,
            Some(rot_scene::Primitive::Cylinder) => &self.cylinder,
            Some(rot_scene::Primitive::Plane) => &self.plane,
        }
    }
    // An asset key that is not resident falls back to the cube, never to a
    // built-in, matching the missing-asset contract.
    fn group_mesh<'a>(
        &'a self,
        group: &DrawGroup,
        meshes: &'a BTreeMap<String, GpuMesh>,
    ) -> &'a GpuMesh {
        match &group.key {
            Some(id) => meshes.get(id).unwrap_or(&self.cube),
            None => self.get(group.primitive),
        }
    }
    fn bytes(&self) -> u64 {
        self.cube.bytes
            + self.sphere.bytes
            + self.capsule.bytes
            + self.triangular_prism.bytes
            + self.cylinder.bytes
            + self.plane.bytes
    }
}

#[derive(Clone)]
struct GpuMesh {
    source: Option<Weak<rot_assets::Mesh>>,
    vertices: wgpu::Buffer,
    uvs: Option<wgpu::Buffer>,
    tangents: Option<wgpu::Buffer>,
    skin: Option<wgpu::Buffer>,
    indices: wgpu::Buffer,
    count: u32,
    has_colors: bool,
    /// Actual GPU allocation: the sum of this mesh's buffer sizes.
    bytes: u64,
    /// Admitted source payload (`rot_assets::Mesh::payload_bytes`), which
    /// does not count the white colour given to uncoloured vertices.
    source_bytes: u64,
    bounds: [Vec3; 2],
    joint_bounds: Vec<Option<(Vec3, Vec3)>>,
    /// The triangles occlusion stamps, for a small unskinned mesh.
    occluder: Option<Arc<occlusion::Occluder>>,
}
impl GpuMesh {
    /// Expected GPU bytes for a mesh: its source payload plus eight bytes of
    /// white colour per vertex when the source has no colours.
    #[cfg(test)]
    fn upload_bytes(mesh: &rot_assets::Mesh) -> u64 {
        let white_defaults = if mesh.colors.is_none() {
            mesh.vertices.len() * 8
        } else {
            0
        };
        (mesh.payload_bytes() + white_defaults) as u64
    }

    fn matches(&self, mesh: &Arc<rot_assets::Mesh>) -> bool {
        self.source
            .as_ref()
            .is_some_and(|old| Weak::ptr_eq(old, &Arc::downgrade(mesh)))
    }
    fn new(
        device: &wgpu::Device,
        source: Option<Weak<rot_assets::Mesh>>,
        mesh: &rot_assets::Mesh,
    ) -> Self {
        let vertices = mesh
            .vertices
            .iter()
            .enumerate()
            .map(|(index, vertex)| Vertex {
                position: vertex.position,
                normal: vertex.normal,
                color: mesh
                    .colors
                    .as_ref()
                    .map_or([u16::MAX; 4], |colors| colors[index]),
            })
            .collect::<Vec<_>>();
        // Cache bounds only when the existing GPU upload identity changes.
        // Referenced vertices determine coverage; unused source vertices do not.
        let mut low = Vec3::splat(f32::INFINITY);
        let mut high = Vec3::splat(f32::NEG_INFINITY);
        for &index in &mesh.indices {
            let position = Vec3::from(vertices[index as usize].position);
            low = low.min(position);
            high = high.max(position);
        }
        if mesh.indices.is_empty() {
            low = Vec3::ZERO;
            high = Vec3::ZERO;
        }
        let skin = match (&mesh.skin_joints, &mesh.skin_weights) {
            (Some(joints), Some(weights))
                if joints.len() == mesh.vertices.len() && weights.len() == mesh.vertices.len() =>
            {
                let skin_vertices: Vec<SkinVertex> = joints
                    .iter()
                    .zip(weights)
                    .map(|(&joints, &weights)| SkinVertex { joints, weights })
                    .collect();
                Some(
                    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("retained scene skin attributes"),
                        contents: bytemuck::cast_slice(&skin_vertices),
                        usage: wgpu::BufferUsages::VERTEX,
                    }),
                )
            }
            _ => None,
        };
        let joint_bounds = if skin.is_some() {
            frustum::mesh_joint_bounds(mesh).unwrap_or_default()
        } else {
            Vec::new()
        };
        let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("retained scene vertices"),
            contents: bytemuck::cast_slice(&vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let uvs = mesh.texcoords.as_ref().map(|uvs| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("retained scene UVs"),
                contents: bytemuck::cast_slice(uvs),
                usage: wgpu::BufferUsages::VERTEX,
            })
        });
        let tangents = mesh.tangents.as_ref().map(|tangents| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("retained scene tangents"),
                contents: bytemuck::cast_slice(tangents),
                usage: wgpu::BufferUsages::VERTEX,
            })
        });
        let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("retained scene indices"),
            contents: bytemuck::cast_slice(&mesh.indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        // Report what was allocated, not what was admitted: an uncoloured
        // vertex still carries an eight-byte white colour on the GPU.
        let bytes = [
            Some(&vertices),
            uvs.as_ref(),
            tangents.as_ref(),
            skin.as_ref(),
            Some(&indices),
        ]
        .into_iter()
        .flatten()
        .map(wgpu::Buffer::size)
        .sum();
        Self {
            source,
            bounds: [low, high],
            joint_bounds,
            occluder: occlusion::Occluder::new(mesh),
            vertices,
            uvs,
            tangents,
            skin,
            indices,
            count: mesh.indices.len() as u32,
            has_colors: mesh.colors.is_some(),
            bytes,
            source_bytes: mesh.payload_bytes() as u64,
        }
    }
}

/// Retain only allocation identity after copying source bytes into GPU-owned
/// buffers. DrawGroup keeps the strong input alive throughout preparation.
#[cfg(test)]
fn prepare_mesh(
    device: &wgpu::Device,
    meshes: &mut BTreeMap<String, GpuMesh>,
    id: &str,
    mesh: &Arc<rot_assets::Mesh>,
) -> Option<u64> {
    let identity = Arc::downgrade(mesh);
    if meshes
        .get(id)
        .and_then(|gpu| gpu.source.as_ref())
        .is_some_and(|old| Weak::ptr_eq(old, &identity))
    {
        return None;
    }
    // Defense at the public renderer boundary; registered AssetStore meshes already satisfy these limits.
    if rot_assets::validate_mesh(mesh).is_err() {
        eprintln!("Rot Engine mesh {id} invalid or over renderer limits; cube fallback");
        meshes.remove(id);
        return None;
    }
    let candidate_bytes = mesh.payload_bytes() as u64;
    let total_bytes = meshes
        .iter()
        .filter(|(key, _)| key.as_str() != id)
        .map(|(_, gpu)| gpu.source_bytes)
        .try_fold(candidate_bytes, u64::checked_add);
    if total_bytes.is_none_or(|bytes| bytes > rot_assets::MAX_RESOLVED_BYTES as u64) {
        eprintln!(
            "Rot Engine mesh {id} exceeds total {} MiB mesh payload limit; cube fallback",
            rot_assets::MAX_RESOLVED_BYTES / (1024 * 1024)
        );
        meshes.remove(id);
        return None;
    }
    let gpu = GpuMesh::new(device, Some(identity), mesh);
    let bytes = gpu.bytes;
    meshes.insert(id.into(), gpu);
    Some(bytes)
}
#[derive(Clone)]
struct DrawGroup {
    double_sided: bool,
    alpha_mode: rot_scene::AlphaMode,
    key: Option<String>,
    /// Built-in shape when `key` is None; None with no key draws the cube.
    primitive: Option<rot_scene::Primitive>,
    binding: BindingKey,
    texture: Option<Arc<rot_assets::Texture>>,
    roughness: Option<Arc<rot_assets::Texture>>,
    metallic: Option<Arc<rot_assets::Texture>>,
    normal: Option<Arc<rot_assets::Texture>>,
    emissive: Option<Arc<rot_assets::Texture>>,
    occlusion: Option<Arc<rot_assets::Texture>>,
    layers: [Option<Arc<rot_assets::Texture>>; 3],
    layer_normals: [Option<Arc<rot_assets::Texture>>; 3],
    mesh: Option<Arc<rot_assets::Mesh>>,
    lod_bounds: Option<[Vec3; 2]>,
    occluder_hint: occlusion::Hint,
    instances: Vec<Instance>,
    range: Range<u32>,
    visible_range: Range<u32>,
    /// False for renderers whose Cast Shadows is Off: the shadow passes
    /// skip the group. Shadows Only instances join a casting group after
    /// `visible_range`, like instances outside the view.
    casts_shadows: bool,
    /// One side of a cross-fade between levels of detail.
    fade: lod_fade::GroupFade,
    /// The chunks of a terrain. Such a group has one instance.
    terrain: Option<terrain_draw::TerrainDraw>,
}
impl DrawGroup {
    fn qualify_assets(&mut self) {
        qualify_asset_id(&mut self.key, self.mesh.as_ref());
        let binding = &mut self.binding;
        qualify_asset_id(&mut binding.texture, self.texture.as_ref());
        qualify_asset_id(&mut binding.roughness, self.roughness.as_ref());
        qualify_asset_id(&mut binding.metallic, self.metallic.as_ref());
        qualify_asset_id(&mut binding.normal, self.normal.as_ref());
        qualify_asset_id(&mut binding.emissive, self.emissive.as_ref());
        qualify_asset_id(&mut binding.occlusion, self.occlusion.as_ref());
        for (id, source) in binding.layers.iter_mut().zip(&self.layers) {
            qualify_asset_id(id, source.as_ref());
        }
        for (id, source) in binding.layer_normals.iter_mut().zip(&self.layer_normals) {
            qualify_asset_id(id, source.as_ref());
        }
    }

    fn material_inputs(&self) -> (&BindingKey, MaterialTextureInputs<'_>) {
        (
            &self.binding,
            MaterialTextureInputs {
                texture: self.texture.as_ref(),
                roughness: self.roughness.as_ref(),
                metallic: self.metallic.as_ref(),
                normal: self.normal.as_ref(),
                emissive: self.emissive.as_ref(),
                occlusion: self.occlusion.as_ref(),
                layers: self.layers.each_ref().map(Option::as_ref),
                layer_normals: self.layer_normals.each_ref().map(Option::as_ref),
            },
        )
    }
}
// Scene authoring and Play can hold distinct accepted snapshots under the
// same name. Cache both while the views need them. Weak stamps on the stored
// resources keep allocation identities unique until the corresponding handle
// has left both live and retired generations.
fn qualify_asset_id<T>(id: &mut Option<String>, source: Option<&Arc<T>>) {
    use std::fmt::Write;
    if let (Some(id), Some(source)) = (id, source) {
        let _ = write!(id, "\0{:p}", Arc::as_ptr(source));
    }
}

fn authored_asset_id(key: &str) -> &str {
    key.split_once('\0').map_or(key, |(id, _)| id)
}

struct SceneCallback {
    receipt: FrameReceipt,
    groups: Vec<DrawGroup>,
    particles: Option<ParticleDraws>,
    skin_matrices: Vec<Mat4>,
    camera: [f32; 16],
    inv_camera: [f32; 16],
    cluster_camera: ClusterCamera,
    camera_view: [f32; 16],
    camera_projection: [f32; 16],
    show_editor_grid: bool,
    camera_eye_mode: [f32; 4],
    display: rot_scene::DisplayProfile,
    background: Option<rot_scene::BackgroundColor>,
    sky: Option<rot_scene::Sky>,
    /// The scene's HDRI sky, resolved to its texture.
    sky_image: Option<ibl_gpu::SkyPanorama>,
    reflection_probes: local_reflections::Plan,
    light_probes: light_probes::Plan,
    /// Static scenery's baked indirect light.
    baked_lighting: static_light::Plan,
    fog: Option<rot_scene::Fog>,
    post_process: Option<rot_scene::PostProcess>,
    /// Where this frame is in game time and which shot it is, while the
    /// host draws motion blur or temporal anti-aliasing in this view.
    motion: Option<post_motion::Frame>,
    /// The Lens Flares whose sources are in this view.
    flares: Option<Arc<flares::ViewFlares>>,
    /// The waters this view is in; None while it is in none.
    underwater: Option<Arc<underwater::ViewWater>>,
    /// Each draw row's key and pose, while the view may draw motion
    /// vectors for motion blur or TAA.
    velocity: Option<Arc<post_velocity::Rows>>,
    /// The lookup table and the rest of what the effects after the
    /// tonemapper need. Empty for render textures.
    post_extras: post_extras::Input,
    shading_mode: ShadingMode,
    screen_color: Option<PreparedScreenColor>,
    lighting: PackedLighting,
    size: egui::Vec2,
    cpu_us: f64,
    culled_objects: usize,
    shadow: Option<rot_scene::SunShadow>,
    context: egui::Context,
    // Callback resources are shared; a rejected callback must not composite
    // another viewport's pixels after its own prepare was skipped.
    prepared: std::sync::atomic::AtomicBool,
    quality: rot_scene::quality::ResolvedQuality,
    /// The physical pixels a fixed Game resolution gives this scene image,
    /// in place of its size on screen.
    fixed_size: Option<FixedSize>,
    /// `host.debug` shapes with line pieces to draw over the scene.
    debug_lines: Option<Arc<rot_scene::debug_draw::DebugShapes>>,
    /// The scene's Shadow Distance in metres; None keeps the automatic reach.
    shadow_distance: Option<f32>,
    /// The wind Foliage sways in now (`foliage_wind::uniform`).
    wind: [f32; 4],
}
impl SceneCallback {
    /// What the view draws, by identity: each group's material binding,
    /// mesh, textures and render state. Auto exposure restarts its
    /// adaptation when this changes.
    fn drawn_content(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::hash::DefaultHasher::new();
        for group in &self.groups {
            group.binding.hash(&mut hasher);
            group.key.hash(&mut hasher);
            group.primitive.hash(&mut hasher);
            group.alpha_mode.hash(&mut hasher);
            group.double_sided.hash(&mut hasher);
            group.mesh.as_ref().map(Arc::as_ptr).hash(&mut hasher);
            for texture in [
                &group.texture,
                &group.roughness,
                &group.metallic,
                &group.normal,
                &group.emissive,
                &group.occlusion,
            ]
            .into_iter()
            .chain(&group.layers)
            {
                texture.as_ref().map(Arc::as_ptr).hash(&mut hasher);
            }
        }
        if let Some(world_ui) = self.world_ui() {
            world_ui.hash(&mut hasher);
        }
        if let Some(water) = &self.underwater {
            water.hash(&mut hasher);
        }
        light_shafts::hash(
            self.fog.as_ref(),
            self.quality.light_shafts,
            &self.lighting,
            &mut hasher,
        );
        self.receipt.0.view_content_epoch.hash(&mut hasher);
        hasher.finish()
    }

    /// The Canvases in the world this view shows.
    fn world_ui(&self) -> Option<&world_ui::ViewDraws> {
        self.particles.as_ref()?.world_ui.as_ref()
    }

    /// What TAA's still test compares besides the camera and game time:
    /// the drawn content, the particle snapshot, debug shapes, poses and
    /// wind. Uploads and lighting changes are told apart by the view.
    fn taa_content(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::hash::DefaultHasher::new();
        self.drawn_content().hash(&mut hasher);
        self.particles
            .as_ref()
            .and_then(|particles| particles.snapshot.as_ref())
            .map(Arc::as_ptr)
            .hash(&mut hasher);
        self.debug_lines.as_ref().map(Arc::as_ptr).hash(&mut hasher);
        for matrix in &self.skin_matrices {
            matrix.to_cols_array().map(f32::to_bits).hash(&mut hasher);
        }
        self.wind.map(f32::to_bits).hash(&mut hasher);
        hasher.finish()
    }

    fn screen_color(&self) -> Option<&PreparedScreenColor> {
        screen_color::for_lit(self.shading_mode, self.screen_color.as_ref())
    }

    /// The scene target for an output of `size` physical pixels.
    fn scaled(&self, size: [u32; 2]) -> [u32; 2] {
        render_scale::scaled_target_size(size, self.quality.render_scale)
    }

    fn target_mode(&self, r: &SharedResources) -> (bool, wgpu::TextureFormat, u32) {
        let requested_hdr = matches!(self.display, rot_scene::DisplayProfile::SurfaceHdr { exposure_stops } if
            exposure_stops.is_finite() && (-8. ..=8.).contains(&exposure_stops));
        let applied_hdr = requested_hdr && r.builtin_appearance && r.hdr_samples.is_some();
        let format = if applied_hdr { HDR_COLOR } else { COLOR };
        let samples = if applied_hdr {
            r.hdr_samples.unwrap().for_view(
                self.post_process.as_ref().map(|p| p.anti_aliasing),
                self.quality.anti_aliasing.unwrap_or(r.requested_samples),
            )
        } else {
            r.sample_count
        };
        (applied_hdr, format, samples)
    }

    fn prepare_surface_shaders(
        &self,
        device: &wgpu::Device,
        r: &mut SharedResources,
        target: (u32, LocalVariant),
    ) -> bool {
        // Each surface function with the pipelines this frame draws it
        // with, so its worker has them ready before its first draw.
        let mut wanted: BTreeMap<&str, Vec<scene_pipeline::WarmKey>> = BTreeMap::new();
        for group in &self.groups {
            if let Some(source) = &group.binding.surface {
                let mesh = r.builtins.group_mesh(group, &r.meshes);
                let key = ScenePipelines::warm_key(mesh, group.double_sided, group.alpha_mode);
                let keys = wanted.entry(source).or_default();
                if !keys.contains(&key) {
                    keys.push(key);
                }
            }
        }
        let mut pending = false;
        // A Mask material's alpha function also cuts its shadow, and a
        // caster whose material moves vertices casts the moved shape.
        for group in &self.groups {
            if let Some(source) = group.binding.surface.as_deref().filter(|source| {
                group.alpha_mode == rot_scene::AlphaMode::Mask
                    || (group.alpha_mode == rot_scene::AlphaMode::Opaque
                        && material_shader::moves_vertices(source))
            }) {
                pending |= r
                    .shadow_masks
                    .ensure(device, &r.shadows_shared, source, &self.context);
            }
        }
        for (source, keys) in wanted {
            pending |= r.surface_banks.ensure(
                device,
                &r.pipeline_layouts[usize::from(target.0 > 1)],
                target,
                source,
                keys,
                &self.context,
            );
        }
        pending
    }

    #[allow(clippy::too_many_arguments)]
    fn encode(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        screen: &egui_wgpu::ScreenDescriptor,
        encoder: &mut wgpu::CommandEncoder,
        r: &mut SharedResources,
        view: &mut ViewResources,
        assets_pending: bool,
        start: Instant,
        exact_size: Option<[u32; 2]>,
    ) {
        view.receipt = Arc::downgrade(&self.receipt.0);
        if view.content_epoch != self.receipt.0.view_content_epoch {
            view.content_epoch = self.receipt.0.view_content_epoch;
            view.invalidate_image();
        }
        let effect = self.screen_color();
        if !screen_color::same(effect, view.screen_color.as_ref()) {
            view.screen_color = effect.cloned();
            view.invalidate_image();
        }
        let requested_hdr = matches!(self.display, rot_scene::DisplayProfile::SurfaceHdr { .. });
        let requested_exposure = match self.display {
            rot_scene::DisplayProfile::SurfaceHdr { exposure_stops } => exposure_stops,
            _ => 0.,
        };
        let valid_display =
            requested_exposure.is_finite() && (-8. ..=8.).contains(&requested_exposure);
        let (applied_hdr, format, samples) = self.target_mode(r);
        let effective_mode = if r.builtin_appearance {
            self.shading_mode
        } else {
            ShadingMode::Lit
        };
        let use_hw_wireframe = effective_mode == ShadingMode::Wireframe && r.wireframe_supported;
        let wireframe_fallback = effective_mode == ShadingMode::Wireframe && !r.wireframe_supported;
        if applied_hdr {
            r.ensure_hdr_pipelines(device, samples);
        }
        r.ensure_debug_pipelines(
            device,
            applied_hdr,
            samples,
            use_hw_wireframe,
            effective_mode != ShadingMode::Lit && !applied_hdr,
        );
        let status = if !valid_display {
            DisplayStatus::InvalidSettings
        } else if !r.builtin_appearance {
            DisplayStatus::CustomShader
        } else if requested_hdr && !applied_hdr {
            DisplayStatus::UnsupportedDevice
        } else if applied_hdr {
            DisplayStatus::SurfaceHdr
        } else {
            DisplayStatus::LegacySdr
        };
        let max_edge = device.limits().max_texture_dimension_2d;
        let (requested_size, output_size) = match (exact_size, self.fixed_size) {
            (Some(size), _) => (size, size),
            (None, Some(FixedSize { size: fixed, .. })) => {
                (fixed, fit_fixed_size(fixed, max_edge, samples, format))
            }
            (None, None) => (
                [self.size.x, self.size.y].map(|dimension| {
                    (f64::from(dimension) * f64::from(screen.pixels_per_point))
                        .round()
                        .max(1.) as u32
                }),
                format_target_size(
                    self.size,
                    screen.pixels_per_point,
                    max_edge,
                    samples,
                    format,
                ),
            ),
        };
        let size = self.scaled(output_size);
        {
            let mut metrics = view.metrics.lock().expect("metrics lock");
            metrics.display_requested_hdr = requested_hdr;
            metrics.display_available_hdr = r.hdr_samples.is_some();
            metrics.display_requested_exposure_stops = requested_exposure;
            metrics.requested_sample_count = r.requested_samples;
            metrics.target_requested_size = requested_size;
            metrics.target_requested_bytes = format_target_bytes(requested_size, samples, format);
            metrics.target_resolution_limited = requested_size != output_size;
            metrics.target_output_size = output_size;
        }
        if assets_pending {
            self.prepared.store(
                view.retain_image(&self.receipt),
                std::sync::atomic::Ordering::Relaxed,
            );
            return;
        }
        // A Pixel Size shown in whole steps reads each pixel unblended.
        let nearest = exact_size.is_none()
            && self.fixed_size.is_some_and(|fixed| {
                fixed.pixel_perfect
                    && whole_multiple(
                        [self.size.x, self.size.y].map(|edge| {
                            (f64::from(edge) * f64::from(screen.pixels_per_point)).round() as u32
                        }),
                        size,
                    )
            });
        let ready = view.resize_sampled(
            r,
            device,
            queue,
            size,
            format,
            samples,
            nearest,
            &self.context,
        );
        {
            let mut metrics = view.metrics.lock().expect("metrics lock");
            metrics.target_retiring_bytes = view.retiring_target.as_ref().map_or(0, |old| {
                format_target_bytes(old.target.size, old.target.samples, old.target.format)
            });
            metrics.target_allocations = view.target_allocations;
            metrics.display_status = if ready {
                status
            } else {
                DisplayStatus::Pending
            };
        }
        if !ready {
            // This callback owns the unique frame claim, but allocation is
            // backpressured. Composite only an eligible painted configuration;
            // do not write new scene/camera/material state.
            // Duplicate callbacks returned before this point remain unpaintable.
            self.prepared.store(
                view.retain_image(&self.receipt),
                std::sync::atomic::Ordering::Relaxed,
            );
            return;
        }
        // A view nobody is using shows the image it has while it would draw
        // the same one again.
        let still = still_image::StillImage::of(
            self,
            (applied_hdr, format, samples, size),
            screen.pixels_per_point,
        );
        if let Some(next) = &still {
            if view.still.as_ref().is_some_and(|last| last.shows(next))
                && view
                    .retained_image_eligible
                    .load(std::sync::atomic::Ordering::Acquire)
            {
                self.receipt
                    .retained(view.generation, view.image_configuration);
                self.prepared
                    .store(true, std::sync::atomic::Ordering::Relaxed);
                view.metrics.lock().expect("metrics lock").kept_frames += 1;
                return;
            }
        }
        view.still = None;
        let mut settled = view.retiring_target.is_none();
        let mut debugger = self.receipt.0.debugger.as_ref().and_then(|invocation| {
            frame_debugger::Builder::begin(
                invocation,
                screen,
                r.output_format,
                size,
                samples,
                &self.context,
                &mut view.capture_in_flight,
            )
        });
        let mut color_ops = debugger.as_ref().map(|_| frame_debugger::Trace::default());
        let mut selection_ops = debugger.as_ref().map(|_| frame_debugger::Trace::default());
        // Reuse the opaque target's alpha as a visible-selection mask only for
        // built-in editor draws. Runtime callers pass no selection; custom WGSL
        // retains its existing alpha/color ABI and is never interpreted as a mask.
        let selection = r.builtin_appearance
            && self.groups.iter().any(|group| {
                group.instances[..group.visible_range.len()]
                    .iter()
                    .any(|instance| instance.response[3] > 0.)
            });
        let post = self.post_process.clone().unwrap_or_default();
        let ssao_active = applied_hdr
            && post.ssao.enabled
            && matches!(effective_mode, ShadingMode::Lit | ShadingMode::Ao);
        let dof_active = applied_hdr
            && post.depth_of_field.enabled
            && post.depth_of_field.blur > 0.0
            && effective_mode == ShadingMode::Lit;
        let motion_active = applied_hdr
            && self.motion.is_some_and(|frame| frame.blur)
            && post.motion_blur.strength > 0.0
            && effective_mode == ShadingMode::Lit;
        // TAA runs where the host keeps a history: the Game view, not the
        // Scene view, previews, render textures or captures, which draw
        // FXAA in its place.
        let taa_chosen = applied_hdr && post.anti_aliasing == rot_scene::AntiAliasing::Taa;
        let taa_frame = self
            .motion
            .filter(|frame| frame.temporal && taa_chosen && effective_mode == ShadingMode::Lit);
        // A Screen Color Shader that calls scene_depth or scene_position
        // keeps the depth for the composite; no other does.
        let effect_depth = effect.is_some_and(PreparedScreenColor::uses_depth);
        // How much of a flare's source shows is read from the depth.
        let flares =
            (self.flares.as_deref()).filter(|_| applied_hdr && effective_mode == ShadingMode::Lit);
        let underwater = (self.underwater.as_deref())
            .filter(|_| applied_hdr && effective_mode == ShadingMode::Lit);
        // Under water the water stands where the fog would.
        let light_shafts = (applied_hdr
            && effective_mode == ShadingMode::Lit
            && !underwater.is_some_and(underwater::ViewWater::is_deep))
        .then(|| {
            light_shafts::ViewShafts::new(
                self.fog,
                self.quality.light_shafts,
                &self.lighting,
                (
                    Mat4::from_cols_array(&self.camera_view),
                    Mat4::from_cols_array(&self.camera_projection),
                ),
            )
        })
        .flatten();
        // Only the built-in look says what its surfaces mirror.
        let reflection_quality = post
            .screen_reflections
            .drawn(self.quality.screen_reflections)
            .filter(|_| applied_hdr && r.builtin_appearance && effective_mode == ShadingMode::Lit);
        view.ibl.mirrors = reflection_quality.is_some();
        let depth_read = ssao_active
            || dof_active
            || motion_active
            || effect_depth
            || flares.is_some()
            || underwater.is_some()
            || light_shafts.is_some();
        let bloom_intensity =
            if applied_hdr && post.bloom.enabled && effective_mode == ShadingMode::Lit {
                post.bloom.intensity
            } else {
                0.0
            };
        let picture = self.receipt.0.picture;
        let fxaa_enabled = applied_hdr
            && picture.is_none()
            && (post.anti_aliasing == rot_scene::AntiAliasing::Fxaa
                || taa_chosen && taa_frame.is_none())
            && effective_mode == ShadingMode::Lit;
        let debug_bypass = match effective_mode {
            ShadingMode::Lit => 0.0,
            ShadingMode::Ao => 2.0,
            _ => 1.0,
        };
        let tonemapper_id = match post.grading.tonemapper {
            rot_scene::Tonemapper::PbrNeutral => 0.0,
            rot_scene::Tonemapper::AcesFitted => 1.0,
            rot_scene::Tonemapper::Reinhard => 2.0,
            rot_scene::Tonemapper::None => 3.0,
        };
        let display_packet = [
            [
                f32::from(u8::from(applied_hdr)),
                if applied_hdr { requested_exposure } else { 0. },
                f32::from(u8::from(selection)),
                if selection {
                    screen.pixels_per_point
                } else {
                    0.
                },
            ],
            [
                tonemapper_id,
                bloom_intensity,
                f32::from(u8::from(ssao_active)),
                f32::from(u8::from(fxaa_enabled)),
            ],
            [
                post.grading.saturation,
                post.grading.contrast,
                post.grading.temperature,
                post.grading.tint,
            ],
            [
                post.grading.vignette,
                1.0 / size[0].max(1) as f32,
                1.0 / size[1].max(1) as f32,
                debug_bypass,
            ],
            // Game time only for an effect that reads it, so a still view
            // keeps its packet and its image.
            [
                if self
                    .screen_color()
                    .is_some_and(PreparedScreenColor::uses_time)
                {
                    self.post_extras.seconds()
                } else {
                    0.
                },
                // A Pixel Size in whole steps reads each drawn pixel once.
                f32::from(u8::from(nearest)),
                0.,
                0.,
            ],
        ];
        let display_changed = display_packet != view.display_packet;
        if display_changed {
            view.invalidate_image();
            queue.write_buffer(
                &view.display_uniform,
                0,
                bytemuck::cast_slice(&display_packet),
            );
            view.display_packet = display_packet;
        }
        let extras_packet = post_extras::packet(
            &post,
            &self.post_extras,
            applied_hdr && effective_mode == ShadingMode::Lit,
            self.size.x / self.size.y,
        );
        if extras_packet.is_some() && r.post_extras.is_none() {
            r.post_extras = Some(post_extras::Shared::new(
                device,
                queue,
                &r.composite_layout,
                r.output_format,
            ));
        }
        if let Some(shared) = &r.post_extras {
            if post_extras::ViewExtras::prepare(
                &mut view.post_extras,
                device,
                queue,
                shared,
                &self.post_extras,
                extras_packet,
            ) {
                view.invalidate_image();
            }
            if let Some(effect) = effect.filter(|_| view.post_extras.is_some()) {
                effect.ensure_extras(
                    device,
                    shared,
                    &r.composite_layout,
                    &r.screen_depth,
                    samples > 1,
                );
            }
        }
        // The depth and camera an effect that reads depth binds.
        if effect_depth {
            let target = view.target.as_ref().expect("target just resized");
            if screen_depth::ViewDepth::prepare(
                &mut view.screen_depth,
                device,
                queue,
                &r.screen_depth,
                &target.depth,
                view.target_allocations,
                target.samples,
                Mat4::from_cols_array(&self.camera_projection),
                Mat4::from_cols_array(&self.camera_view),
            ) {
                view.invalidate_image();
            }
        } else {
            view.screen_depth = None;
        }
        let (instance_count, visible_count) = self.groups.iter().fold((0, 0), |counts, group| {
            (
                counts.0 + group.instances.len(),
                counts.1 + group.visible_range.len(),
            )
        });
        let local_lit = applied_hdr && effective_mode == ShadingMode::Lit;
        let local_probes = local_lit && !self.reflection_probes.is_empty();
        let light_probes = local_lit && !self.light_probes.is_empty();
        let baked_lighting = local_lit && !self.baked_lighting.is_empty();
        // Motion vectors, while motion blur or TAA runs in this view.
        let velocity_rows = self
            .velocity
            .as_ref()
            .filter(|_| motion_active || taa_frame.is_some());
        let color_ranges = if r.occlusion_enabled
            && r.builtin_appearance
            && effective_mode == ShadingMode::Lit
            && self.receipt.0.debugger.is_none()
        {
            occlusion::prepare(
                r,
                &self.groups,
                (self.camera, size),
                instance_count,
                visible_count,
                &device.limits(),
                local_probes || light_probes || baked_lighting || velocity_rows.is_some(),
            )
        } else {
            occlusion::ColorRanges::default()
        };
        let total_instances = instance_count + color_ranges.appended.len();
        r.shapes.hold(
            device,
            queue,
            shape_gpu::shaped(&self.groups).map(|(_, mesh)| mesh),
        );
        view.bind_shapes(r, device);
        view.ensure_instance_capacity(r, device, total_instances);
        view.terrains.prepare(device, queue, &self.groups, |group| {
            group
                .key
                .as_ref()
                .is_some_and(|id| r.meshes.contains_key(id))
        });
        if !self.skin_matrices.is_empty() {
            view.ensure_skin_capacity(r, device, self.skin_matrices.len());
            let mut raw: Vec<[f32; 16]> =
                self.skin_matrices.iter().map(Mat4::to_cols_array).collect();
            for (row, mesh) in shape_gpu::shaped(&self.groups) {
                r.shapes.place(&mut raw[row], mesh);
            }
            queue.write_buffer(&view.skin_matrices, 0, bytemuck::cast_slice(&raw));
        }
        // A custom scene shader without the shapes draws them at rest.
        let resting: Vec<Vec<Instance>> =
            if r.draws_shapes || shape_gpu::shaped(&self.groups).next().is_none() {
                Vec::new()
            } else {
                self.groups
                    .iter()
                    .map(|group| shape_gpu::at_rest(&group.instances))
                    .collect()
            };
        let mut upload_refs: Vec<(&[Instance], u32)> = self
            .groups
            .iter()
            .enumerate()
            .map(|(index, group)| {
                let instances = resting.get(index).unwrap_or(&group.instances);
                (instances.as_slice(), group.range.start)
            })
            .collect();
        if !color_ranges.appended.is_empty() {
            upload_refs.push((&color_ranges.appended, instance_count as u32));
        }
        let (instance_uploads, instance_upload_bytes) =
            view.instance_uploads
                .sync(&upload_refs, total_instances, |offset, bytes| {
                    queue.write_buffer(&view.instances, offset, bytes);
                });
        let lighting_uploaded = view.lighting.prepare(queue, &self.lighting.uniform);
        // Before the shadow passes, which read the same buffer.
        let shared_uploaded = view
            .lighting
            .prepare_shared(queue, &self.lighting.shared_values);
        let mut bakes = ibl_gpu::Bakes::new(device);
        let local_bind_changed = if local_probes {
            let slots = ibl_gpu::IblGpu::prepare_local_maps(
                &mut r.ibl_shared,
                device,
                queue,
                &mut bakes,
                self.context.cumulative_frame_nr(),
                self.reflection_probes.images(),
            );
            view.ibl.local.prepare(
                device,
                queue,
                &self.reflection_probes,
                &slots,
                r,
                &self.groups,
                &self.skin_matrices,
                &color_ranges,
                total_instances,
            )
        } else {
            view.ibl.local.disable()
        };
        let light_bind_changed = if light_probes {
            view.ibl.light.prepare(
                device,
                queue,
                &self.light_probes,
                r,
                &self.groups,
                &self.skin_matrices,
                &color_ranges,
                total_instances,
            )
        } else {
            view.ibl.light.disable()
        };
        let baked_bind_changed = if baked_lighting {
            view.ibl.static_light.prepare(
                device,
                queue,
                &self.baked_lighting,
                &color_ranges,
                total_instances,
            )
        } else {
            view.ibl.static_light.disable()
        };
        let local_variant = LocalVariant {
            reflections: view.ibl.local.enabled,
            light_probes: view.ibl.light.enabled,
            baked_lighting: view.ibl.static_light.enabled,
            light_shapes: applied_hdr && self.lighting.shapes.used,
        };
        if !local_variant.is_plain() {
            r.ensure_local_pipelines(device, samples, local_variant);
        }
        if applied_hdr && self.prepare_surface_shaders(device, r, (samples, local_variant)) {
            self.receipt
                .0
                .pending_surface_shader
                .store(true, std::sync::atomic::Ordering::Release);
        }
        let mirror_key = (samples, local_variant);
        let mirrored = reflection_quality.map(|quality| {
            let (builtins, meshes) = (&r.builtins, &r.meshes);
            let drawn = r.screen_reflections.surfaces.prepare(
                (device, &r.pipeline_layouts[usize::from(samples > 1)]),
                mirror_key,
                post.screen_reflections.roughness_limit,
                &self.groups,
                |group| {
                    ScenePipelines::warm_key(
                        builtins.group_mesh(group, meshes),
                        group.double_sided,
                        group.alpha_mode,
                    )
                },
                &self.context,
            );
            if drawn.pending {
                self.receipt
                    .0
                    .pending_surface_shader
                    .store(true, std::sync::atomic::Ordering::Release);
            }
            screen_reflections::Chosen {
                look: post.screen_reflections,
                quality,
                groups: drawn.groups,
            }
        });
        let mirrors_changed = view.reflections.differs(mirrored.as_ref());
        let fade_lane = (r.builtin_appearance && effective_mode == ShadingMode::Lit).then_some(
            if applied_hdr {
                lod_fade::Lane::Surface {
                    samples,
                    variant: local_variant,
                }
            } else {
                lod_fade::Lane::Legacy { samples }
            },
        );
        lod_fade::prepare(device, r, &self.groups, fade_lane);
        let sky_bind_changed = view.ibl.prepare(
            &mut r.ibl_shared,
            device,
            queue,
            &mut bakes,
            (self.sky, self.fog),
            self.sky_image.as_ref(),
            (
                effective_mode.id() as f32,
                f32::from(u8::from(wireframe_fallback)),
            ),
            &self.lighting.uniform,
            debugger.as_mut(),
        );
        let shapes = &self.lighting.shapes;
        let pages = view.ibl.prepare_pages(
            &mut r.ibl_shared,
            device,
            queue,
            &mut bakes,
            local_variant
                .light_shapes
                .then_some(shapes.cookies.pictures()),
        );
        bakes.submit(queue);
        let rows = shapes.placed(&pages.pictures);
        let shapes_changed =
            view.cluster
                .prepare_shapes(queue, self.lighting.local_lights.len(), &rows)
                || pages.drawn;
        if local_bind_changed
            || light_bind_changed
            || baked_bind_changed
            || sky_bind_changed
            || pages.binding
        {
            view.lighting.rebuild_bind(device, &view.ibl, &view.cluster);
        }
        let lights_2d = (self.lighting.lights_2d.as_deref())
            .filter(|_| r.builtin_appearance && effective_mode == ShadingMode::Lit);
        let lights_2d_changed = lights_2d::prepare(
            device,
            queue,
            r,
            view,
            lights_2d,
            &self.groups,
            lights_2d::Target {
                size,
                format,
                samples,
                view: Mat4::from_cols_array(&self.camera_view),
                fog: applied_hdr,
            },
        );
        // Only the GPU camera and the particle camera take TAA's offset.
        // Culling, picking, occlusion, shadows, clusters, the sky, auto
        // exposure, motion blur, ambient occlusion and depth of field keep
        // the camera without it.
        let taa_plan = taa_frame.map(|frame| {
            view.post.taa.history.plan(
                frame,
                Mat4::from_cols_array(&self.camera),
                Mat4::from_cols_array(&self.camera_projection),
                size,
                post_taa::Content {
                    id: self.taa_content(),
                    changed: instance_uploads > 0
                        || lighting_uploaded
                        || shared_uploaded
                        || display_changed
                        || local_bind_changed
                        || light_bind_changed
                        || sky_bind_changed
                        || shapes_changed
                        || lights_2d_changed
                        || mirrors_changed,
                    live: self
                        .groups
                        .iter()
                        .any(|group| group.binding.render_texture.is_some()),
                },
            )
        });
        if taa_plan.is_none() {
            if taa_chosen {
                view.post.taa.interrupt();
            } else {
                view.post.taa.release();
            }
        }
        let jitter = (taa_plan.map(|plan| plan.jitter))
            .or_else(|| picture.map(accumulate::PictureSample::offset));
        let gpu_camera = jitter.map_or(self.camera, |offset| {
            post_taa::jittered(Mat4::from_cols_array(&self.camera), offset, size).to_cols_array()
        });
        queue.write_buffer(&view.camera, 0, bytemuck::cast_slice(&gpu_camera));
        queue.write_buffer(
            &view.camera,
            64,
            bytemuck::cast_slice(&self.camera_eye_mode),
        );
        // The spare lane beside the wind offsets the pattern of fades.
        let [lean_x, lean_z, turns, _] = self.wind;
        let pattern = match picture {
            // The samples show the whole pattern, so a fade averages out.
            Some(sample) => lod_fade::phase(sample.index()),
            None => taa_plan.map_or(0.0, |_| lod_fade::phase(view.post.taa.history.draw())),
        };
        queue.write_buffer(
            &view.camera,
            80,
            bytemuck::cast_slice(&[lean_x, lean_z, turns, pattern]),
        );
        let velocity_plan =
            match velocity_rows {
                Some(rows) => Some(view.velocity.plan(
                    device,
                    post_velocity::Input {
                        frame: self.motion.expect("motion blur and TAA run on a frame"),
                        view_projection: Mat4::from_cols_array(&self.camera),
                        drawn: Mat4::from_cols_array(&gpu_camera),
                        projection: Mat4::from_cols_array(&self.camera_projection),
                        size,
                        rows,
                        instance_count,
                        appended_sources: &color_ranges.appended_sources,
                        blur: motion_active,
                    },
                    self.groups.iter().enumerate().map(|(index, group)| {
                        post_velocity::DrawnGroup {
                            blended: group.alpha_mode == rot_scene::AlphaMode::Blend,
                            mesh: group.mesh.as_ref(),
                            range: color_ranges.range(index, group),
                        }
                    }),
                )),
                None => {
                    view.velocity.release();
                    None
                }
            };
        // A moving frame puts its history back through this draw's depth,
        // as does a frame that draws motion vectors.
        let depth_read = depth_read
            || taa_plan.is_some_and(|plan| matches!(plan.step, post_taa::Step::Moving { .. }))
            || velocity_plan
                .as_ref()
                .is_some_and(post_velocity::Plan::draws);
        if taa_plan.is_some() && r.taa.is_none() {
            r.taa = Some(post_taa::TaaShared::new(device));
        }
        if underwater.is_some() && r.underwater.is_none() {
            r.underwater = Some(underwater::Shared::new(device));
        }
        if light_shafts.is_some() {
            r.light_shafts
                .get_or_insert_with(|| light_shafts::Shared::new(device))
                .ready(
                    device,
                    light_shafts::Needs {
                        samples,
                        wet: underwater.is_some(),
                        shadows: &r.shadows_shared.layout,
                    },
                );
        }
        let mirrors = match mirrored {
            Some(chosen) => {
                let projection = Mat4::from_cols_array(&self.camera_projection);
                view.reflections.prepare(
                    device,
                    queue,
                    &mut r.screen_reflections,
                    screen_reflections::Request {
                        chosen,
                        view: Mat4::from_cols_array(&self.camera_view),
                        projection: jitter.map_or(projection, |offset| {
                            post_taa::jittered(projection, offset, size)
                        }),
                        size,
                        samples,
                    },
                )
            }
            None => {
                view.reflections.release();
                false
            }
        };
        if flares.is_some() && r.flares.is_none() {
            r.flares = Some(flares::FlareShared::new(device, &r.materials.layout));
        }
        view.lighting
            .ensure_samples(device, &view.ibl, &view.cluster, samples);
        let draw_sky = r.builtin_appearance
            && self.sky.is_some_and(|sky| sky.show_backdrop)
            && matches!(effective_mode, ShadingMode::Lit | ShadingMode::Unlit);
        if draw_sky {
            view.ibl.prepare_sky_draw(
                &mut r.ibl_shared,
                device,
                queue,
                view.lighting.layout(),
                (format, samples),
                (self.inv_camera, self.camera_eye_mode),
            );
        }
        let particles_ready = self.particles.as_ref().is_some_and(|particles| {
            let Some(snapshot) = &particles.snapshot else {
                return false;
            };
            let shared = r.particle_pipelines.get_or_insert_with(|| {
                particles::ParticleGpuShared::new(
                    device,
                    &r.materials.layout,
                    &r.lighting_layouts.layouts,
                )
            });
            let gpu = view
                .particles
                .get_or_insert_with(|| particles::ParticleGpu::new(device, shared));
            let ready = gpu.prepare(
                device,
                queue,
                snapshot,
                particles::Camera::from_view(
                    Mat4::from_cols_array(&self.camera_view),
                    gpu_camera,
                    self.camera_eye_mode,
                ),
            );
            if ready {
                shared.prepare(device, &particles.draws, (format, samples));
            }
            ready
        });
        if let (Some(world_ui), Some(shared)) = (self.world_ui(), &mut r.world_ui) {
            view.world_ui.prepare(
                device,
                queue,
                shared,
                world_ui,
                particles::Camera::from_view(
                    Mat4::from_cols_array(&self.camera_view),
                    gpu_camera,
                    self.camera_eye_mode,
                ),
                (format, samples),
            );
        }
        if self.show_editor_grid {
            if applied_hdr {
                r.editor_grid_hdr.entry(samples).or_insert_with(|| {
                    editor_grid::pipeline(device, &r.camera_layout, format, samples)
                });
            } else {
                r.editor_grid_sdr.get_or_insert_with(|| {
                    editor_grid::pipeline(device, &r.camera_layout, format, samples)
                });
            }
        }
        // Script debug lines: nothing is made until a frame has a piece.
        let debug_upload = self.debug_lines.as_ref().map(|shapes| {
            let shared = r.debug_lines.get_or_insert_with(|| {
                debug_lines::DebugLinesShared::new(device, &r.camera_layout)
            });
            let gpu = view
                .debug_lines
                .get_or_insert_with(|| debug_lines::DebugLinesGpu::new(device, shared));
            gpu.prepare(
                device,
                queue,
                shared,
                shapes,
                (format, samples),
                size,
                output_size[1],
                size[1] as f32 / output_size[1].max(1) as f32,
            )
        });
        let mut debug_drawn = debug_lines::Drawn::default();
        let grid = if !self.show_editor_grid {
            None
        } else if applied_hdr {
            r.editor_grid_hdr.get(&samples)
        } else {
            r.editor_grid_sdr.as_ref()
        };
        // A frame the Frame Debugger captures shares its commands with the
        // debugger's replays, so it is not timed.
        let timestamps = view.timestamps.as_ref().filter(|_| debugger.is_none());
        let slot = timestamps.and_then(|t| t.free().map(|slot| (t, slot)));
        let mut timer = slot.map_or_else(profiler::PassTimer::off, |(t, slot)| t.timer(slot));
        if let Some(shared) = &mut r.particle_pipelines {
            (shared.simulated).begin(self.context.cumulative_frame_nr());
            let snapshot = self.particles.as_ref().and_then(|p| p.snapshot.as_ref());
            if let Some(snapshot) = snapshot.filter(|frame| !frame.gpu.is_empty()) {
                let particles = &mut shared.simulated;
                particles.simulate(device, encoder, snapshot, &mut timer);
                if particles.unfinished() {
                    self.context.request_repaint();
                }
            }
        }
        let captured = debugger.is_some();
        let mut updated_local_lights = if self.lighting.local_shadow_casters.is_empty() {
            Vec::new()
        } else {
            self.lighting.local_lights.clone()
        };
        let shadow = view.shadows.prepare(
            device,
            queue,
            encoder,
            shadow_gpu::Geometry {
                groups: &self.groups,
                meshes: &r.meshes,
                builtins: &r.builtins,
                materials: &r.materials,
                zero_uv: &r.zero_uv,
                default_skin: &r.default_skin,
                skin_matrices: &self.skin_matrices,
                instance_bind: &view.instance_bind,
                masks: Some(&r.shadow_masks),
            },
            shadow_gpu::Request {
                settings: self.shadow,
                direction: Vec3::from_slice(&self.lighting.uniform.direction_to_light[..3]),
                builtin: r.builtin_appearance,
                applied_hdr,
                camera_view: Mat4::from_cols_array(&self.camera_view),
                camera_projection: Mat4::from_cols_array(&self.camera_projection),
                local_casters: &self.lighting.local_shadow_casters,
                context: &self.context,
                shader_time: self.lighting.uniform.ambient[3],
                sun_excluded: self.lighting.uniform.sun_excluded_layers[0],
                wind: self.wind,
                max_sun_size: self.quality.shadow_resolution,
                reach: self.shadow_distance,
            },
            &mut updated_local_lights,
            debugger.as_mut(),
            &mut timer,
        );
        let local_lights_slice = if updated_local_lights.is_empty() {
            &self.lighting.local_lights
        } else {
            &updated_local_lights
        };
        let target = view.target.as_ref().expect("target just resized");
        let dispatched = view.cluster.prepare(
            queue,
            encoder,
            self.cluster_camera,
            target.size,
            local_lights_slice,
            &mut timer,
        );
        if dispatched {
            if let Some(debugger) = &mut debugger {
                let mut event = frame_debugger::Event::new(
                    frame_debugger::Pass::Cluster,
                    frame_debugger::Kind::Dispatch,
                    target.size,
                );
                event.dispatch = Some(ClusterGpu::dispatch_size());
                debugger.event(event);
            }
        }
        let light_draws =
            lights_2d::render(device, encoder, r, view, debugger.as_mut(), &mut timer);
        let pipelines = if use_hw_wireframe {
            if applied_hdr {
                &r.wireframe_hdr[&samples]
            } else {
                r.wireframe_sdr.as_ref().expect("wireframe sdr pipeline")
            }
        } else if !local_variant.is_plain() {
            &r.local_pipelines[&(samples, local_variant)]
        } else if applied_hdr {
            &r.hdr_pipelines[&samples]
        } else if effective_mode != ShadingMode::Lit {
            r.debug_sdr.as_ref().expect("debug sdr pipeline")
        } else {
            &r.pipeline
        };
        let mut indexed_draws = 0;
        let mut world_ui_draws = 0;
        let mut color_instances = 0;
        let mut color_indices = 0;
        // A blended draw whose material reads the scene's depth needs the
        // opaque depth stored first: the scene pass splits in two, opaque
        // then blended, and the second keeps the depth attached read-only.
        let split = applied_hdr
            && split_scene_pass(self.groups.iter().map(|group| {
                let reads = group.binding.surface.as_deref().is_some_and(|source| {
                    r.surface_pipelines(pipelines, source)
                        .is_some_and(ScenePipelines::reads_depth)
                });
                (group.alpha_mode, !group.visible_range.is_empty() && reads)
            }));
        // A mirror stands between the opaque draws and the blended ones.
        let split = split || mirrors;
        if split {
            view.lighting
                .scene_depth_bind(device, &view.ibl, &view.cluster, &target.depth);
        }
        view.metrics.lock().expect("metrics lock").scene_passes = 1 + u32::from(split);
        use frame_debugger::replay::{
            bind_scene, bind_scene_lit, draw_grid, draw_mesh_range, ColorOp,
        };
        // Whether the last draw left the 2D lights in the scene lighting's
        // place.
        let lit_bound = std::cell::Cell::new(false);
        let mut draw_group =
            |pass: &mut wgpu::RenderPass<'_>,
             lighting: &wgpu::BindGroup,
             idx: usize,
             color_ops: &mut Option<frame_debugger::Trace<ColorOp>>| {
                let group = &self.groups[idx];
                let range = color_ranges.range(idx, group);
                if range.is_empty() || group.fade.is_leaving() && r.lod_fades.lane.is_none() {
                    return;
                }
                let instances = range.len();
                let drawn = if let Some(lights) = view.lights_for(group) {
                    lit_bound.set(true);
                    lights.draw(pass, r, group, range)
                } else {
                    if lit_bound.take() {
                        bind_scene_lit(pass, view, lighting);
                    }
                    draw_mesh_range(pass, r, pipelines, group, range)
                };
                indexed_draws += drawn.calls;
                color_instances += instances;
                color_indices += u64::from(drawn.indices) * instances as u64;
                if let Some(ops) = color_ops {
                    ops.push(ColorOp::Mesh(idx));
                }
            };
        for blended_pass in [false, true] {
            if blended_pass && !split {
                break;
            }
            let opaque_pass = !blended_pass;
            if blended_pass && mirrors {
                let surfaces = &r.screen_reflections.surfaces;
                surfaces.record(
                    encoder,
                    (&*r, &*view),
                    mirror_key,
                    &self.groups,
                    |index, group| color_ranges.range(index, group),
                    &mut timer,
                );
                view.reflections.run(
                    device,
                    encoder,
                    &r.screen_reflections,
                    screen_reflections::Scene {
                        samples: target.samples,
                        color: target
                            .color_attachment(self.show_editor_grid, self.background)
                            .view,
                        picture: &target.color,
                        depth: &target.depth,
                    },
                    &mut timer,
                );
            }
            let mut color = target.color_attachment(self.show_editor_grid, self.background);
            if split && opaque_pass {
                // Keep the multisampled colour for the blended pass; it
                // resolves. A mirror reads the opaque picture resolved too.
                if !mirrors {
                    color.resolve_target = None;
                }
                color.ops.store = wgpu::StoreOp::Store;
            } else if blended_pass {
                color.ops.load = wgpu::LoadOp::Load;
            }
            let depth_ops = opaque_pass.then_some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(1.0),
                store: if split || selection || depth_read {
                    wgpu::StoreOp::Store
                } else {
                    wgpu::StoreOp::Discard
                },
            });
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(if blended_pass {
                    "Rot Engine 3D scene, blended over depth"
                } else {
                    "Rot Engine 3D scene"
                }),
                color_attachments: &[Some(color)],
                // The blended pass reads the depth it is attached with.
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &target.depth,
                    depth_ops,
                    stencil_ops: None,
                }),
                // A split scene is one group: the opaque pass's start to
                // the blended pass's end.
                timestamp_writes: timer.render(profiler::GpuPass::Scene),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let lighting = if blended_pass {
                view.lighting
                    .scene_depth_group()
                    .expect("made for a split frame")
            } else {
                &view.lighting.bind
            };
            if opaque_pass {
                bind_scene(&mut pass, view);
                for (index, _) in self
                    .groups
                    .iter()
                    .enumerate()
                    .filter(|(_, g)| g.alpha_mode != rot_scene::AlphaMode::Blend)
                {
                    draw_group(&mut pass, lighting, index, &mut color_ops);
                }
                if draw_sky {
                    view.ibl.render_sky(&mut pass, &view.lighting.bind);
                }
                if let Some(grid) = grid {
                    draw_grid(&mut pass, grid, &view.camera_bind);
                }
                // Keep normal binding order and only append events when armed.
                if let Some(ops) = &mut color_ops {
                    if draw_sky {
                        ops.push(ColorOp::Sky);
                    }
                    if grid.is_some() {
                        ops.push(ColorOp::Grid);
                    }
                }
                if split {
                    continue;
                }
            }
            if let Some(particles) = &self.particles {
                use particles::TransparentDraw;
                let mut mesh_bound = false;
                for draw in &particles.transparent {
                    match *draw {
                        TransparentDraw::Mesh(index) => {
                            if !mesh_bound {
                                bind_scene_lit(&mut pass, view, lighting);
                                mesh_bound = true;
                            }
                            draw_group(&mut pass, lighting, index, &mut color_ops);
                        }
                        TransparentDraw::Particles(index) if particles_ready => {
                            view.particles
                                .as_ref()
                                .expect("prepared particle pipeline")
                                .draw(
                                    &mut pass,
                                    r.particle_pipelines.as_ref().expect("particle pipelines"),
                                    &particles.draws[index],
                                    &r.materials,
                                    lighting,
                                    (format, samples),
                                );
                            if let Some(ops) = &mut color_ops {
                                ops.push(ColorOp::Particles(index));
                            }
                            mesh_bound = false;
                        }
                        TransparentDraw::Particles(_) => {}
                        TransparentDraw::WorldUi(index) => {
                            if r.world_ui.as_ref().is_some_and(|shared| {
                                view.world_ui.draw(
                                    &mut pass,
                                    shared,
                                    index,
                                    lighting,
                                    (format, samples),
                                )
                            }) {
                                world_ui_draws += 1;
                                if let Some(ops) = &mut color_ops {
                                    ops.push(ColorOp::WorldUi(index));
                                }
                            }
                            mesh_bound = false;
                        }
                    }
                }
            } else if self
                .groups
                .iter()
                .any(|g| g.alpha_mode == rot_scene::AlphaMode::Blend)
            {
                bind_scene_lit(&mut pass, view, lighting);
                for (index, _) in self
                    .groups
                    .iter()
                    .enumerate()
                    .filter(|(_, g)| g.alpha_mode == rot_scene::AlphaMode::Blend)
                {
                    draw_group(&mut pass, lighting, index, &mut color_ops);
                }
            }
            // After every scene draw, before post-processing and Game UI.
            if let (Some(_), Some(gpu), Some(shared)) =
                (debug_upload, &view.debug_lines, &r.debug_lines)
            {
                debug_drawn = gpu.draw(&mut pass, shared, &view.camera_bind, (format, samples));
            }
        }
        let selection_pipelines = if applied_hdr {
            &r.selection_hdr[&samples]
        } else {
            &r.selection_sdr
        };
        if selection {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Rot Engine selection mask"),
                color_attachments: &[Some(target.selection_mask_attachment())],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &target.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: if depth_read {
                            wgpu::StoreOp::Store
                        } else {
                            wgpu::StoreOp::Discard
                        },
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: timer.render(profiler::GpuPass::Selection),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &view.camera_bind, &[]);
            for (group_index, group) in self.groups.iter().enumerate() {
                let visible = &group.instances[..group.visible_range.len()];
                if !visible.iter().any(|instance| instance.response[3] > 0.5) {
                    continue;
                }
                let mesh = frame_debugger::replay::bind_selection(
                    &mut pass,
                    r,
                    selection_pipelines,
                    group,
                );
                let mut cursor = 0;
                while let Some(rel_start) = visible[cursor..]
                    .iter()
                    .position(|instance| instance.response[3] > 0.5)
                {
                    let start = cursor + rel_start;
                    let end = start
                        + visible[start..]
                            .iter()
                            .position(|instance| instance.response[3] <= 0.5)
                            .unwrap_or(visible.len() - start);
                    let range = group.visible_range.start + start as u32
                        ..group.visible_range.start + end as u32;
                    group.draw_in_view(&mut pass, mesh, range.clone());
                    if let Some(draws) = &mut selection_ops {
                        draws.push(frame_debugger::replay::SelectionOp {
                            group: group_index,
                            range,
                        });
                    }
                    cursor = end;
                }
            }
        }
        if let Some(builder) = &mut debugger {
            let replay = frame_debugger::replay::ColorReplay {
                device,
                source: target,
                renderer: r,
                view,
                scene: self,
                pipelines,
                grid,
            };
            let color = color_ops.expect("armed color stream");
            let selection_ops = selection_ops.expect("armed selection stream");
            builder.omitted(color.omitted + selection_ops.omitted);
            let scratch = replay.record(builder, encoder, &color.ops);
            if selection {
                replay.selection(
                    builder,
                    encoder,
                    scratch.as_ref(),
                    selection_pipelines,
                    &selection_ops.ops,
                );
            }
        }
        if let (true, Some(builder), Some((rays, size))) =
            (mirrors, &mut debugger, view.reflections.rays())
        {
            builder.fullscreen(
                device,
                encoder,
                frame_debugger::Pass::Reflections,
                size,
                rays,
                frame_debugger::Preview::Color,
            );
        }
        let velocity = velocity_plan.and_then(|plan| {
            view.velocity.draw(
                device,
                queue,
                encoder,
                &mut r.velocity,
                post_velocity::Scene {
                    groups: &self.groups,
                    builtins: &r.builtins,
                    meshes: &r.meshes,
                    default_skin: &r.default_skin,
                    instances: &view.instances,
                    instance_capacity: total_instances,
                    skin_matrices: &view.skin_matrices,
                    shapes: &r.shapes,
                    depth: &target.depth,
                    samples: target.samples,
                },
                plan,
                debugger.as_mut(),
                &mut timer,
            )
        });
        {
            let effective_post = match effective_mode {
                ShadingMode::Lit => self.post_process.clone(),
                ShadingMode::Ao => self.post_process.clone().map(|mut p| {
                    p.bloom.enabled = false;
                    p.depth_of_field.enabled = false;
                    p.auto_exposure.enabled = false;
                    p.motion_blur.strength = 0.0;
                    p
                }),
                _ => None,
            };
            let target = view.target.as_mut().expect("target just resized");
            let post_out = view.post.prepare(
                device,
                queue,
                encoder,
                target.size,
                target.samples,
                applied_hdr,
                &target.color,
                &target.depth,
                Mat4::from_cols_array(&self.camera_projection),
                effective_post.as_ref(),
                r.taa.as_ref().zip(taa_plan),
                (r.flares.as_ref().zip(flares))
                    .map(|(shared, flares)| (shared, flares, &r.materials)),
                r.underwater.as_ref().zip(underwater),
                (r.light_shafts.as_ref().zip(light_shafts.as_ref())).map(|(shared, shafts)| {
                    let lit = light_shafts::Lit {
                        shadows: view.shadows.bind(),
                        lights: &view.cluster.lights_buffer,
                        pages: view.ibl.lut_view(),
                    };
                    (shared, shafts, lit)
                }),
                post_gpu::SceneChange {
                    signature: self.camera,
                    content: effective_post
                        .as_ref()
                        .filter(|post| post.auto_exposure.enabled)
                        .map_or(0, |_| self.drawn_content()),
                    changed: instance_uploads > 0
                        || lighting_uploaded
                        || sky_bind_changed
                        || lights_2d_changed
                        || display_changed
                        || mirrors_changed
                        || (self.particles.as_ref())
                            .is_some_and(|particles| particles.snapshot.is_some()),
                    motion: self.motion.filter(|frame| frame.blur),
                },
                velocity,
                debugger.as_mut(),
                &mut timer,
            );
            // Auto exposure still adapting, or TAA still settling.
            if post_out.repaint || taa_plan.is_some_and(|plan| plan.repaint) {
                settled = false;
                self.context.request_repaint();
            }
            // The last of a picture's samples shows their average.
            let average = accumulate::draw(
                &mut view.samples,
                device,
                queue,
                encoder,
                picture,
                accumulate::Added {
                    size: target.size,
                    scene: post_out.scene_view.unwrap_or(&target.color),
                    bloom: post_out.bloom_view,
                    occlusion: post_out.ao_view,
                    neutral: r.post_shared.neutral(),
                    bloom_intensity,
                    occluded: ssao_active,
                    hdr: applied_hdr,
                },
            );
            if average.is_some() || post_out.view_generation != target.post_generation {
                let post_out = match average {
                    // Another draw binds its own images again.
                    Some(average) => post_gpu::PostOutputs {
                        scene_view: Some(average),
                        bloom_view: r.post_shared.neutral().1,
                        ao_view: r.post_shared.neutral().0,
                        view_generation: u64::MAX,
                        ..post_out
                    },
                    None => post_out,
                };
                target.rebuild_composite_bind(
                    device,
                    &r.composite_layout,
                    &view.display_uniform,
                    &post_out,
                );
            }
        }
        if let (Some(invocation), Some(builder)) = (&self.receipt.0.debugger, debugger) {
            let target = view.target.as_ref().expect("target just resized");
            let (pipeline, groups) = composite_draw(r, effect, view, None);
            builder.finish(
                device,
                encoder,
                pipeline,
                &target.bind,
                groups,
                invocation,
                &self.context,
            );
        }
        let timing = slot.is_some_and(|(timestamps, slot)| {
            let metrics = view.metrics.clone();
            let period = f64::from(queue.get_timestamp_period());
            let record = view.metrics.lock().expect("metrics lock").frames >= 10;
            let profile = self.receipt.0.profiler.clone();
            timestamps.resolve(slot, timer, encoder, move |read| {
                let Some((values, layout)) = read else {
                    if let Some(profile) = profile {
                        profile.complete(None, Default::default());
                    }
                    return;
                };
                let durations = profiler::scene_span(values, layout, period);
                if let Some(profile) = profile {
                    profile.complete(
                        durations.map(|(total, _, _)| total),
                        profiler::pass_times(values, layout, period),
                    );
                }
                if let Some((total, color, depth)) = durations {
                    let mut m = metrics.lock().expect("metrics lock");
                    m.last_gpu_scene_us = Some(total);
                    if record && m.gpu_scene_us.len() < MAX_SAMPLES {
                        m.gpu_scene_us.push(total);
                        m.gpu_color_us.push(color);
                        m.gpu_shadow_us.push(depth);
                    }
                }
            })
        });
        let mut metrics = view.metrics.lock().expect("metrics lock");
        metrics.frames += 1;
        if metrics.frames > 10 && metrics.cpu_prepare_us.len() < MAX_SAMPLES {
            metrics
                .cpu_prepare_us
                .push(self.cpu_us + start.elapsed().as_secs_f64() * 1.0e6);
        }
        if let Some(us) = color_ranges.cpu_us {
            if metrics.frames > 10 && metrics.occlusion_us.len() < MAX_SAMPLES {
                metrics.occlusion_us.push(us);
            }
        }
        if lighting_uploaded {
            metrics.lighting_uploads += 1;
            metrics.lighting_upload_bytes += LIGHTING_BYTES;
        }
        settled &= !shadow.pending
            && !self
                .receipt
                .0
                .pending_surface_shader
                .load(std::sync::atomic::Ordering::Acquire);
        view.still = still.filter(|_| settled);
        metrics.shadow_status = shadow.status;
        metrics.shadow_pending = shadow.pending;
        metrics.particles_pending =
            (r.particle_pipelines.as_ref()).is_some_and(|shared| shared.simulated.unfinished());
        metrics.shadow_requested_map_size = shadow.requested_size;
        metrics.shadow_applied_map_size = if shadow.rendered { shadow.map_size } else { 0 };
        metrics.shadow_map_size = shadow.map_size;
        metrics.shadow_map_bytes = shadow.live_bytes;
        metrics.shadow_retiring_bytes = shadow.retiring_bytes;
        metrics.shadow_allocations = shadow.allocations;
        metrics.shadow_passes = shadow.passes;
        metrics.shadow_uniform_uploads = shadow.uniform_uploads;
        metrics.shadow_draw_calls = shadow.draw_calls;
        metrics.shadow_units_per_texel = shadow.units_per_texel;
        metrics.shadow_detail_limited = shadow.detail_limited;
        metrics.shadow_precision_limited = shadow.precision_limited;
        metrics.texture_bytes = r.materials.bytes();
        metrics.debug_line_pieces = debug_drawn.pieces;
        metrics.debug_line_upload_bytes = debug_upload.unwrap_or(0);
        metrics.draw_calls = indexed_draws
            + light_draws
            + debug_drawn.draws
            + usize::from(self.show_editor_grid)
            + world_ui_draws
            + self
                .particles
                .as_ref()
                .filter(|_| particles_ready)
                .map_or(0, |drawn| {
                    drawn.draws.iter().map(particles::Draw::calls).sum()
                });
        metrics.objects = visible_count;
        metrics.reflection_cube_bytes = r.ibl_shared.local.bytes();
        metrics.reflection_bakes = r.ibl_shared.local.bakes;
        metrics.reflection_unavailable = view.ibl.local.unavailable;
        metrics.color_submitted_instances = color_instances;
        metrics.culled_objects = self.culled_objects;
        metrics.occlusion_candidates = color_ranges.candidates;
        metrics.occlusion_culled = color_ranges.culled;
        metrics.color_submitted_indices = color_indices;
        metrics.instance_uploads += instance_uploads;
        metrics.instance_upload_bytes += instance_upload_bytes;
        metrics.last_frame_instance_upload_bytes = instance_upload_bytes;
        metrics.mesh_bytes = r.builtins.bytes()
            + r.zero_uv.size()
            + r.default_tangent.size()
            + r.default_skin.size()
            + r.meshes.values().map(|mesh| mesh.bytes).sum::<u64>();
        metrics.terrain_index_bytes = view.terrains.bytes();
        metrics.instance_capacity_bytes = (view.capacity * size_of::<Instance>()) as u64;
        metrics.target_bytes = format_target_bytes(size, samples, format);
        metrics.sample_count = samples;
        metrics.display_applied_hdr = applied_hdr;
        metrics.display_applied_exposure_stops = if applied_hdr { requested_exposure } else { 0. };
        metrics.target_size = size;
        if let Some(profile) = &self.receipt.0.profiler {
            profile.prepared(
                self.cpu_us + start.elapsed().as_secs_f64() * 1.0e6,
                &metrics,
                timing,
                captured,
            );
        }
        self.receipt
            .encoded(view.generation, view.image_configuration);
        self.prepared
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
    #[cfg(test)]
    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        resources: &egui_wgpu::CallbackResources,
    ) {
        if let Some(resources) = resources.get::<Resources>() {
            self.composite(pass, resources);
        }
    }

    fn composite(&self, pass: &mut wgpu::RenderPass<'static>, r: &Resources) {
        if !self.prepared.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        if let Some(view) = &r.views[self.receipt.view_key().index()] {
            if view.receipt.as_ptr() != Arc::as_ptr(&self.receipt.0)
                || !self
                    .receipt
                    .matches_configuration(view.generation, view.image_configuration)
            {
                return;
            }
            if let Some(target) = view.target.as_ref() {
                let (pipeline, groups) = composite_draw(r, self.screen_color(), view, None);
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &target.bind, &[]);
                set_composite_groups(pass, groups);
                pass.draw(0..3, 0..1);
                if self.receipt.painted() {
                    if let Some(capture) = &self.receipt.0.debugger {
                        capture.submitted(pass, &self.context);
                    }
                    view.retained_image_eligible
                        .store(true, std::sync::atomic::Ordering::Release);
                }
            }
        }
    }
}

/// The composite pipeline for a view and the bind groups it reads after
/// the composite's own: the post effects', while one is on, then the view's
/// depth, for an effect that reads it. `region` is the plain pipeline of a
/// Game camera region, which draws into the presentation target. With
/// every effect off this is the composite as before.
fn composite_draw<'a>(
    r: &'a SharedResources,
    effect: Option<&'a PreparedScreenColor>,
    view: &'a ViewResources,
    region: Option<&'a wgpu::RenderPipeline>,
) -> (&'a wgpu::RenderPipeline, [Option<&'a wgpu::BindGroup>; 2]) {
    let multisampled = view
        .target
        .as_ref()
        .is_some_and(|target| target.samples > 1);
    let depth = view.screen_depth.as_ref().map(|depth| &depth.bind);
    // An effect that reads depth draws only with the view's depth bound.
    let effect = effect.filter(|effect| !effect.uses_depth() || depth.is_some());
    let reads = |effect: &PreparedScreenColor| depth.filter(|_| effect.uses_depth());
    let pick = |(host, other): &'a (wgpu::RenderPipeline, wgpu::RenderPipeline)| {
        if region.is_some() {
            other
        } else {
            host
        }
    };
    let extras = view.post_extras.as_ref().zip(r.post_extras.as_ref());
    match (extras, effect) {
        (Some((extras, _)), Some(effect)) => match effect.extras(multisampled) {
            Some(variant) => (pick(variant), [Some(&extras.bind), reads(effect)]),
            None => (
                pick_effect(effect, multisampled, region),
                [reads(effect), None],
            ),
        },
        (Some((extras, shared)), None) => (
            if region.is_some() {
                &shared.region
            } else {
                &shared.host
            },
            [Some(&extras.bind), None],
        ),
        (None, Some(effect)) => (
            pick_effect(effect, multisampled, region),
            [reads(effect), None],
        ),
        (None, None) => (region.unwrap_or(&r.composite), [None, None]),
    }
}

fn pick_effect<'a>(
    effect: &'a PreparedScreenColor,
    multisampled: bool,
    region: Option<&wgpu::RenderPipeline>,
) -> &'a wgpu::RenderPipeline {
    if region.is_some() {
        effect.region(multisampled)
    } else {
        effect.host(multisampled)
    }
}

/// Set the bind groups [`composite_draw`] chose after the composite's own.
fn set_composite_groups(pass: &mut wgpu::RenderPass<'_>, groups: [Option<&wgpu::BindGroup>; 2]) {
    for (index, group) in groups.into_iter().flatten().enumerate() {
        pass.set_bind_group(1 + index as u32, group, &[]);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn deferred_sdr_view_preserves_letterbox_and_queues_real_draws() {
        use super::*;
        use rot_scene::component_scene::{TransformCameraPose, TransformProjection};

        let render = |scene: Scene, allow_solid, show_grid| {
            let frame = rot_scene::SceneDrawFrame::new(scene, None).with_transform_camera(Some(
                TransformCameraPose {
                    eye: [0., 1., 4.],
                    forward: [0., 0., -1.],
                    up: [0., 1., 0.],
                    projection: TransformProjection::Perspective {
                        vertical_fov_degrees: 45.,
                    },
                    aspect_ratio: Some(1.0),
                    clip: None,
                },
            ));
            let mut result = None;
            let mut output = egui::Context::default().run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(640., 400.),
                    )),
                    ..Default::default()
                },
                |ui| {
                    let mut navigation = NavigationOptions {
                        show_controls: false,
                        show_editor_grid: show_grid,
                        player_view: !show_grid,
                        ..Default::default()
                    };
                    let mut surface = allocate_viewport(ui, frame.scene(), &[], &mut navigation);
                    if allow_solid {
                        surface.allow_solid_sdr();
                    }
                    result = Some(render_viewport_draw_frame(
                        ui,
                        &frame,
                        &[],
                        &BTreeMap::new(),
                        &BTreeMap::new(),
                        &mut navigation,
                        surface,
                    ));
                },
            );
            output.textures_delta.clear();
            (result.unwrap(), output)
        };

        let mut empty = Scene::empty("blank");
        let (eager, _) = render(empty.clone(), false, false);
        assert!(eager.receipt.scene_callback_queued());
        for (background, srgb) in [
            (None, [44, 53, 66]),
            (Some([0.003, 0.18, 0.75]), [10, 118, 225]),
        ] {
            empty.background = background.map(|rgb| rot_scene::BackgroundColor::new(rgb).unwrap());
            let (solid, output) = render(empty.clone(), true, false);
            let content = solid.player_content.unwrap();
            assert!(content.width() < solid.rect.width());
            assert_eq!(solid.player_content, eager.player_content);
            assert_eq!(solid.projection, eager.projection);
            assert!(!solid.receipt.scene_callback_queued());
            assert!(!solid.receipt.is_fresh_painted());
            assert!(output.shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Mesh(mesh)
                    if mesh.calc_bounds() == content && mesh.vertices.iter().all(|vertex|
                        vertex.color == egui::Color32::from_rgb(srgb[0], srgb[1], srgb[2])))
            }));
            assert!(output.shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Rect(rect)
                    if rect.rect == solid.rect && rect.fill == egui::Color32::BLACK)
            }));
        }

        assert!(render(empty.clone(), true, true)
            .0
            .receipt
            .scene_callback_queued());
        empty.display = rot_scene::DisplayProfile::surface_hdr();
        assert!(render(empty, true, false).0.receipt.scene_callback_queued());

        // A built-in cube has neither a mesh asset nor a primitive override.
        let mut drawable = Scene::demo();
        drawable.objects.truncate(1);
        assert!(render(drawable, true, false)
            .0
            .receipt
            .scene_callback_queued());
    }

    #[test]
    fn narrow_viewport_overlay_wraps_clear_of_orientation_gizmo() {
        use super::*;

        let scene = Scene::empty("overlay-wrap");
        let allocate_at = |width: f32, height: f32| {
            let mut surface = None;
            let mut output = egui::Context::default().run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, height),
                    )),
                    ..Default::default()
                },
                |ui| {
                    let mut navigation = NavigationOptions {
                        show_controls: true,
                        ..Default::default()
                    };
                    surface = Some(allocate_viewport(ui, &scene, &[], &mut navigation));
                },
            );
            output.textures_delta.clear();
            surface.unwrap()
        };

        let wide = allocate_at(900.0, 600.0);
        assert!(wide.gizmo.is_some());
        let wide_stats_y = wide.stats_anchor.unwrap().y;
        assert!(
            wide_stats_y < 40.0,
            "expected single-row overlay at wide width, stats_anchor.y={wide_stats_y}"
        );

        let narrow = allocate_at(320.0, 240.0);
        assert!(narrow.gizmo.is_some());
        let narrow_stats_y = narrow.stats_anchor.unwrap().y;
        assert!(
            narrow_stats_y > wide_stats_y + 10.0,
            "expected wrapped overlay row at 320px width, wide={wide_stats_y}, narrow={narrow_stats_y}"
        );
    }

    #[test]
    fn calibrated_camera_centers_physical_content_and_preserves_depth() {
        use super::*;
        use rot_scene::component_scene::{CameraClip, TransformCameraPose, TransformProjection};
        let mut lens = TransformCameraPose {
            eye: [0.; 3],
            forward: [0., 0., -1.],
            up: [0., 1., 0.],
            projection: TransformProjection::Perspective {
                vertical_fov_degrees: 49.,
            },
            aspect_ratio: Some(1.5),
            clip: Some(CameraClip {
                near: 0.35,
                far: Some(21.),
            }),
        };
        assert_eq!(
            camera_content_pixels([1281, 720], lens.aspect_ratio),
            [100, 0, 1080, 720]
        );
        assert_eq!(
            camera_content_pixels([960, 721], lens.aspect_ratio),
            [0, 40, 960, 640]
        );
        let wide = transform_camera_output_projection(lens, [1280, 720]).unwrap();
        let narrow = transform_camera_output_projection(lens, [960, 720]).unwrap();
        assert_eq!(wide.0, narrow.0);
        assert_eq!(wide.1, [100. / 1280., 0., 1080. / 1280., 1.]);
        assert_eq!(narrow.1, [0., 40. / 720., 1., 640. / 720.]);
        let depth = |p: PlayerViewProjection, z: f32| {
            Mat4::from_cols_array_2d(&p.projection)
                .project_point3(Vec3::new(0., 0., -z))
                .z
        };
        assert!(depth(wide.0, 0.35).abs() < 1e-6);
        assert!((depth(wide.0, 21.) - 1.).abs() < 1e-6);
        lens.clip.as_mut().unwrap().far = None;
        let infinite = transform_camera_output_projection(lens, [1280, 720])
            .unwrap()
            .0;
        assert!(depth(infinite, 0.35).abs() < 1e-6);
        assert!((0.999..1.).contains(&depth(infinite, 10000.)));
    }

    #[test]
    fn orthographic_game_camera_shares_parallel_view_and_physical_content() {
        use super::*;
        use rot_scene::component_scene::{CameraClip, TransformCameraPose, TransformProjection};
        let camera = TransformCameraPose {
            eye: [2., 3., 4.],
            forward: [0., 0., -1.],
            up: [0., 1., 0.],
            projection: TransformProjection::Orthographic { vertical_size: 8. },
            aspect_ratio: Some(1.5),
            clip: Some(CameraClip {
                near: 0.5,
                far: Some(32.5),
            }),
        };
        let (view, projection, overlay) = transform_camera_matrices(camera, 16. / 9.).unwrap();
        let eye = Vec3::from_array(camera.eye);
        let project = |matrix: Mat4, x, y, depth: f32| {
            (matrix * view).project_point3(eye + Vec3::new(x, y, -depth))
        };
        for depth in [1., 20.] {
            assert_eq!(project(projection, 0., 4., depth).y, 1.);
            let width =
                project(projection, 1., 0., depth).x - project(projection, -1., 0., depth).x;
            assert!((width - 1. / 3.).abs() < 1e-6);
        }
        assert_eq!(project(projection, 0., 0., 0.5).z, 0.);
        assert_eq!(project(projection, 0., 0., 32.5).z, 1.);
        assert_eq!(project(overlay, 0., 0., 0.5).z, -1.);
        assert_eq!(project(overlay, 0., 0., 32.5).z, 1.);
        assert_eq!(transform_camera_eye_mode(camera), [0., 0., 1., 0.]);
        let narrow = transform_camera_output_projection(camera, [960, 721]).unwrap();
        let wide = transform_camera_output_projection(camera, [1281, 720]).unwrap();
        assert_eq!(narrow.0.projection, wide.0.projection);
        assert_eq!(narrow.1, [0., 40. / 721., 1., 640. / 721.]);
        assert_eq!(wide.1, [100. / 1281., 0., 1080. / 1281., 1.]);
    }

    #[test]
    fn hierarchy_viewport_fit_uses_world_pose_without_editing_locals() {
        let mut scene = Scene::demo();
        scene.objects.truncate(1);
        scene.objects[0].transform.translation = [0.; 3];
        let mut session = rot_scene::Session::new(scene).unwrap();
        session.create_group(0, "assembly", None).unwrap();
        session.reparent(1, "left", Some("assembly")).unwrap();
        session
            .edit(
                2,
                "assembly",
                &rot_scene::Transform {
                    translation: [5., 0., 0.],
                    ..Default::default()
                },
            )
            .unwrap();
        let before = session.snapshot_bytes().unwrap();
        let ctx = egui::Context::default();
        let mut navigation = NavigationOptions::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            viewport_with_navigation(ui, session.scene(), &[], &BTreeMap::new(), &mut navigation);
        });
        output.textures_delta.clear();
        assert_eq!(
            navigation.camera.unwrap().target,
            [5., 0., 0.],
            "real viewport Fit must consume hierarchy world poses"
        );
        assert_eq!(session.snapshot_bytes().unwrap(), before);
    }

    #[test]
    fn frustum_culling_separates_visible_draws_and_offcamera_shadow_casters() {
        let mut scene = Scene::empty("frustum-cull");
        let mut visible = Object::cube("visible", None);
        visible.transform.translation = [0., 0., 0.];
        let mut culled_opaque = Object::cube("culled-opaque", None);
        culled_opaque.transform.translation = [25., 0., 0.];
        let blend_mat = rot_scene::OpaqueMaterial {
            alpha_mode: rot_scene::AlphaMode::Blend,
            opacity: 0.5,
            ..Default::default()
        };
        scene.materials.insert("glass".into(), blend_mat);
        let mut culled_blend = Object::cube("culled-blend", None);
        culled_blend.transform.translation = [-25., 0., 0.];
        culled_blend.material = Some("glass".into());
        scene.objects = vec![visible, culled_opaque, culled_blend];

        let mut camera = Camera {
            distance: 5.0,
            ..Default::default()
        };
        camera.set_preset(ViewPreset::Front);
        let (view, projection, _) = camera.matrices(16. / 9.);
        let draw = DrawScene::from(&scene);
        let PreparedDraws {
            groups: no_shadow_groups,
            culled_objects: culled_no_shadow,
            triangles,
            ..
        } = build_draw_groups::<false>(
            &draw,
            &scene,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &["culled-opaque"],
            true,
            projection * view,
            camera.eye_mode(),
            false,
        );
        assert_eq!(culled_no_shadow, 2);
        assert_eq!(triangles, 12);
        assert_eq!(no_shadow_groups.len(), 1);
        assert_eq!(no_shadow_groups[0].instances.len(), 1);
        assert_eq!(no_shadow_groups[0].range, 0..1);
        assert_eq!(no_shadow_groups[0].visible_range, 0..1);

        let PreparedDraws {
            groups: shadow_groups,
            culled_objects: culled_shadow,
            triangles: triangles_shadow,
            ..
        } = build_draw_groups::<false>(
            &draw,
            &scene,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &["culled-opaque"],
            true,
            projection * view,
            camera.eye_mode(),
            true,
        );
        assert_eq!(culled_shadow, 2);
        assert_eq!(triangles_shadow, 12);
        assert_eq!(shadow_groups.len(), 1);
        assert_eq!(shadow_groups[0].visible_range, 0..1);
        assert_eq!(shadow_groups[0].range, 0..2);
        assert_eq!(shadow_groups[0].instances.len(), 2);
        // Culled selected object must not flag selection highlight in its instance.
        assert_eq!(shadow_groups[0].instances[1].response[3], 0.0);

        let armed = build_draw_groups_for_capture(
            &draw,
            &scene,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &["culled-opaque"],
            true,
            projection * view,
            camera.eye_mode(),
            true,
        );
        assert_eq!(armed.culled_objects, culled_shadow);
        assert_eq!(armed.triangles, triangles_shadow);
        assert_eq!(armed.groups.len(), shadow_groups.len());
        assert_eq!(
            armed.groups[0].visible_range,
            shadow_groups[0].visible_range
        );
        assert_eq!(armed.groups[0].range, shadow_groups[0].range);
        assert_eq!(
            bytemuck::cast_slice::<_, u8>(&armed.groups[0].instances),
            bytemuck::cast_slice::<_, u8>(&shadow_groups[0].instances),
        );
        let sources = armed.debug_sources.unwrap();
        assert_eq!(sources.len(), 2);
        assert_eq!(sources[0].object.as_ref(), scene.objects[0].id);
        assert_eq!(sources[1].object.as_ref(), "culled-opaque");
    }
    use super::*;
    /// The surface shader declares every texture its pipeline layout holds
    /// for the fragment stage. The scene depth binding is the sixteenth:
    /// exactly wgpu's default limit, the one the editor requests.
    #[test]
    fn the_surface_shader_samples_at_most_the_default_texture_limit() {
        for samples in [1, 4] {
            let source = scene_pipeline::with_depth_declaration(surface_shader(), samples);
            let module = wgpu::naga::front::wgsl::parse_str(&source).unwrap();
            let textures: Vec<_> = module
                .global_variables
                .iter()
                .filter(|(_, var)| {
                    matches!(
                        module.types[var.ty].inner,
                        wgpu::naga::TypeInner::Image { .. }
                    )
                })
                .filter_map(|(_, var)| var.binding)
                .map(|binding| (binding.group, binding.binding))
                .collect();
            assert_eq!(
                textures.len() as u32,
                wgpu::Limits::default().max_sampled_textures_per_shader_stage,
                "{textures:?}"
            );
            assert!(textures.contains(&(2, 11)), "the scene depth");
            let multisampled = module.global_variables.iter().any(|(_, var)| {
                matches!(
                    module.types[var.ty].inner,
                    wgpu::naga::TypeInner::Image {
                        class: wgpu::naga::ImageClass::Depth { multi: true },
                        ..
                    }
                )
            });
            assert_eq!(multisampled, samples > 1);
        }
        // The custom-shader starting point has no depth binding to change.
        assert_eq!(
            scene_pipeline::with_depth_declaration(default_shader(), 4),
            default_shader()
        );
    }

    #[test]
    fn only_a_blended_draw_that_reads_depth_splits_the_scene_pass() {
        use rot_scene::AlphaMode::{Blend, Mask, Opaque};
        assert!(!split_scene_pass(std::iter::empty()));
        assert!(!split_scene_pass(
            [(Opaque, false), (Blend, false), (Mask, false)].into_iter()
        ));
        // An opaque or cut-out material that reads depth reads the far value.
        assert!(!split_scene_pass(
            [(Opaque, true), (Mask, true)].into_iter()
        ));
        assert!(split_scene_pass(
            [(Opaque, false), (Blend, true)].into_iter()
        ));
    }

    // Protect the actual Rust/WGSL uniform boundary and direction convention;
    // scene validation alone cannot establish these renderer requirements.
    #[test]
    fn lighting_packet_matches_shader_layout_and_preserves_explicit_modes() {
        use rot_scene::{Ambient, Light, LightKind, Lighting};
        use std::mem::{align_of, offset_of, size_of};
        assert_eq!(size_of::<LightingPacket>(), LIGHTING_BYTES as usize);
        assert_eq!(align_of::<LightingPacket>(), 16);
        assert_eq!(size_of::<lighting_gpu::PointPacket>(), 32);
        let offsets = [
            offset_of!(LightingPacket, mode_counts),
            offset_of!(LightingPacket, ambient),
            offset_of!(LightingPacket, direction_to_light),
            offset_of!(LightingPacket, directional_color_intensity),
            offset_of!(LightingPacket, points),
            offset_of!(LightingPacket, spot_cones),
            offset_of!(LightingPacket, point_excluded_layers),
            offset_of!(LightingPacket, sun_excluded_layers),
        ];
        assert_eq!(offsets, [0, 16, 32, 48, 64, 192, 256, 272]);
        assert_eq!(size_of::<LightingPacket>(), 288);
        let module = wgpu::naga::front::wgsl::parse_str(default_shader())
            .expect("built-in lighting WGSL parses");
        wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .expect("built-in lighting WGSL validates");
        let uniform = module
            .global_variables
            .iter()
            .map(|(_, var)| var)
            .find(|var| {
                var.binding
                    .as_ref()
                    .is_some_and(|binding| binding.group == 2 && binding.binding == 0)
            })
            .unwrap();
        let wgpu::naga::TypeInner::Struct { members, span } = &module.types[uniform.ty].inner
        else {
            panic!("lighting uniform is a struct")
        };
        assert_eq!(*span, LIGHTING_BYTES as u32);
        assert_eq!(
            members
                .iter()
                .map(|member| member.offset as usize)
                .collect::<Vec<_>>(),
            offsets
        );
        assert_eq!(
            size_of::<ibl_gpu::IblUniform>(),
            ibl_gpu::IBL_BYTES as usize
        );
        let surface_module =
            wgpu::naga::front::wgsl::parse_str(surface_shader()).expect("surface WGSL parses");
        let ibl_uniform = surface_module
            .global_variables
            .iter()
            .map(|(_, var)| var)
            .find(|var| {
                var.binding
                    .as_ref()
                    .is_some_and(|binding| binding.group == 2 && binding.binding == 4)
            })
            .unwrap();
        let wgpu::naga::TypeInner::Struct {
            members: ibl_members,
            span: ibl_span,
        } = &surface_module.types[ibl_uniform.ty].inner
        else {
            panic!("ibl uniform is a struct")
        };
        assert_eq!(*ibl_span, ibl_gpu::IBL_BYTES as u32);
        assert_eq!(
            ibl_members
                .iter()
                .map(|member| member.offset as usize)
                .collect::<Vec<_>>(),
            [
                offset_of!(ibl_gpu::IblUniform, params),
                offset_of!(ibl_gpu::IblUniform, zenith),
                offset_of!(ibl_gpu::IblUniform, horizon),
                offset_of!(ibl_gpu::IblUniform, ground),
                offset_of!(ibl_gpu::IblUniform, sun_dir),
                offset_of!(ibl_gpu::IblUniform, sun_color),
                offset_of!(ibl_gpu::IblUniform, sh),
                offset_of!(ibl_gpu::IblUniform, fog_color_mode),
                offset_of!(ibl_gpu::IblUniform, fog_params),
                offset_of!(ibl_gpu::IblUniform, fog_extra),
            ]
        );
        assert_eq!(
            size_of::<cluster_gpu::ClusterParams>(),
            cluster_gpu::CLUSTER_PARAMS_BYTES as usize
        );
        assert_eq!(size_of::<lighting_gpu::LocalLightGpu>(), 64);
        assert_eq!(
            size_of::<shadow_gpu::CsmShadowUniform>(),
            shadow_gpu::CSM_UNIFORM_BYTES as usize
        );
        assert_eq!(size_of::<shadow_gpu::CsmShadowUniform>(), 384);
        assert_eq!(
            size_of::<shadow_gpu::LocalShadowEntry>(),
            shadow_gpu::LOCAL_SHADOW_ENTRY_BYTES as usize
        );
        assert_eq!(size_of::<shadow_gpu::LocalShadowEntry>(), 112);

        // Additive camera/instance ABI protects old custom shaders and verifies
        // that opt-in fragment view data, storage instance layout, and tangents validate.
        assert_eq!(size_of::<Instance>(), 224);
        assert_eq!(offset_of!(Instance, model), 0);
        assert_eq!(offset_of!(Instance, normal), 64);
        assert_eq!(offset_of!(Instance, color), 112);
        assert_eq!(offset_of!(Instance, base_color), 128);
        assert_eq!(offset_of!(Instance, response), 144);
        assert_eq!(offset_of!(Instance, emission_color), 160);
        assert_eq!(offset_of!(Instance, uv_transform), 176);
        assert_eq!(offset_of!(Instance, pbr_params), 192);
        assert_eq!(offset_of!(Instance, pbr_maps), 208);
        let expected_instance_offsets =
            [0, 16, 32, 48, 64, 80, 96, 112, 128, 144, 160, 176, 192, 208];
        for (name, source) in [
            ("scene", default_shader()),
            ("surface", surface_shader()),
            ("shadow_depth", include_str!("shadow_depth.wgsl")),
            ("shadow_depth_mask", include_str!("shadow_depth_mask.wgsl")),
            ("selection_mask", include_str!("selection_mask.wgsl")),
            ("post_velocity", include_str!("post_velocity.wgsl")),
            (
                "example_scene",
                include_str!("../../../examples/content/scene.wgsl"),
            ),
            ("composite", include_str!("composite.wgsl")),
            ("sky", include_str!("sky.wgsl")),
            ("ibl_bake", include_str!("ibl_bake.wgsl")),
            ("post_ssao", include_str!("post_ssao.wgsl")),
            ("post_bloom", include_str!("post_bloom.wgsl")),
            ("post_dof", include_str!("post_dof.wgsl")),
            ("post_exposure", include_str!("post_exposure.wgsl")),
        ] {
            let module = wgpu::naga::front::wgsl::parse_str(source)
                .unwrap_or_else(|e| panic!("{name} WGSL parses: {e:?}"));
            wgpu::naga::valid::Validator::new(
                wgpu::naga::valid::ValidationFlags::all(),
                wgpu::naga::valid::Capabilities::all(),
            )
            .validate(&module)
            .unwrap_or_else(|e| panic!("{name} WGSL validates: {e:?}"));
            if !matches!(
                name,
                "composite"
                    | "sky"
                    | "ibl_bake"
                    | "post_ssao"
                    | "post_bloom"
                    | "post_dof"
                    | "post_exposure"
            ) {
                let (_, instance_ty) = module
                    .types
                    .iter()
                    .find(|(_, ty)| ty.name.as_deref() == Some("Instance"))
                    .unwrap_or_else(|| panic!("{name} declares struct Instance"));
                let wgpu::naga::TypeInner::Struct { members, span } = &instance_ty.inner else {
                    panic!("{name} Instance must be a struct");
                };
                assert_eq!(
                    *span,
                    size_of::<Instance>() as u32,
                    "{name} Instance byte span mismatch"
                );
                assert_eq!(
                    members.iter().map(|m| m.offset).collect::<Vec<_>>(),
                    expected_instance_offsets,
                    "{name} Instance member offsets mismatch"
                );
            }
        }
        for primitive in rot_scene::Primitive::ALL {
            let mesh = builtin_mesh(primitive);
            assert!(
                mesh.has_complete_tangents(),
                "{primitive:?} must ship complete tangents"
            );
            for t in mesh.tangents.as_ref().unwrap() {
                let len = Vec3::from_slice(&t[..3]).length();
                assert!((len - 1.0).abs() < 1e-4, "{primitive:?} tangent len {len}");
                assert!(t[3] == 1.0 || t[3] == -1.0);
            }
        }
        let module = wgpu::naga::front::wgsl::parse_str(surface_shader()).unwrap();
        let uniform = module
            .global_variables
            .iter()
            .map(|(_, var)| var)
            .find(|var| {
                var.binding
                    .as_ref()
                    .is_some_and(|b| b.group == 0 && b.binding == 0)
            })
            .unwrap();
        let wgpu::naga::TypeInner::Struct { members, span } = &module.types[uniform.ty].inner
        else {
            panic!("surface camera is a struct")
        };
        // The view-projection, the eye and the wind Foliage sways in.
        assert_eq!(*span, 96);
        assert_eq!(
            members.iter().map(|m| m.offset).collect::<Vec<_>>(),
            [0, 64, 80]
        );
        let camera = Camera::fit(&Scene::demo(), &BTreeMap::new(), 1.0).unwrap();
        let eye = camera.eye_mode();
        assert_eq!(eye[3], 1.);
        assert!(Vec3::from_slice(&eye[..3])
            .abs_diff_eq(camera.target + camera.direction() * camera.distance, 1e-6));
        let orthographic = Camera {
            orthographic: true,
            ..camera
        }
        .eye_mode();
        assert_eq!(orthographic[3], 0.);
        assert!(Vec3::from_slice(&orthographic[..3]).abs_diff_eq(camera.direction(), 1e-6));

        let legacy = LightingPacket::try_pack(&Lighting::Legacy).unwrap();
        assert!(bytemuck::bytes_of(&legacy).iter().all(|byte| *byte == 0));
        let dark = Lighting::Authored {
            ambient: Ambient {
                color: [0.; 3],
                intensity: 0.,
            },
            lights: BTreeMap::new(),
        };
        let dark_packet = LightingPacket::try_pack(&dark).unwrap();
        assert_eq!(dark_packet.mode_counts, [1, 0, 0, 0]);
        assert_eq!(dark_packet.ambient, [0.; 4]);
        assert_ne!(
            bytemuck::bytes_of(&dark_packet),
            bytemuck::bytes_of(&legacy)
        );

        let mut authored = Lighting::authored_default("sun");
        let sun = LightingPacket::try_pack(&authored).unwrap();
        assert_eq!(sun.mode_counts, [1, 0, 1, 0]);
        assert_eq!(sun.ambient, [0.28, 0.28, 0.28, 0.]);
        assert_eq!(sun.directional_color_intensity, [0.72, 0.72, 0.72, 0.]);
        let incoming = Vec3::new(
            sun.direction_to_light[0],
            sun.direction_to_light[1],
            sun.direction_to_light[2],
        );
        assert!(incoming.abs_diff_eq(Vec3::new(0.4, 0.8, 0.6).normalize(), 1e-6));
        let Lighting::Authored { lights, .. } = &mut authored else {
            unreachable!()
        };
        lights.get_mut("sun").unwrap().transform.translation = [10000., -10000., 10000.];
        assert_eq!(
            bytemuck::bytes_of(&sun),
            bytemuck::bytes_of(&LightingPacket::try_pack(&authored).unwrap()),
            "directional translation must not change illumination"
        );
        for (rotation, expected) in [
            ([0., 0., 0.], Vec3::Z),
            ([std::f32::consts::FRAC_PI_2, 0., 0.], -Vec3::Y),
            ([0., std::f32::consts::FRAC_PI_2, 0.], Vec3::X),
            (
                [std::f32::consts::FRAC_PI_2, 0., std::f32::consts::FRAC_PI_2],
                Vec3::X,
            ),
        ] {
            let Lighting::Authored { lights, .. } = &mut authored else {
                unreachable!()
            };
            lights.get_mut("sun").unwrap().transform.rotation = rotation;
            let packet = LightingPacket::try_pack(&authored).unwrap();
            let actual = Vec3::from_slice(&packet.direction_to_light[..3]);
            assert!((actual.length() - 1.).abs() < 1e-6);
            assert!(actual.abs_diff_eq(expected, 1e-6));
        }
        let Lighting::Authored { lights, .. } = &mut authored else {
            unreachable!()
        };
        for i in 0..4 {
            let mut point = Light::point(None);
            point.transform.translation = [10000., -10000., 10000.];
            point.color = [0.25, 0.5, 1.];
            point.intensity = 16.;
            point.kind = LightKind::Point {
                range: if i % 2 == 0 { 0.1 } else { 10000. },
                shadow: Default::default(),
            };
            lights.insert(format!("point{i}"), point);
        }
        let packet = LightingPacket::try_pack(&authored).unwrap();
        assert_eq!(packet.mode_counts, [1, 4, 1, 0]);
        for (index, point) in packet.points.iter().enumerate() {
            assert_eq!(point.color_intensity, [4., 8., 16., 0.]);
            let expected_inverse_range_squared = if index % 2 == 0 { 100. } else { 1e-8 };
            assert!(
                (point.position_inverse_range_squared[3] / expected_inverse_range_squared - 1.)
                    .abs()
                    < 1e-6
            );
            assert!(point
                .position_inverse_range_squared
                .iter()
                .chain(point.color_intensity.iter())
                .all(|x| x.is_finite()));
            assert!(point.position_inverse_range_squared[3] > 0.);
        }
        let Lighting::Authored { lights, .. } = &mut authored else {
            unreachable!()
        };
        lights.get_mut("point0").unwrap().transform.rotation = [1., 2., 3.];
        assert_eq!(
            bytemuck::bytes_of(&packet),
            bytemuck::bytes_of(&LightingPacket::try_pack(&authored).unwrap()),
            "point rotation must not change illumination"
        );
        let Lighting::Authored { lights, .. } = &mut authored else {
            unreachable!()
        };
        lights.values_mut().for_each(|light| light.enabled = false);
        let disabled = LightingPacket::try_pack(&authored).unwrap();
        assert_eq!(disabled.mode_counts, [1, 0, 0, 0]);
        let Lighting::Authored { lights, .. } = &mut authored else {
            unreachable!()
        };
        lights.get_mut("point0").unwrap().intensity = f32::NAN;
        assert!(
            LightingPacket::try_pack(&authored).is_err(),
            "invalid public input must not reach GPU floats or pretend to be legacy"
        );
    }

    // Resized side panels can make the viewport portrait. Fit must keep all
    // transformed corners visible in both projections and preserve view intent.
    #[test]
    fn framing_fits_portrait_and_wide_viewports() {
        let mut scene = Scene::demo();
        scene.objects.truncate(1);
        scene.objects[0].transform.scale = [6.0, 2.0, 3.0];
        scene.objects[0].transform.rotation = [0.2, 0.7, 0.4];
        let meshes = BTreeMap::new();
        for aspect in [0.2, 1.0, 3.0] {
            for preset in [
                ViewPreset::Free,
                ViewPreset::Front,
                ViewPreset::Top,
                ViewPreset::Isometric,
            ] {
                let mut camera = Camera::fit(&scene, &meshes, aspect).unwrap();
                camera.set_preset(preset);
                let (view, projection, _) = camera.matrices(aspect);
                for x in [-0.5, 0.5] {
                    for y in [-0.5, 0.5] {
                        for z in [-0.5, 0.5] {
                            let world =
                                model(&scene.objects[0]).transform_point3(Vec3::new(x, y, z));
                            let projected = (projection * view).project_point3(world);
                            assert!(projected.x.abs() < 1.0 && projected.y.abs() < 1.0);
                            assert!((0.0..=1.0).contains(&projected.z));
                        }
                    }
                }
            }
        }
    }
    // Orthographic and perspective overlays must use matching screen x/y,
    // but their GPU/toolkit clip-depth endpoints differ. Axis views stay finite.
    #[test]
    fn view_presets_orthographic_projection_and_picking_match_overlay_rays() {
        let mut scene = Scene::demo();
        scene.objects.truncate(1);
        scene.objects[0].transform.translation = [1.2, -0.4, 0.7];
        let meshes = BTreeMap::new();
        let mut camera = Camera::fit(&scene, &meshes, 1.0).unwrap();
        for preset in [
            ViewPreset::Front,
            ViewPreset::Back,
            ViewPreset::Left,
            ViewPreset::Right,
            ViewPreset::Top,
            ViewPreset::Bottom,
            ViewPreset::Isometric,
            ViewPreset::Free,
        ] {
            camera.set_preset(preset);
            assert!(camera.state().is_valid());
            let (view, projection, overlay) = camera.matrices(1.6);
            assert!(view.is_finite() && projection.is_finite() && overlay.is_finite());
            let point = Vec3::from(scene.objects[0].transform.translation);
            let gpu = (projection * view).project_point3(point);
            let tool = (overlay * view).project_point3(point);
            assert!((gpu.x - tool.x).abs() < 1e-5 && (gpu.y - tool.y).abs() < 1e-5);
            assert_eq!(
                pick(&scene, &meshes, projection * view, gpu.x, gpu.y),
                Some("left".into())
            );
            for (depth, expected_gpu, expected_tool) in [
                (camera.distance * 0.001, 0.0, -1.0),
                (camera.distance * 100.0, 1.0, 1.0),
            ] {
                let point = Vec3::new(depth * 0.2, depth * (-0.1), -depth);
                let gpu = projection.project_point3(point);
                let tool = overlay.project_point3(point);
                assert!((gpu.z - expected_gpu).abs() < 1e-5);
                assert!((tool.z - expected_tool).abs() < 1e-5);
                assert!((gpu.x - tool.x).abs() < 1e-5 && (gpu.y - tool.y).abs() < 1e-5);
            }
            let old = camera.state();
            camera.frame(Camera::fit(&Scene::demo(), &meshes, 1.0).unwrap());
            assert_eq!(camera.yaw, old.yaw);
            assert_eq!(camera.pitch, old.pitch);
            assert_eq!(camera.orthographic, old.orthographic);
        }
    }

    /// TAA's offset reaches only the GPU camera: clicks near a thin bar's
    /// edges pick the same object, and a host gets the same matrices, with
    /// TAA chosen as with no anti-aliasing.
    #[test]
    fn taa_leaves_picking_on_the_camera_without_offset() {
        let mut bar = Object::cube("bar", None);
        bar.transform.scale = [0.05, 4.0, 0.05];
        let meshes = BTreeMap::new();
        let run = |anti_aliasing| {
            let mut scene = Scene::empty("taa-pick");
            scene.objects.push(bar.clone());
            scene.post_process = Some(rot_scene::PostProcess {
                anti_aliasing,
                ..Default::default()
            });
            let ctx = egui::Context::default();
            let mut navigation = NavigationOptions {
                camera: Some(CameraState {
                    target: [0.0; 3],
                    yaw: 0.0,
                    pitch: 0.0,
                    distance: 5.0,
                    orthographic: false,
                }),
                temporal_aa: true,
                ..Default::default()
            };
            let mut frame = |events: Vec<egui::Event>| {
                let mut result = None;
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        focused: true,
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(800.0, 600.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        let interaction =
                            viewport_with_navigation(ui, &scene, &[], &meshes, &mut navigation);
                        result =
                            Some((interaction.picked, interaction.view, interaction.projection));
                    },
                );
                output.textures_delta.clear();
                result.unwrap()
            };
            frame(Vec::new());
            // Steps of 3/8 of a pixel across the bar, about four pixels
            // wide here, and past both its edges.
            (0..32)
                .map(|step| {
                    let pos = egui::pos2(394.0 + step as f32 * 0.375, 300.0);
                    let button = |pressed| egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    };
                    frame(vec![egui::Event::PointerMoved(pos), button(true)]);
                    let clicked = frame(vec![button(false)]);
                    frame(vec![egui::Event::PointerGone]);
                    clicked
                })
                .collect::<Vec<_>>()
        };
        let (off, taa) = (
            run(rot_scene::AntiAliasing::Off),
            run(rot_scene::AntiAliasing::Taa),
        );
        assert_eq!(off, taa);
        let picked: Vec<bool> = off.iter().map(|(picked, ..)| picked.is_some()).collect();
        assert!(
            picked.contains(&true)
                && picked.first() == Some(&false)
                && picked.last() == Some(&false),
            "the clicks should cross the bar: {picked:?}"
        );
    }

    // S-11: Unity's Scene view mouse scheme, box select, the orientation gizmo
    // and the Stats overlay, driven by in-process egui events.
    #[test]
    fn unity_navigation_box_select_gizmo_and_stats() {
        let mut scene = Scene::demo();
        scene.player_view = Some(rot_scene::PlayerView {
            anchor: rot_scene::PlayerAnchor::Fixed { position: [0.; 3] },
            yaw: 0.,
            pitch: 0.,
            distance: 8.,
            vertical_fov_degrees: 60.,
            confine: None,
        });
        let meshes = BTreeMap::new();
        let front = CameraState {
            target: [0.0; 3],
            yaw: 0.0,
            pitch: 0.0,
            distance: 8.0,
            orthographic: false,
        };
        let ctx = egui::Context::default();
        let mut navigation = NavigationOptions {
            camera: Some(front),
            ..Default::default()
        };
        let frame = |navigation: &mut NavigationOptions,
                     modifiers: egui::Modifiers,
                     events: Vec<egui::Event>| {
            let mut result = None;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    events: (ctx.input(|i| i.modifiers) != modifiers)
                        .then_some(egui::Event::ModifiersChanged(modifiers))
                        .into_iter()
                        .chain(events)
                        .collect(),
                    ..Default::default()
                },
                |ui| {
                    result = Some(
                        viewport_with_navigation(ui, &scene, &[], &meshes, navigation)
                            .box_selection,
                    );
                },
            );
            output.textures_delta.clear();
            (output, result.unwrap())
        };
        let button = |pos, button, pressed, modifiers| egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers,
        };
        // Press, move in two steps (past the drag threshold), release.
        let drag = |navigation: &mut NavigationOptions,
                    which,
                    modifiers,
                    from: egui::Pos2,
                    to: egui::Pos2| {
            frame(
                navigation,
                modifiers,
                vec![
                    egui::Event::PointerMoved(from),
                    button(from, which, true, modifiers),
                ],
            );
            frame(
                navigation,
                modifiers,
                vec![egui::Event::PointerMoved(from.lerp(to, 0.5))],
            );
            frame(navigation, modifiers, vec![egui::Event::PointerMoved(to)]);
            frame(
                navigation,
                modifiers,
                vec![button(to, which, false, modifiers)],
            )
            .1
        };
        let eye = |state: CameraState| {
            let camera = Camera::from_state(state);
            camera.target + camera.direction() * camera.distance
        };
        let (from, to) = (egui::pos2(300.0, 300.0), egui::pos2(360.0, 330.0));

        // From a free view, a mouse drag alone can pass close to a world
        // axis. A subsequent drag must keep the chosen projection even there.
        for (which, modifiers) in [
            (egui::PointerButton::Secondary, egui::Modifiers::NONE),
            (egui::PointerButton::Primary, egui::Modifiers::ALT),
        ] {
            navigation.camera = Some(Camera::default().state());
            navigation.toggle_projection = true;
            frame(&mut navigation, modifiers, vec![]);
            let start = navigation.camera.unwrap();
            assert!(start.orthographic);
            let near_axis = from + egui::vec2(start.yaw / 0.008, -start.pitch / 0.008).round();
            drag(&mut navigation, which, modifiers, from, near_axis);
            let aligned = navigation.camera.unwrap();
            assert!(Camera::from_state(aligned).direction().z > 0.999);
            drag(&mut navigation, which, modifiers, from, to);
            let after = navigation.camera.unwrap();
            assert!(after.orthographic, "ordinary orbit crossed an axis");
            assert_ne!(after.yaw, aligned.yaw);
        }
        navigation.camera = Some(front);

        // Right-drag looks around: the eye stays put and the view turns.
        frame(&mut navigation, egui::Modifiers::NONE, vec![]);
        drag(
            &mut navigation,
            egui::PointerButton::Secondary,
            egui::Modifiers::NONE,
            from,
            to,
        );
        let look = navigation.camera.unwrap();
        assert!(eye(look).abs_diff_eq(eye(front), 1e-4));
        assert_ne!(look.yaw, front.yaw);
        assert_ne!(look.target, front.target);

        // Alt+left-drag orbits around the pivot and selects nothing.
        navigation.camera = Some(front);
        let orbit_box = drag(
            &mut navigation,
            egui::PointerButton::Primary,
            egui::Modifiers::ALT,
            from,
            to,
        );
        let orbit = navigation.camera.unwrap();
        assert_eq!(orbit.target, front.target);
        assert_ne!(orbit.yaw, front.yaw);
        assert_eq!(orbit_box, None);

        // Middle-drag pans without turning.
        navigation.camera = Some(front);
        drag(
            &mut navigation,
            egui::PointerButton::Middle,
            egui::Modifiers::NONE,
            from,
            to,
        );
        let pan = navigation.camera.unwrap();
        assert_eq!((pan.yaw, pan.pitch), (front.yaw, front.pitch));
        assert_ne!(pan.target, front.target);

        // The wheel zooms; with the right button held it changes fly speed.
        let wheel = egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            delta: egui::vec2(0.0, 100.0),
            modifiers: egui::Modifiers::NONE,
        };
        navigation.camera = Some(front);
        for _ in 0..4 {
            frame(
                &mut navigation,
                egui::Modifiers::NONE,
                vec![egui::Event::PointerMoved(from), wheel.clone()],
            );
        }
        assert!(navigation.camera.unwrap().distance < front.distance);
        assert_eq!(navigation.movement_speed, 4.0);
        navigation.camera = Some(front);
        frame(
            &mut navigation,
            egui::Modifiers::NONE,
            vec![button(
                from,
                egui::PointerButton::Secondary,
                true,
                egui::Modifiers::NONE,
            )],
        );
        for _ in 0..4 {
            frame(&mut navigation, egui::Modifiers::NONE, vec![wheel.clone()]);
        }
        frame(
            &mut navigation,
            egui::Modifiers::NONE,
            vec![button(
                from,
                egui::PointerButton::Secondary,
                false,
                egui::Modifiers::NONE,
            )],
        );
        assert_eq!(navigation.camera.unwrap().distance, front.distance);
        assert!(navigation.movement_speed > 4.0);

        // A left-drag box selects exactly what it covers; an empty box clears.
        navigation.camera = Some(front);
        let center_only = drag(
            &mut navigation,
            egui::PointerButton::Primary,
            egui::Modifiers::NONE,
            egui::pos2(330.0, 230.0),
            egui::pos2(470.0, 370.0),
        );
        assert_eq!(center_only, Some(vec!["center".to_string()]));
        let all = drag(
            &mut navigation,
            egui::PointerButton::Primary,
            egui::Modifiers::NONE,
            egui::pos2(100.0, 200.0),
            egui::pos2(700.0, 400.0),
        );
        assert_eq!(all.map(|ids| ids.len()), Some(3));
        let empty = drag(
            &mut navigation,
            egui::PointerButton::Primary,
            egui::Modifiers::NONE,
            egui::pos2(100.0, 450.0),
            egui::pos2(300.0, 550.0),
        );
        assert_eq!(empty, Some(Vec::new()));
        assert_eq!(
            navigation.camera.unwrap(),
            front,
            "box select must not move the camera"
        );
        // While another owner holds the pointer, a drag does not box select.
        navigation.enabled = false;
        let owned = drag(
            &mut navigation,
            egui::PointerButton::Primary,
            egui::Modifiers::NONE,
            egui::pos2(100.0, 200.0),
            egui::pos2(700.0, 400.0),
        );
        assert_eq!(owned, None);
        navigation.enabled = true;

        // The gizmo's Y axis gives the orthographic Top view, and the center
        // explicitly toggles projection.
        let center = egui::pos2(800.0 - 8.0 - GIZMO_RADIUS - 10.0, 8.0 + GIZMO_RADIUS + 10.0);
        let click = |navigation: &mut NavigationOptions, pos, modifiers| {
            frame(navigation, modifiers, vec![egui::Event::PointerMoved(pos)]);
            frame(
                navigation,
                modifiers,
                vec![button(pos, egui::PointerButton::Primary, true, modifiers)],
            );
            frame(
                navigation,
                modifiers,
                vec![button(pos, egui::PointerButton::Primary, false, modifiers)],
            )
            .1
        };
        let y_end = gizmo_axes(Camera::from_state(front), center)
            .into_iter()
            .find(|(preset, ..)| *preset == ViewPreset::Top)
            .unwrap()
            .2;
        assert_eq!(click(&mut navigation, y_end, egui::Modifiers::NONE), None);
        let top = navigation.camera.unwrap();
        assert!((top.pitch - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
        assert!(top.orthographic);
        click(&mut navigation, center, egui::Modifiers::NONE);
        assert!(!navigation.camera.unwrap().orthographic);
        click(&mut navigation, center, egui::Modifiers::NONE);
        assert!(navigation.camera.unwrap().orthographic);
        drag(
            &mut navigation,
            egui::PointerButton::Secondary,
            egui::Modifiers::NONE,
            from,
            to,
        );
        let turned = navigation.camera.unwrap();
        assert!(
            turned.orthographic,
            "right-drag keeps the chosen projection"
        );
        assert_ne!(turned.yaw, top.yaw);
        assert_eq!(
            turned.target, top.target,
            "orthographic right-drag orbits the pivot"
        );

        // Stats: live numbers while open at a few repaints a second, and no
        // repaint loop while closed.
        let idle = |navigation: &mut NavigationOptions| {
            let (output, _) = frame(navigation, egui::Modifiers::NONE, vec![]);
            let text = output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::epaint::Shape::Text(text) => Some(text.galley.job.text.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("\n");
            let delay = output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
            (text, delay)
        };
        frame(
            &mut navigation,
            egui::Modifiers::NONE,
            vec![egui::Event::PointerGone],
        );
        for _ in 0..3 {
            frame(&mut navigation, egui::Modifiers::NONE, vec![]);
        }
        let (text, delay) = idle(&mut navigation);
        assert!(!text.contains("Triangles"));
        assert!(delay > std::time::Duration::from_secs(60), "{delay:?}");
        navigation.show_stats = true;
        navigation.frame_cpu_seconds = Some(0.004);
        idle(&mut navigation);
        let (text, delay) = idle(&mut navigation);
        assert!(text.contains("Triangles") && text.contains("36"), "{text}");
        assert!(text.contains("4.0 ms") && text.contains("250"), "{text}");
        assert!(delay <= std::time::Duration::from_millis(250), "{delay:?}");
        navigation.player_view = true;
        let (text, _) = idle(&mut navigation);
        assert!(text.contains("4.0 ms"), "Stats during editor Play: {text}");
        navigation.show_controls = false;
        let (text, _) = idle(&mut navigation);
        assert!(
            !text.contains("Triangles"),
            "the packaged player has no editor controls"
        );

        navigation.player_view = false;
        navigation.show_controls = true;
        navigation.show_stats = false;
        // Use the preset route for another axis and orbit via Alt+left-drag.
        navigation.view_preset = Some(ViewPreset::Front);
        frame(&mut navigation, egui::Modifiers::NONE, vec![]);
        let axis = navigation.camera.unwrap();
        assert!(axis.orthographic);
        assert_eq!((axis.yaw, axis.pitch), (0.0, 0.0));
        drag(
            &mut navigation,
            egui::PointerButton::Primary,
            egui::Modifiers::ALT,
            from,
            to,
        );
        let turned = navigation.camera.unwrap();
        assert!(
            turned.orthographic,
            "Alt+left-drag keeps the chosen projection"
        );
        assert_ne!(turned.yaw, axis.yaw);
        assert_eq!(turned.target, axis.target);
        drag(
            &mut navigation,
            egui::PointerButton::Middle,
            egui::Modifiers::NONE,
            from,
            to,
        );
        let panned = navigation.camera.unwrap();
        assert!(panned.orthographic);
        assert_ne!(panned.target, turned.target);
        frame(&mut navigation, egui::Modifiers::NONE, vec![wheel]);
        let zoomed = navigation.camera.unwrap();
        assert!(zoomed.orthographic);
        assert!(zoomed.distance < panned.distance);

        navigation.view_preset = Some(ViewPreset::Free);
        frame(&mut navigation, egui::Modifiers::NONE, vec![]);
        assert!(!navigation.camera.unwrap().orthographic);
        navigation.toggle_projection = true;
        frame(&mut navigation, egui::Modifiers::NONE, vec![]);
        assert!(navigation.camera.unwrap().orthographic);
        navigation.reset = true;
        frame(&mut navigation, egui::Modifiers::NONE, vec![]);
        assert!(!navigation.camera.unwrap().orthographic);
    }

    #[test]
    fn shading_mode_parse_and_cycle_cover_all_modes() {
        let mut seen = BTreeSet::new();
        let mut cur = ShadingMode::Lit;
        for _ in 0..ShadingMode::ALL.len() {
            seen.insert(cur);
            assert_eq!(ShadingMode::parse(cur.label()), Some(cur));
            assert_eq!(cur.is_debug(), cur != ShadingMode::Lit);
            cur = cur.next();
        }
        assert_eq!(cur, ShadingMode::Lit);
        assert_eq!(seen.len(), ShadingMode::ALL.len());
    }

    #[test]
    fn viewport_shading_menu_switches_mode_and_preserves_other_controls() {
        let scene = Scene::demo();
        let meshes = BTreeMap::new();
        let ctx = egui::Context::default();
        let mut navigation = NavigationOptions::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 500.0));
        let frame = |navigation: &mut NavigationOptions, events: Vec<egui::Event>| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    viewport_with_navigation(ui, &scene, &[], &meshes, navigation);
                },
            );
            output.textures_delta.clear();
            output
        };
        let label_center = |shapes: &[egui::epaint::ClippedShape], label: &str| {
            shapes.iter().find_map(|s| match &s.shape {
                egui::epaint::Shape::Text(text) if text.galley.job.text == label => Some(
                    s.clip_rect
                        .intersect(egui::Rect::from_min_size(text.pos, text.galley.size()))
                        .center(),
                ),
                _ => None,
            })
        };
        let click = |navigation: &mut NavigationOptions, pos: egui::Pos2| {
            frame(navigation, vec![egui::Event::PointerMoved(pos)]);
            frame(
                navigation,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            frame(
                navigation,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
            frame(navigation, vec![])
        };
        let output = frame(&mut navigation, vec![]);
        let lit_pos = label_center(&output.shapes, "Lit").expect("Lit shading button");
        let output = click(&mut navigation, lit_pos);
        let clusters_pos =
            label_center(&output.shapes, "Clusters").expect("Clusters item inside menu");
        click(&mut navigation, clusters_pos);
        assert_eq!(navigation.shading_mode, ShadingMode::Clusters);
    }

    #[test]
    fn flat_view_ignores_orbit_and_look_but_still_pans_and_zooms() {
        let mut camera = Camera::default();
        camera.set_preset(ViewPreset::Front);
        camera.flat = true;
        let held = camera;
        camera.orbit(egui::vec2(40.0, 25.0));
        camera.look(egui::vec2(-30.0, 12.0));
        assert_eq!((camera.yaw, camera.pitch), (held.yaw, held.pitch));
        assert!(camera.orthographic, "orbit must not leave the axis view");
        assert_eq!(camera.target, held.target);
        camera.navigate(egui::vec2(20.0, 10.0), true, 4.0, 600.0);
        assert_ne!(camera.target, held.target, "pan still moves");
        assert_eq!(camera.target.z, held.target.z);
        camera.zoom(0.5);
        assert!(camera.distance < held.distance, "zoom still works");
        let mut free = held;
        free.flat = false;
        free.orbit(egui::vec2(40.0, 25.0));
        assert_ne!(free.yaw, held.yaw, "the same orbit turns a free camera");
    }

    #[test]
    fn the_2d_toggle_snaps_to_front_and_off_returns_to_the_free_view() {
        let scene = Scene::demo();
        let meshes = BTreeMap::new();
        let ctx = egui::Context::default();
        let mut navigation = NavigationOptions::default();
        let frame = |navigation: &mut NavigationOptions| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    viewport_with_navigation(ui, &scene, &[], &meshes, navigation);
                },
            );
            output.textures_delta.clear();
        };
        frame(&mut navigation);
        let free = navigation.camera.unwrap();
        assert!(!free.orthographic);
        navigation.flat_view = true;
        frame(&mut navigation);
        let flat = navigation.camera.unwrap();
        assert!(flat.orthographic);
        assert_eq!((flat.yaw, flat.pitch), (0.0, 0.0));
        // A preset command cannot leave the plane while it is on.
        navigation.view_preset = Some(ViewPreset::Isometric);
        frame(&mut navigation);
        let held = navigation.camera.unwrap();
        assert_eq!((held.yaw, held.pitch), (0.0, 0.0));
        navigation.flat_view = false;
        frame(&mut navigation);
        let back = navigation.camera.unwrap();
        assert!(!back.orthographic);
        assert_eq!((back.yaw, back.pitch), (free.yaw, free.pitch));
    }

    // Unique UI contract: navigation options frame exact selected content,
    // pan without rotating and gate RMB flight on frontend text/focus ownership.
    #[test]
    fn navigation_frames_selection_and_preserves_camera_when_input_is_owned() {
        let scene = Scene::demo();
        let meshes = BTreeMap::new();
        let selected = Camera::fit_objects(
            DrawScene::from(&scene)
                .objects()
                .filter(|(o, _)| o.id == "right"),
            &meshes,
            1.0,
        )
        .unwrap();
        assert!(selected.target.abs_diff_eq(Vec3::new(2.0, 0.0, 0.0), 1e-5));
        let mut pan = selected;
        pan.navigate(egui::vec2(20.0, 10.0), true, 4.0, 600.0);
        assert_ne!(pan.target, selected.target);
        assert_eq!(pan.yaw, selected.yaw);
        assert_eq!(pan.pitch, selected.pitch);
        let mut orbit = selected;
        orbit.navigate(egui::vec2(20.0, 10.0), false, 4.0, 600.0);
        assert_eq!(orbit.target, selected.target);
        assert_ne!(orbit.yaw, selected.yaw);
        let ctx = egui::Context::default();
        let mut navigation = NavigationOptions {
            frame_selected: true,
            keyboard_enabled: true,
            ..Default::default()
        };
        let frame = |navigation: &mut NavigationOptions, focused, events: Vec<egui::Event>| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    viewport_with_navigation(ui, &scene, &["right"], &meshes, navigation);
                },
            );
            output.textures_delta.clear();
        };
        frame(&mut navigation, true, vec![]);
        let initial = navigation.camera.unwrap();
        assert!(initial.is_valid());
        assert_eq!(initial.target, selected.target.to_array());
        let orthographic = CameraState {
            orthographic: true,
            target: [0.0; 3],
            ..initial
        };
        navigation.camera = Some(orthographic);
        navigation.frame_selected = true;
        frame(&mut navigation, true, vec![]);
        assert_eq!(
            navigation.camera.unwrap(),
            CameraState {
                orthographic: true,
                ..initial
            },
            "Frame Selected refits the pivot without changing the projection or angles"
        );
        navigation.camera = Some(initial);
        let pos = egui::pos2(400.0, 300.0);
        let keys = || {
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Secondary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::Key {
                    key: egui::Key::W,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        };
        frame(&mut navigation, false, keys());
        assert_eq!(navigation.camera.unwrap(), initial);
        navigation.keyboard_enabled = false;
        frame(&mut navigation, true, keys());
        assert_eq!(navigation.camera.unwrap(), initial);
        navigation.keyboard_enabled = true;
        frame(&mut navigation, true, keys());
        assert_ne!(navigation.camera.unwrap().target, initial.target);
        let after = navigation.camera.unwrap();
        navigation.enabled = false;
        navigation.reset = true;
        frame(
            &mut navigation,
            true,
            vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                delta: egui::vec2(0.0, 100.0),
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(navigation.camera.unwrap(), after);
        let invalid = CameraState {
            distance: f32::NAN,
            ..initial
        };
        assert!(!invalid.is_valid());

        // Domain rejection must be atomic after the actual portrait aspect is
        // known, including a raw target that would round back into f32 bounds.
        let draw_fit = |ctx: &egui::Context,
                        scene: &Scene,
                        meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
                        navigation: &mut NavigationOptions,
                        size,
                        events| {
            let mut feedback = (false, None);
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let viewport = viewport_with_navigation(
                        ui,
                        scene,
                        &[scene.objects[0].id.as_str()],
                        meshes,
                        navigation,
                    );
                    feedback = (viewport.fit_attempted, viewport.fit_error);
                },
            );
            output.textures_delta.clear();
            (output, feedback)
        };
        let previous = CameraState {
            target: [1.0, 2.0, 3.0],
            yaw: 0.3,
            pitch: 0.7,
            distance: 8.0,
            orthographic: true,
        };
        for (case, positions, scale, translation, size) in [
            (
                "target",
                [
                    [999_999.0, 0.0, 0.0],
                    [1_000_000.0, 0.0, 0.0],
                    [999_999.0, 1.0, 0.0],
                ],
                [10.0; 3],
                [5.125, 0.0, 0.0],
                egui::vec2(800.0, 600.0),
            ),
            (
                "extent",
                [
                    [-1_000_000.0, 0.0, 0.0],
                    [1_000_000.0, 0.0, 0.0],
                    [0.0, 1.0, 0.0],
                ],
                [1000.0; 3],
                [0.0; 3],
                egui::vec2(800.0, 600.0),
            ),
            (
                "portrait",
                [
                    [-1_000_000.0, 0.0, 0.0],
                    [1_000_000.0, 0.0, 0.0],
                    [0.0, 1.0, 0.0],
                ],
                [1.0; 3],
                [0.0; 3],
                egui::vec2(100.0, 900.0),
            ),
        ] {
            let mut scene = Scene::demo();
            scene.objects.truncate(1);
            scene.objects[0].mesh = Some("fit-source".into());
            scene.objects[0].transform = rot_scene::Transform {
                scale,
                translation,
                ..Default::default()
            };
            scene.validate().unwrap();
            let mesh = rot_assets::Mesh {
                texcoords: None,
                tangents: None,
                skin_joints: None,
                skin_weights: None,
                colors: None,
                indices: vec![0, 1, 2],
                vertices: positions
                    .map(|position| rot_assets::Vertex {
                        position,
                        normal: [0.0, 0.0, 1.0],
                    })
                    .to_vec(),
                shapes: Vec::new(),
                terrain: false,
            };
            rot_assets::validate_mesh(&mesh).unwrap();
            let meshes = BTreeMap::from([("fit-source".into(), Arc::new(mesh))]);
            for (prior, reset) in [
                (Some(previous), false),
                (Some(previous), true),
                (None, true),
            ] {
                let ctx = egui::Context::default();
                let mut navigation = NavigationOptions {
                    camera: prior,
                    reset,
                    frame_selected: !reset,
                    ..Default::default()
                };
                let mut error_visible = false;
                for frame in 0..2 {
                    let (output, feedback) =
                        draw_fit(&ctx, &scene, &meshes, &mut navigation, size, Vec::new());
                    assert_eq!(feedback, (frame == 0, Some(FIT_ERROR)));
                    let camera = navigation
                        .camera
                        .expect("a safe camera must remain installed");
                    assert!(camera.is_valid(), "invalid Fit default for {case}");
                    if let Some(prior) = prior {
                        assert_eq!(
                            camera, prior,
                            "failed Fit must preserve the entire prior view for {case}"
                        );
                    }
                    error_visible |= output.shapes.iter().any(|shape| {
                        matches!(&shape.shape, egui::epaint::Shape::Text(text)
                            if text.galley.job.text.contains("Cannot frame this content")
                            && shape.clip_rect.contains_rect(egui::Rect::from_min_size(text.pos, text.galley.size())))
                    });
                }
                assert!(
                    error_visible,
                    "Fit failure must remain visibly actionable for {case}"
                );
                let before_clear = navigation.camera;
                navigation.clear_fit_error = true;
                let (_, feedback) =
                    draw_fit(&ctx, &scene, &meshes, &mut navigation, size, Vec::new());
                assert_eq!(
                    feedback,
                    (false, None),
                    "frontend success only clears feedback"
                );
                assert!(
                    !navigation.clear_fit_error,
                    "feedback pulse is consumed once"
                );
                assert_eq!(navigation.camera, before_clear);
            }
        }
        // Merely hovering the viewport without wheel input preserves valid
        // boundary cameras exactly, rather than opportunistically changing them.
        for distance in [0.01, 1.0e7] {
            let ctx = egui::Context::default();
            let mut navigation = NavigationOptions {
                camera: Some(CameraState {
                    distance,
                    ..previous
                }),
                ..Default::default()
            };
            let before = navigation.camera;
            draw_fit(
                &ctx,
                &scene,
                &BTreeMap::new(),
                &mut navigation,
                egui::vec2(800.0, 600.0),
                vec![egui::Event::PointerMoved(egui::pos2(400.0, 300.0))],
            );
            assert_eq!(navigation.camera, before);
        }
        // Pan and focused RMB flight are also whole-camera transactions at
        // the domain edge. Neither may store an invalid pose for the next frame.
        for flight in [false, true] {
            let ctx = egui::Context::default();
            let boundary = CameraState {
                target: [1.0e7, 0.0, 0.0],
                yaw: if flight {
                    std::f32::consts::FRAC_PI_2
                } else {
                    0.0
                },
                ..previous
            };
            let mut navigation = NavigationOptions {
                camera: Some(boundary),
                movement_speed: 1000.0,
                keyboard_enabled: true,
                ..Default::default()
            };
            let button = if flight {
                egui::PointerButton::Secondary
            } else {
                egui::PointerButton::Middle
            };
            let mut events = vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ];
            if flight {
                events.push(egui::Event::Key {
                    key: egui::Key::S,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            draw_fit(
                &ctx,
                &scene,
                &BTreeMap::new(),
                &mut navigation,
                egui::vec2(800.0, 600.0),
                events,
            );
            if !flight {
                draw_fit(
                    &ctx,
                    &scene,
                    &BTreeMap::new(),
                    &mut navigation,
                    egui::vec2(800.0, 600.0),
                    vec![egui::Event::PointerMoved(pos - egui::vec2(100.0, 0.0))],
                );
            }
            assert_eq!(
                navigation.camera,
                Some(boundary),
                "invalid {} must preserve the accepted pose",
                if flight { "flight" } else { "pan" }
            );
        }
    }

    #[test]
    fn ray_pick_respects_transforms_and_nearest_depth() {
        let mut scene = Scene::demo();
        scene.objects.truncate(1);
        scene.objects[0].transform.rotation = [
            std::f32::consts::FRAC_PI_2,
            0.0,
            std::f32::consts::FRAC_PI_2,
        ];
        assert!(model(&scene.objects[0])
            .transform_vector3(Vec3::Y)
            .abs_diff_eq(Vec3::Z, 1.0e-5));
        scene.objects[0].transform.translation = [0.0; 3];
        scene.objects[0].transform.rotation = [0.0, 0.7, 0.0];
        scene.objects[0].transform.scale = [2.0, 0.6, 1.0];
        let mut back = scene.objects[0].clone();
        back.id = "back".into();
        back.transform.translation[2] = -3.0;
        scene.objects.push(back);
        let camera = Camera {
            target: Vec3::ZERO,
            yaw: 0.0,
            pitch: 0.0,
            distance: 6.0,
            orthographic: false,
            flat: false,
        };
        let (view, projection, gizmo_projection) = camera.matrices(1.4);
        for (depth, gpu_z, gizmo_z) in [
            (camera.distance * 0.001, 0.0, -1.0),
            (camera.distance * 100.0, 1.0, 1.0),
        ] {
            let point = Vec3::new(depth * 0.2, depth * -0.3, -depth);
            let gpu = projection.project_point3(point);
            let gizmo = gizmo_projection.project_point3(point);
            assert!((gpu.z - gpu_z).abs() < 1.0e-5);
            assert!((gizmo.z - gizmo_z).abs() < 1.0e-5);
            assert!((gpu.x - gizmo.x).abs() < 1.0e-5);
            assert!((gpu.y - gizmo.y).abs() < 1.0e-5);
        }
        let vp = projection * view;
        assert_eq!(
            pick(&scene, &BTreeMap::new(), vp, 0.0, 0.0),
            Some(scene.objects[0].id.clone())
        );
        assert_eq!(pick(&scene, &BTreeMap::new(), vp, 0.95, 0.95), None);
        let rect = egui::Rect::from_min_size(egui::pos2(301.25, 113.5), egui::vec2(840., 600.));
        assert_eq!(
            pick_at(
                &scene,
                &BTreeMap::new(),
                camera.state(),
                rect,
                rect.center()
            ),
            pick(&scene, &BTreeMap::new(), vp, 0., 0.)
        );
        assert_eq!(
            pick_at(
                &scene,
                &BTreeMap::new(),
                camera.state(),
                rect,
                rect.min - egui::vec2(1., 0.)
            ),
            None
        );
        let surface = model(&scene.objects[0]).transform_point3(Vec3::new(0.2, 0.1, 0.5));
        let ndc = vp.project_point3(surface);
        assert!(ndc.x.abs() > 0.05 && ndc.y.abs() > 0.01);
        assert_eq!(
            pick(&scene, &BTreeMap::new(), vp, ndc.x, ndc.y),
            Some(scene.objects[0].id.clone())
        );
        scene.objects.truncate(1);
        scene.objects[0].transform.translation = [0.0, 0.0, -1000.0];
        assert_eq!(
            pick(&scene, &BTreeMap::new(), vp, 0.0, 0.0),
            None,
            "far-clipped geometry cannot be picked"
        );

        // Distances from differently scaled source meshes must remain world
        // distances. Normalizing either local ray reverses this nearest hit.
        let triangle = |unit: f32| {
            Arc::new(rot_assets::Mesh {
                texcoords: None,
                tangents: None,
                skin_joints: None,
                skin_weights: None,
                colors: None,
                vertices: [[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [0.0, 1.0, 0.0]]
                    .map(|point| rot_assets::Vertex {
                        position: point.map(|coordinate| coordinate * unit),
                        normal: [0.0, 0.0, 1.0],
                    })
                    .to_vec(),
                indices: vec![0, 1, 2],
                shapes: Vec::new(),
                terrain: false,
            })
        };
        let mut front = scene.objects[0].clone();
        front.id = "front-source".into();
        front.mesh = Some("large-source".into());
        front.transform.translation = [0.0; 3];
        front.transform.rotation = [0.1, 0.3, 0.2];
        front.transform.scale = [0.002, 0.001, 0.001];
        let mut back = front.clone();
        back.id = "back-source".into();
        back.mesh = Some("small-source".into());
        back.transform.translation = [0.0, 0.0, -3.0];
        back.transform.rotation = [-0.1, -0.2, 0.15];
        back.transform.scale = [500.0, 1000.0, 500.0];
        scene.objects = vec![back, front];
        scene.validate().unwrap();
        let mut meshes = BTreeMap::from([
            ("large-source".into(), triangle(1000.0)),
            ("small-source".into(), triangle(0.001)),
        ]);
        assert_eq!(
            pick(&scene, &meshes, vp, 0.0, 0.0).as_deref(),
            Some("front-source")
        );
        let mut reversed = (*meshes["large-source"]).clone();
        reversed.indices.swap(1, 2);
        meshes.insert("large-source".into(), Arc::new(reversed));
        assert_eq!(
            pick(&scene, &meshes, vp, 0.0, 0.0).as_deref(),
            Some("back-source")
        );
        scene.objects.truncate(1);
        scene.objects[0].transform.rotation = [0.0; 3];
        for z in [-1000.0, 5.9995] {
            scene.objects[0].transform.translation[2] = z;
            assert_eq!(
                pick(&scene, &meshes, vp, 0.0, 0.0),
                None,
                "clip boundary at {z}"
            );
        }

        // A nonzero local slab direction can be tiny after a supported large
        // scale, yet enter the cube before the far clip plane.
        scene.objects[0].mesh = None;
        scene.objects[0].transform.translation = [500.0, 0.0, -300.0];
        scene.objects[0].transform.scale = [1000.0, 1.0, 1000.0];
        let view = Mat4::look_to_rh(
            Vec3::new(-0.0001, 0.0, 6.0),
            Vec3::new(0.000001, 0.0, -1.0).normalize(),
            Vec3::Y,
        );
        assert_eq!(
            pick(&scene, &BTreeMap::new(), projection * view, 0.0, 0.0),
            Some(scene.objects[0].id.clone())
        );
    }
    #[test]
    fn triangular_prism_picking_respects_transformed_gable_corners() {
        let mut scene = Scene::empty("roof");
        let mut object =
            Object::procedural("roof", None, Some(rot_scene::Primitive::TriangularPrism));
        object.transform.translation = [2., 1., -3.];
        object.transform.rotation = [0.15, 0.73, -0.3];
        object.transform.scale = [2.5, 0.6, 1.6];
        let matrix = model(&object);
        scene.objects.push(object);
        let focal = matrix.transform_point3(Vec3::ZERO);
        let up = matrix.transform_vector3(Vec3::Y).normalize();
        let projection = Mat4::orthographic_rh(-2., 2., -2., 2., 0.1, 12.);
        for side in [-1., 1.] {
            let camera = focal + matrix.transform_vector3(Vec3::Z).normalize() * (6. * side);
            let vp = projection * Mat4::look_at_rh(camera, focal, up);
            for (x, y, expected) in [(0.0, 0.35, true), (0.45, 0.35, false), (0.40, -0.4, true)] {
                let ndc = vp.project_point3(matrix.transform_point3(Vec3::new(x, y, 0.)));
                assert_eq!(
                    pick(&scene, &BTreeMap::new(), vp, ndc.x, ndc.y).is_some(),
                    expected
                );
            }
        }
    }

    #[test]
    fn point_fit_refuses_nonfinite_or_out_of_range_pivots() {
        let meshes = BTreeMap::new();
        for point in [DVec3::splat(f64::NAN), DVec3::splat(1.0e8)] {
            assert!(Camera::fit_objects_with_points(
                std::iter::empty(),
                std::iter::once(point),
                &meshes,
                &rot_scene::tilemap::GeneratedMeshes::NONE,
                1.0
            )
            .is_none());
        }
    }

    #[test]
    fn builtin_plane_has_cube_top_uvs_and_picks_only_from_above() {
        use rot_scene::Primitive;

        let mesh = builtin_mesh(Primitive::Plane);
        assert!(Arc::ptr_eq(mesh, builtin_mesh(Primitive::Plane)));
        assert_eq!(mesh.vertices.len(), 4);
        assert_eq!(mesh.indices, [0, 1, 2, 0, 2, 3]);
        let cube = builtin_cube();
        assert_eq!(
            mesh.texcoords.as_ref().unwrap(),
            &cube.texcoords.as_ref().unwrap()[8..12]
        );
        for (vertex, top) in mesh.vertices.iter().zip(&cube.vertices[8..12]) {
            let [x, _, z] = top.position;
            assert_eq!(vertex.position, [x * 10., 0., z * 10.]);
            assert_eq!(vertex.normal, [0., 1., 0.]);
        }
        for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
            let position = |index| Vec3::from(mesh.vertices[index as usize].position);
            assert!(
                (position(b) - position(a))
                    .cross(position(c) - position(a))
                    .y
                    > 0.
            );
        }

        let mut scene = Scene::empty("plane");
        scene
            .objects
            .push(Object::procedural("floor", None, Some(Primitive::Plane)));
        let meshes = BTreeMap::new();
        let fit = Camera::fit(&scene, &meshes, 1.0).unwrap();
        assert_eq!(fit.target, Vec3::ZERO);
        assert!((fit.distance - Vec3::new(10., 0., 10.).length() * 1.5).abs() < 1e-5);
        let projection = Mat4::orthographic_rh(-6., 6., -6., 6., 0.1, 12.);
        for side in [-1., 1.] {
            let vp = projection * Mat4::look_at_rh(Vec3::Y * 6. * side, Vec3::ZERO, Vec3::NEG_Z);
            for (point, inside) in [
                (Vec3::new(4.9, 0., -4.8), true),
                (Vec3::new(5.1, 0., 2.), false),
            ] {
                let ndc = vp.project_point3(point);
                assert_eq!(
                    pick(&scene, &meshes, vp, ndc.x, ndc.y).as_deref(),
                    (inside && side > 0.).then_some("floor")
                );
            }
        }
    }

    #[test]
    fn imported_triangle_controls_pick_and_exact_fit_bounds() {
        for shape in rot_scene::Primitive::ALL
            .into_iter()
            .filter(|shape| *shape != rot_scene::Primitive::Plane)
        {
            let mut builtins = Scene::empty("builtin");
            builtins
                .objects
                .push(Object::procedural("shape", None, Some(shape)));
            let meshes = BTreeMap::new();
            let fit = Camera::fit(&builtins, &meshes, 1.0).unwrap();
            let height = if matches!(
                shape,
                rot_scene::Primitive::Capsule | rot_scene::Primitive::Cylinder
            ) {
                2.0
            } else {
                1.0
            };
            assert!(fit.target.length() < 1.0e-5);
            assert!((fit.distance - Vec3::new(1.0, height, 1.0).length() * 1.5).abs() < 1.0e-5);
            let camera = Camera {
                target: Vec3::ZERO,
                yaw: 0.0,
                pitch: 0.0,
                distance: 6.0,
                orthographic: true,
                flat: false,
            };
            let (view, projection, _) = camera.matrices(1.6);
            let vp = projection * view;
            for (point, expected) in [
                (Vec3::ZERO, true),
                (Vec3::new(0.49, height * 0.49, 0.0), false),
            ] {
                let ndc = vp.project_point3(point);
                assert_eq!(
                    pick(&builtins, &meshes, vp, ndc.x, ndc.y).is_some(),
                    expected || shape == rot_scene::Primitive::Cylinder,
                    "{shape:?}"
                );
            }
        }
        let mut scene = Scene::demo();
        scene.objects.truncate(1);
        let object = &mut scene.objects[0];
        object.mesh = Some("triangle".into());
        object.transform.translation = [0.2, -0.1, -1.0];
        object.transform.rotation = [0.0; 3];
        object.transform.scale = [1.2, 0.8, 1.0];
        let mesh = Arc::new(rot_assets::Mesh {
            texcoords: None,
            tangents: None,
            skin_joints: None,
            skin_weights: None,
            colors: None,
            vertices: [[2.0, -1.0, 0.0], [4.0, -1.0, 0.0], [2.0, 1.0, 0.0]]
                .into_iter()
                .map(|position| rot_assets::Vertex {
                    position,
                    normal: [0.0, 0.0, 1.0],
                })
                .collect(),
            indices: vec![0, 1, 2],
            shapes: Vec::new(),
            terrain: false,
        });
        let meshes = BTreeMap::from([("triangle".into(), mesh)]);
        let camera = Camera::fit(&scene, &meshes, 1.0).unwrap();
        let (view, projection, gizmo_projection) = camera.matrices(1.6);
        let vp = projection * view;
        for (point, hit) in [
            (Vec3::new(2.4, -0.5, 0.0), true),
            (Vec3::new(3.8, 0.8, 0.0), false),
        ] {
            let world = model(&scene.objects[0]).transform_point3(point);
            let ndc = vp.project_point3(world);
            let gizmo_ndc = (gizmo_projection * view).project_point3(world);
            assert!(ndc.x.abs() > 0.05 && ndc.y.abs() > 0.05);
            assert!((ndc.x - gizmo_ndc.x).abs() < 1.0e-5);
            assert!((ndc.y - gizmo_ndc.y).abs() < 1.0e-5);
            assert_eq!(pick(&scene, &meshes, vp, ndc.x, ndc.y).is_some(), hit);
        }
        assert!(camera
            .target
            .abs_diff_eq(Vec3::new(3.8, -0.1, -1.0), 1.0e-5));
        assert!((camera.distance - Vec3::new(2.4, 1.6, 0.0).length() * 1.5).abs() < 1.0e-5);
        let mut unreferenced = (*meshes["triangle"]).clone();
        unreferenced.vertices.push(rot_assets::Vertex {
            position: [20.0, 0.0, 0.0],
            normal: [0.0, 0.0, 1.0],
        });
        let all_vertices = Camera::fit(
            &scene,
            &BTreeMap::from([("triangle".into(), Arc::new(unreferenced))]),
            1.0,
        )
        .unwrap();
        assert!(
            all_vertices
                .target
                .abs_diff_eq(Vec3::new(13.4, -0.1, -1.0), 1.0e-5),
            "Fit retains the existing all-vertex bounds contract"
        );

        // Equivalent accepted source units must pick the same visible surface
        // through the actual f32 view/model matrices used for rendering.
        for unit in [0.001_f32, 1.0, 1000.0] {
            let object = &mut scene.objects[0];
            object.transform.translation = [0.0, 0.0, -1.0];
            object.transform.rotation = [0.15, 0.3, 0.1];
            object.transform.scale = [unit.recip(); 3];
            let mesh = rot_assets::Mesh {
                texcoords: None,
                tangents: None,
                skin_joints: None,
                skin_weights: None,
                colors: None,
                vertices: [[-0.5, -0.5, 0.0], [0.5, -0.5, 0.0], [0.0, 0.5, 0.0]]
                    .map(|point| rot_assets::Vertex {
                        position: point.map(|coordinate| coordinate * unit),
                        normal: [0.0, 0.0, 1.0],
                    })
                    .to_vec(),
                indices: vec![0, 1, 2],
                shapes: Vec::new(),
                terrain: false,
            };
            rot_assets::validate_mesh(&mesh).unwrap();
            let meshes = BTreeMap::from([("triangle".into(), Arc::new(mesh))]);
            scene.validate().unwrap();
            for orthographic in [false, true] {
                let camera = Camera {
                    target: Vec3::ZERO,
                    yaw: 0.0,
                    pitch: 0.0,
                    distance: 6.0,
                    orthographic,
                    flat: false,
                };
                let (view, projection, _) = camera.matrices(1.6);
                let vp = projection * view;
                for (point, hit) in [([0.0, -0.125, 0.0], true), ([0.49, 0.45, 0.0], false)] {
                    let world =
                        model(&scene.objects[0]).transform_point3(Vec3::from_array(point) * unit);
                    let ndc = vp.project_point3(world);
                    assert_eq!(
                        pick(&scene, &meshes, vp, ndc.x, ndc.y).is_some(),
                        hit,
                        "source unit {unit}, orthographic {orthographic}"
                    );
                }
            }
        }
        assert!(
            ray_triangle(DVec3::Z, DVec3::X, DVec3::ZERO, DVec3::X, DVec3::Y, false).is_none(),
            "parallel rays have no front-facing intersection"
        );
        assert!(
            ray_triangle(
                DVec3::Z,
                DVec3::NEG_Z,
                DVec3::ZERO,
                DVec3::X,
                DVec3::X * 2.0,
                true,
            )
            .is_none(),
            "degenerate triangles remain unpickable"
        );
        let back_origin = DVec3::new(0.25, 0.25, -1.0);
        for double_sided in [false, true] {
            assert_eq!(
                ray_triangle(
                    back_origin,
                    DVec3::Z,
                    DVec3::ZERO,
                    DVec3::X,
                    DVec3::Y,
                    double_sided
                ),
                double_sided.then_some(1.0),
            );
        }
        let b = DVec3::new(1.0, 1.0, 0.0);
        let c = DVec3::new(0.0, 1.0, 1.0);
        for delta in [f64::EPSILON, 1.0e-10] {
            let direction = DVec3::new(1.0, 2.0, 1.0 - delta);
            assert!(
                b.dot(direction.cross(c)) > 0.0,
                "fixture has a positive determinant"
            );
            let hit = ray_triangle(
                (b + c) / 3.0 - direction,
                direction,
                DVec3::ZERO,
                b,
                c,
                false,
            );
            if delta == f64::EPSILON {
                assert!(
                    hit.is_none(),
                    "roundoff-ambiguous grazing is conservatively rejected"
                );
            } else {
                assert!(
                    hit.is_some_and(|distance| distance.is_finite() && distance >= 0.0),
                    "a resolved grazing intersection remains pickable"
                );
            }
        }
    }

    #[test]
    fn antialiasing_capabilities_and_target_budget() {
        use wgpu::TextureFormatFeatureFlags as F;
        let both = F::MULTISAMPLE_X2 | F::MULTISAMPLE_X4;
        let resolved = both | F::MULTISAMPLE_RESOLVE;
        for (color, depth, requested, expected) in [
            (resolved, both, 4, 4),
            (resolved, F::MULTISAMPLE_X2, 4, 2),
            (resolved, F::empty(), 4, 1),
            (both, both, 4, 1),
            (resolved, both, 2, 2),
            (resolved, both, 1, 1),
        ] {
            assert_eq!(choose_samples(color, depth, requested), expected);
        }
        // Adapter supporting 1x and 4x (without 2x) must never select 2x when
        // AntiAliasing::Msaa2x is requested; every attachment in the pass and
        // the configured sample limit must agree on the chosen count.
        let one_and_four = F::MULTISAMPLE_X4 | F::MULTISAMPLE_RESOLVE;
        let counts_1_4 = HdrSampleCounts::from_flags(one_and_four, F::MULTISAMPLE_X4, 4);
        assert_eq!(counts_1_4.max(), 4);
        assert_eq!(
            counts_1_4.for_anti_aliasing(Some(rot_scene::AntiAliasing::Msaa4x)),
            4
        );
        assert_eq!(
            counts_1_4.for_anti_aliasing(Some(rot_scene::AntiAliasing::Msaa2x)),
            1
        );
        assert_eq!(
            counts_1_4.for_anti_aliasing(Some(rot_scene::AntiAliasing::Fxaa)),
            1
        );
        assert_eq!(
            counts_1_4.for_anti_aliasing(Some(rot_scene::AntiAliasing::Off)),
            1
        );
        assert_eq!(
            counts_1_4.for_anti_aliasing(Some(rot_scene::AntiAliasing::Taa)),
            1
        );
        assert_eq!(counts_1_4.for_anti_aliasing(None), 4);
        // If any attachment (e.g. selection mask or depth) lacks 2x, 2x is unavailable.
        let mask_without_2x = resolved & one_and_four;
        assert_eq!(
            HdrSampleCounts::from_flags(mask_without_2x, both, 4)
                .for_anti_aliasing(Some(rot_scene::AntiAliasing::Msaa2x)),
            1
        );
        assert_eq!(
            HdrSampleCounts::from_flags(resolved, F::MULTISAMPLE_X4, 4)
                .for_anti_aliasing(Some(rot_scene::AntiAliasing::Msaa2x)),
            1
        );
        // When all attachments support 1x/2x/4x, the configured limit caps selection.
        let counts_all_4 = HdrSampleCounts::from_flags(resolved, both, 4);
        assert_eq!(
            counts_all_4.for_anti_aliasing(Some(rot_scene::AntiAliasing::Msaa2x)),
            2
        );
        assert_eq!(
            counts_all_4.for_anti_aliasing(Some(rot_scene::AntiAliasing::Msaa4x)),
            4
        );
        let counts_all_2 = HdrSampleCounts::from_flags(resolved, both, 2);
        assert_eq!(
            counts_all_2.for_anti_aliasing(Some(rot_scene::AntiAliasing::Msaa4x)),
            2
        );
        assert_eq!(
            counts_all_2.for_anti_aliasing(Some(rot_scene::AntiAliasing::Msaa2x)),
            2
        );
        // 1x/4x-only adapter under a configured limit of 2 must fall back to 1x.
        let counts_1_4_limit_2 = HdrSampleCounts::from_flags(one_and_four, F::MULTISAMPLE_X4, 2);
        assert_eq!(counts_1_4_limit_2.max(), 1);
        assert_eq!(
            counts_1_4_limit_2.for_anti_aliasing(Some(rot_scene::AntiAliasing::Msaa2x)),
            1
        );
        for (samples, bytes_per_pixel) in [(1, 13), (2, 35), (4, 61)] {
            assert_eq!(
                format_target_bytes([1, 1], samples, HDR_COLOR),
                bytes_per_pixel
            );
            for dimensions in [egui::vec2(1100., 760.), egui::vec2(8000., 6000.)] {
                let size = format_target_size(dimensions, 2., 16384, samples, HDR_COLOR);
                assert!(format_target_bytes(size, samples, HDR_COLOR) <= MAX_TARGET_BYTES);
            }
        }
        for (samples, bytes_per_pixel) in [(1, 9), (2, 23), (4, 41)] {
            assert_eq!(target_bytes([1, 1], samples), bytes_per_pixel);
            for (width, height, scale, limit) in [
                (1100.0, 760.0, 1.0, 16384),
                (3840.0, 2160.0, 1.0, 16384),
                (8000.0, 2000.0, 2.0, 4096),
                (2000.0, 8000.0, 2.0, 4096),
                (1.0, 1.0, 1.0, 16384),
                (1.0, 1.0e9, 1.0, 16384),
            ] {
                let size = target_size(egui::vec2(width, height), scale, limit, samples);
                assert!(size.into_iter().all(|v| v > 0 && v <= limit));
                assert!(target_bytes(size, samples) <= MAX_TARGET_BYTES);
                // Rounding may change each physical dimension by less than one pixel.
                let ratio = f64::from(width) / f64::from(height);
                assert!((f64::from(size[0]) - f64::from(size[1]) * ratio).abs() <= ratio.max(1.0));
            }
            assert_eq!(
                target_size(egui::vec2(1100.0, 760.0), 1.0, 16384, samples),
                [1100, 760]
            );
        }
    }

    #[test]
    fn a_fixed_resolution_is_exact_inside_the_limits_and_keeps_its_ratio_beyond_them() {
        use super::*;
        // Inside the limits the target is exactly the size asked for, with
        // any sample count and either colour format.
        for size in [
            [1280, 720],
            [1920, 1080],
            [2560, 1440],
            [3840, 2160],
            [16, 16],
        ] {
            for samples in [1, 4] {
                assert_eq!(fit_fixed_size(size, 16384, samples, COLOR), size);
            }
        }
        assert_eq!(
            fit_fixed_size([1920, 1080], 16384, 4, HDR_COLOR),
            [1920, 1080]
        );
        // Over the byte limit (4096 x 4096 HDR at 4x is about 1 GiB) or the
        // device's edge, the largest size that fits at the same ratio.
        for (size, max_edge, samples, format) in [
            ([4096, 4096], 16384, 4, HDR_COLOR),
            ([4096, 2304], 16384, 4, HDR_COLOR),
            ([3840, 2160], 2048, 1, COLOR),
            ([1080, 4096], 2048, 4, HDR_COLOR),
        ] {
            let fitted = fit_fixed_size(size, max_edge, samples, format);
            assert!(
                fitted[0] < size[0] && fitted[1] < size[1],
                "{size:?} {fitted:?}"
            );
            assert!(fitted.iter().all(|edge| *edge <= max_edge));
            assert!(format_target_bytes(fitted, samples, format) <= MAX_TARGET_BYTES);
            let ratio = f64::from(size[0]) / f64::from(size[1]);
            assert!(
                (f64::from(fitted[0]) - f64::from(fitted[1]) * ratio).abs() <= ratio.max(1.0),
                "{size:?} became {fitted:?}"
            );
        }
        assert_eq!(fit_fixed_size([3840, 2160], 2048, 1, COLOR), [2048, 1152]);
        // The whole view takes the size; a camera that letterboxes its own
        // aspect inside the view takes the same pixels per point.
        let view = egui::Rect::from_min_size(egui::pos2(10., 20.), egui::vec2(640., 360.));
        assert_eq!(fixed_draw_size([1920, 1080], view, view), [1920, 1080]);
        let square = egui::Rect::from_center_size(view.center(), egui::vec2(360., 360.));
        assert_eq!(fixed_draw_size([1920, 1080], view, square), [1080, 1080]);
    }

    /// GPU boundary evidence: run explicitly on a Vulkan-capable host.
    #[test]
    #[ignore = "requires a Vulkan device; root runs for rendering changes"]
    fn shader_rejection_preserves_renderable_pipeline() {
        // Vulkan's wgpu debug callback logs through `log`; without a sink a clean
        // captured stderr would omit driver validation diagnostics entirely.
        struct Diagnostics;
        impl log::Log for Diagnostics {
            fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
                metadata.level() <= log::Level::Warn
            }
            fn log(&self, record: &log::Record<'_>) {
                if self.enabled(record.metadata()) {
                    eprintln!("{} {}: {}", record.level(), record.target(), record.args());
                }
            }
            fn flush(&self) {}
        }
        static DIAGNOSTICS: Diagnostics = Diagnostics;
        // Another probe in the same process may have installed a logger already.
        let _ = log::set_logger(&DIAGNOSTICS);
        log::set_max_level(log::LevelFilter::Warn);
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::VULKAN,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
                .expect("Vulkan adapter");
        let descriptor = wgpu::DeviceDescriptor {
            required_features: adapter.features()
                & (wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES
                    | wgpu::Features::POLYGON_MODE_LINE),
            ..Default::default()
        };
        let (device, queue) =
            pollster::block_on(adapter.request_device(&descriptor)).expect("Vulkan device");
        eprintln!("GPU probe adapter: {:?}", adapter.get_info());
        selection_probe::verify(&device, &queue);
        geometry_probe::verify(&device, &queue);
        mesh_lod::verify_vulkan(&device, &queue);
        mesh_lod::verify_sample(&device, &queue);
        material_probe::verify_cube_material(&device, &queue);
        for samples in [1, 2, 4] {
            if supported_samples(&adapter, &device, samples) != samples {
                eprintln!("GPU probe: {samples}x unsupported; skipped");
                continue;
            }
            let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
            let mut r = Resources::new(&device, &queue, COLOR, samples);
            validated_pipeline(
                &device,
                r.pipeline_layout(samples),
                include_str!("../../../examples/content/scene.wgsl"),
                samples,
            )
            .expect("legacy shader input locations retain their meaning");
            r.materials.prepare(
                &device,
                &queue,
                std::iter::once((&BindingKey::default(), MaterialTextureInputs::default())),
            );
            r.pipeline = validated_pipeline(
                &device,
                r.pipeline_layout(samples),
                default_shader(),
                samples,
            )
            .expect("valid replacement");
            for source in [
                "invalid shader",
                &default_shader().replace("@binding(0)", "@binding(1)"),
                &default_shader().replace("@group(2) @binding(0)", "@group(2) @binding(1)"),
            ] {
                assert!(
                    validated_pipeline(&device, r.pipeline_layout(samples), source, samples)
                        .is_err()
                );
            }
            let camera = Camera::fit(&Scene::demo(), &BTreeMap::new(), 1.0)
                .unwrap()
                .matrices(1.0);
            queue.write_buffer(
                &r.primary().camera,
                0,
                bytemuck::cast_slice(&(camera.1 * camera.0).to_cols_array()),
            );
            let object = Instance {
                model: Mat4::IDENTITY.to_cols_array_2d(),
                normal: [
                    [1.0, 0.0, 0.0, 0.0],
                    [0.0, 1.0, 0.0, 0.0],
                    [0.0, 0.0, 1.0, 0.0],
                ],
                color: [1.0; 4],
                base_color: [1.0, 1.0, 1.0, 0.0],
                response: [0.; 4],
                emission_color: [0.; 4],
                uv_transform: [1., 1., 0., 0.],
                pbr_params: [0.0, 1.0, 1.0, 0.0],
                pbr_maps: [0.0; 4],
            };
            queue.write_buffer(&r.primary().instances, 0, bytemuck::bytes_of(&object));
            // The second submission replaces attachments while prior work may be pending.
            for size in [[32, 32], [67, 41]] {
                assert!(r.resize(
                    &device,
                    &queue,
                    size,
                    COLOR,
                    samples,
                    &egui::Context::default()
                ));
                let target = r.primary().target.as_ref().unwrap();
                let mut encoder = device.create_command_encoder(&Default::default());
                {
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("post-rejection render and resize"),
                        color_attachments: &[Some(target.color_attachment(false, None))],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view: &target.depth,
                            depth_ops: Some(wgpu::Operations {
                                load: wgpu::LoadOp::Clear(1.0),
                                store: wgpu::StoreOp::Discard,
                            }),
                            stencil_ops: None,
                        }),
                        ..Default::default()
                    });
                    pass.set_pipeline(r.pipeline.for_mesh(
                        &r.builtins.cube,
                        false,
                        rot_scene::AlphaMode::Opaque,
                    ));
                    pass.set_bind_group(0, &r.primary().camera_bind, &[]);
                    pass.set_bind_group(1, r.materials.bind(&BindingKey::default()), &[]);
                    pass.set_bind_group(2, &r.primary().lighting.bind, &[]);
                    pass.set_bind_group(3, r.primary().shadows.bind(), &[]);
                    pass.set_vertex_buffer(0, r.builtins.cube.vertices.slice(..));
                    pass.set_vertex_buffer(
                        1,
                        r.builtins.cube.uvs.as_ref().unwrap_or(&r.zero_uv).slice(..),
                    );
                    pass.set_vertex_buffer(
                        2,
                        r.builtins
                            .cube
                            .tangents
                            .as_ref()
                            .unwrap_or(&r.default_tangent)
                            .slice(..),
                    );
                    pass.set_vertex_buffer(3, r.default_skin.slice(..));
                    pass.set_index_buffer(
                        r.builtins.cube.indices.slice(..),
                        wgpu::IndexFormat::Uint32,
                    );
                    pass.draw_indexed(0..r.builtins.cube.count, 0, 0..1);
                }
                queue.submit([encoder.finish()]);
            }
            device
                .poll(wgpu::PollType::wait_indefinitely())
                .expect("prior target fence");
            if samples == 1 {
                material_probe::verify(&device, &queue, &mut r);
                material_probe::verify_lighting(&device, &queue, r);
                if let Some(hdr_samples) = supported_hdr_samples(&adapter, &device, 1) {
                    unlit_probe::verify(&device, &queue, hdr_samples);
                    material_shader_probe::verify(&device, &queue, hdr_samples);
                    material_probe::verify_surface(&device, &queue, hdr_samples);
                } else {
                    eprintln!("GPU probe: HDR format unavailable; surface cases skipped");
                }
            } else {
                drop(r);
            }
            device
                .poll(wgpu::PollType::wait_indefinitely())
                .expect("submitted work");
            assert!(
                pollster::block_on(scope.pop()).is_none(),
                "{samples}x pipeline/target mismatch"
            );
            eprintln!("GPU probe: {samples}x shader rejection, resize and shutdown passed");
        }
    }
}
