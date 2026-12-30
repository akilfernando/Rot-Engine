//! Height maps and clear coats. A material with either draws with its own
//! form of the surface shader, made here from the shared text; a material
//! with neither keeps the shared text and its pipelines.
//!
//! No binding is added. The height map is at binding 9, terrain layer 3's,
//! and the coat's two maps at 7 and 8, the shader textures'; the values are
//! in the fifth parameter vector, which only terrain layers read otherwise.
//! `rot_scene::surface_layers` refuses the materials these would meet in.
use std::borrow::Cow;

use rot_scene::OpaqueMaterial;

pub(crate) use rot_scene::surface_layers::COAT_FUNCTION;
/// Where the coat snippet calls it. `coat` is in scope.
pub(crate) const COAT_HOOK: &str = "// Material coat hook";

/// Which of the two a material's shader has, and which coat maps it reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SurfaceLayers {
    pub height: bool,
    pub coat: bool,
    coat_map: bool,
    coat_roughness_map: bool,
}

/// How a resolved source's closing comment names them.
const MARKS: [&str; 4] = ["+height", "+coat", "+coat-map", "+coat-roughness-map"];

impl SurfaceLayers {
    pub(crate) fn of(material: &OpaqueMaterial) -> Self {
        let coat = material.has_coat()
            || material.terrain_layers.is_empty() && names_coat(material.surface_shader.as_deref());
        Self {
            height: material.has_height(),
            coat,
            coat_map: coat && material.coat_texture.is_some(),
            coat_roughness_map: coat && material.coat_roughness_texture.is_some(),
        }
    }

    fn flags(self) -> [bool; 4] {
        [
            self.height,
            self.coat,
            self.coat_map,
            self.coat_roughness_map,
        ]
    }

    /// The words of a closing comment, each after a space.
    pub(crate) fn comment(self) -> String {
        MARKS
            .iter()
            .zip(self.flags())
            .filter(|(_, on)| *on)
            .map(|(mark, _)| format!(" {mark}"))
            .collect()
    }

    pub(crate) fn read(comment: &str) -> Self {
        let has = |mark: &str| comment.split_ascii_whitespace().any(|part| part == mark);
        let [height, coat, coat_map, coat_roughness_map] = MARKS.map(has);
        Self {
            height,
            coat,
            coat_map,
            coat_roughness_map,
        }
    }

    /// The surface shader, any of its variants, with these in it.
    pub(crate) fn apply(self, surface: &str) -> Cow<'_, str> {
        let mut shader = Cow::Borrowed(surface);
        if self.height {
            shader = Cow::Owned(with_height(shader.into_owned()));
        }
        if self.coat {
            shader = Cow::Owned(self.with_coat(shader.into_owned()));
        }
        shader
    }

    fn with_coat(self, mut shader: String) -> String {
        let area = shader.contains("fn rot_area_light(");
        let brdf = if area {
            "rot_shape_table(0.0, vec2<f32>(nv, coat_roughness) * 64.0)"
        } else {
            "textureSampleLevel(ibl_brdf_lut, ibl_sampler, vec2<f32>(nv, coat_roughness), 0, 0.0)"
        };
        let functions = format!(
            "{}{}fn shade(",
            include_str!("clear_coat.wgsl").replace("ROT_COAT_BRDF", brdf),
            if area {
                include_str!("clear_coat_area.wgsl")
            } else {
                ""
            }
        );
        let map = |on: bool, value: &str, texture: &str, channel: &str| {
            if on {
                format!("    {value} *= textureSampleGrad({texture}, base_color_sampler, v.uv, uv_dx, uv_dy).{channel};\n")
            } else {
                String::new()
            }
        };
        const VIEW: &str = "    let view = safe_unit(camera.eye_mode.xyz - v.world_position * camera.eye_mode.w);\n    let ambient_scale";
        let begin = format!(
            "    let view = safe_unit(camera.eye_mode.xyz - v.world_position * camera.eye_mode.w);\n\
             \x20   var coat = max(material_parameters[4].y, 0.0);\n\
             \x20   var coat_rough = material_parameters[4].z;\n\
             {}{}\
             \x20   {COAT_HOOK}\n\
             \x20   rot_coat_begin(select(0.0, coat, response.x > 0.5), coat_rough, normal, view);\n\
             \x20   emission *= coat_out;\n\
             \x20   let ambient_scale",
            map(self.coat_map, "coat", "terrain_layer1", "r"),
            map(self.coat_roughness_map, "coat_rough", "terrain_layer2", "g"),
        );
        // The lights first: the functions that come after call the plain
        // responses themselves.
        replace(
            &mut shader,
            "direct_response(highlighted, n, view,",
            3,
            "rot_coated_response(highlighted, n, view,",
        );
        if area {
            replace(
                &mut shader,
                "rot_area_light(light, v.world_position, highlighted,",
                1,
                "rot_coated_area_light(light, v.world_position, highlighted,",
            );
        }
        for (anchor, replacement) in [
            (VIEW, begin.as_str()),
            (
                "        ibl_total = k_d * irr * ao + prefiltered * k_s * spec_occ;\n",
                "        ibl_total = k_d * irr * ao * (coat_out * (1.0 - coat_strength * ROT_COAT_AVERAGE)) + prefiltered * k_s * spec_occ * (coat_out * coat_out);\n\
                 \x20       if coat_strength > 0.0 {\n\
                 \x20           ibl_total += rot_coat_reflection(view, local, global_ibl, ao);\n\
                 \x20       }\n",
            ),
            (
                "ambient_albedo * (0.28 * ao)",
                "rot_coated_ambient(ambient_albedo) * (0.28 * ao)",
            ),
            (
                "ambient_albedo * lighting.ambient.rgb",
                "rot_coated_ambient(ambient_albedo) * lighting.ambient.rgb",
            ),
            ("fn shade(", functions.as_str()),
        ] {
            replace(&mut shader, anchor, 1, replacement);
        }
        shader
    }
}

/// Whether a shader's text may declare a coat of its own.
pub(crate) fn names_coat(source: Option<&str>) -> bool {
    source.is_some_and(|source| source.contains(COAT_FUNCTION))
}

fn with_height(mut shader: String) -> String {
    for (anchor, replacement) in [
        (
            "fn shade(",
            concat!(include_str!("height_map.wgsl"), "fn shade("),
        ),
        // Every map and material function reads the moved UV. The mips come
        // from the UV before the move, whose gradients have no steps in them.
        (
            "    // Material position hook\n",
            "    let flat_dx = dpdx(v.uv);\n\
             \x20   let flat_dy = dpdy(v.uv);\n\
             \x20   v.uv += rot_height_shift(v, normal, flat_dx, flat_dy);\n\
             \x20   // Material position hook\n",
        ),
        (
            "textureSample(base_color_texture, base_color_sampler, v.uv)",
            "textureSampleGrad(base_color_texture, base_color_sampler, v.uv, flat_dx, flat_dy)",
        ),
        (
            "    let uv_dx = dpdx(v.uv);\n",
            "    let uv_dx = flat_dx;\n",
        ),
        (
            "    let uv_dy = dpdy(v.uv);\n",
            "    let uv_dy = flat_dy;\n",
        ),
    ] {
        replace(&mut shader, anchor, 1, replacement);
    }
    shader
}

fn replace(shader: &mut String, anchor: &str, count: usize, with: &str) {
    assert_eq!(
        shader.matches(anchor).count(),
        count,
        "the surface shader has {anchor:?}"
    );
    *shader = shader.replace(anchor, with);
}

/// The fifth parameter vector of a material without terrain layers: its
/// height, coat and coat roughness, or nothing for a material without
/// either. Zero is written as minus zero, as a key's zero stands for 1.
pub(crate) fn values(material: &OpaqueMaterial) -> [u32; 3] {
    let layers = SurfaceLayers::of(material);
    if layers == SurfaceLayers::default() {
        return [0; 3];
    }
    [
        if layers.height { material.height } else { 0.0 },
        material.coat,
        material.coat_roughness,
    ]
    .map(|value| if value == 0.0 { -0.0_f32 } else { value }.to_bits())
}

/// The share of even light that passes a material's coat twice, in and out:
/// what a baked bounce keeps. The coat's own reflection is left out of a
/// bake, as every reflection is.
pub(crate) fn bounce_through_coat(material: &OpaqueMaterial) -> f32 {
    // `ROT_COAT_AVERAGE` in clear_coat.wgsl.
    const LOST: f32 = 0.04 + 0.96 / 21.0;
    if material.has_coat() {
        (1.0 - material.coat * LOST).powi(2)
    } else {
        1.0
    }
}

/// The texture ID at material binding 7 + `index` of a material without
/// terrain layers, if it is one of these maps.
pub(crate) fn map(material: &OpaqueMaterial, index: usize) -> Option<&String> {
    let layers = SurfaceLayers::of(material);
    match index {
        0 => material.coat_texture.as_ref().filter(|_| layers.coat),
        1 => material
            .coat_roughness_texture
            .as_ref()
            .filter(|_| layers.coat),
        _ => material.height_texture.as_ref().filter(|_| layers.height),
    }
}

#[cfg(test)]
#[path = "surface_layers_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "surface_layers_probe.rs"]
mod probe;

#[cfg(test)]
#[path = "surface_layers_cost_probe.rs"]
mod cost_probe;
