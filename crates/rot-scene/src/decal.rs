//! A decal: a texture projected onto the opaque surfaces inside a box, such
//! as a painted arrow on uneven ground or a scorch mark across a wall and
//! the crate in front of it. It is drawn after the opaque scene as a blended
//! box whose shader finds the surface behind each pixel, so it needs no
//! geometry of its own.
use crate::component_scene::{Component, ComponentInstance};
use crate::{AlphaMode, MaterialResponse, OpaqueMaterial, SceneError, ShaderTexture};
use crate::{TextureAddress, TextureFilter};
use glam::{DMat4, DVec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock};

/// Projects a texture along the object's local −Y onto its XZ plane, over
/// a box centred on the object.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Decal {
    /// Base Color texture asset; without one the decal shows nothing.
    pub texture: Option<String>,
    /// Multiplies the texture, alpha included.
    pub color: [f32; 4],
    /// The box: width along X, depth of the projection along Y and length
    /// along Z, in scene units before the object's scale.
    pub size: [f32; 3],
    /// The share of the box depth over which the decal fades out at its
    /// far side, and of the turn away from the projection over which it
    /// fades on surfaces facing away. 0 is a hard edge.
    pub fade: f32,
    /// Higher draws over lower, before distance is considered.
    #[serde(skip_serializing_if = "is_zero_order")]
    pub sorting_order: i32,
    /// The project Sorting Layer by ID; layers draw before Sorting Order.
    #[serde(skip_serializing_if = "crate::sorting_layers::is_default_layer")]
    pub sorting_layer: u32,
    /// Normal Map: a Linear data texture asset read across the box's X and
    /// Z as the Base Color texture is, bending the surface the decal lights.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub normal_texture: Option<String>,
    /// How far the Normal Map bends the surface: 0 leaves it flat.
    #[serde(skip_serializing_if = "is_one")]
    pub normal_strength: f32,
    /// How rough the decal is lit: low is glossy, such as a wet patch.
    #[serde(skip_serializing_if = "is_default_roughness")]
    pub roughness: f32,
    /// How metallic the decal is lit.
    #[serde(skip_serializing_if = "is_zero")]
    pub metallic: f32,
}

fn is_zero_order(value: &i32) -> bool {
    *value == 0
}

fn is_one(value: &f32) -> bool {
    *value == 1.0
}

fn is_zero(value: &f32) -> bool {
    *value == 0.0
}

fn is_default_roughness(value: &f32) -> bool {
    *value == Decal::DEFAULT_ROUGHNESS
}

impl Default for Decal {
    fn default() -> Self {
        Self {
            texture: None,
            color: [1.0; 4],
            size: [1.0; 3],
            fade: 0.25,
            sorting_order: 0,
            sorting_layer: 0,
            normal_texture: None,
            normal_strength: 1.0,
            roughness: Decal::DEFAULT_ROUGHNESS,
            metallic: 0.0,
        }
    }
}

/// The engine's own material shader for every decal. The box is the drawn
/// cube, −0.5 to 0.5 in its own space. `position` moves the point lit to
/// the opaque surface behind the box, so the decal is lit and shadowed with
/// that surface; the other functions receive it as `world`. The normal and
/// the texture's gradients come from the neighbouring pixels' surface
/// points, taking on each axis the neighbour nearer this point, so a depth
/// edge does not pull in the far surface's step. The one parameter,
/// `decal`, holds the fade in x and the colour's alpha in y. It is checked
/// by the same rules as a creator's shader, in `rot-render`'s decal tests.
pub const DECAL_SHADER: &str =
    "// Rot Engine decal: texture_a projected along the box's -Y onto its XZ.
// The box is the drawn cube, -0.5..0.5 in its own space. The point lit is the
// opaque surface behind the box; outside the box nothing shows.
// Steps to the neighbouring pixels take, on each axis, the side whose next
// two pixels lie straightest, so an edge between faces or a depth step does
// not bend the normal or blur the texture's mip.
// decal: x the share of the box depth and of the turn away over which it fades, y alpha.
fn position(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {
    return scene_position(world, vec2<f32>(0.0, 0.0));
}
fn alpha(base: f32, uv: vec2<f32>, world: vec3<f32>, decal: vec4<f32>) -> f32 {
    let r1 = scene_position(world, vec2<f32>(1.0, 0.0));
    let l1 = scene_position(world, vec2<f32>(-1.0, 0.0));
    let d1 = scene_position(world, vec2<f32>(0.0, 1.0));
    let u1 = scene_position(world, vec2<f32>(0.0, -1.0));
    let rb = scene_position(world, vec2<f32>(2.0, 0.0)) - 2.0 * r1 + world;
    let lb = scene_position(world, vec2<f32>(-2.0, 0.0)) - 2.0 * l1 + world;
    let db = scene_position(world, vec2<f32>(0.0, 2.0)) - 2.0 * d1 + world;
    let ub = scene_position(world, vec2<f32>(0.0, -2.0)) - 2.0 * u1 + world;
    let across = select(world - l1, r1 - world, dot(rb, rb) < dot(lb, lb));
    let along = select(world - u1, d1 - world, dot(db, db) < dot(ub, ub));
    let box = object_position(world);
    let dx = object_position(world + across) - box;
    let dy = object_position(world + along) - box;
    let turned = cross(dy, dx);
    let facing = turned.y * inverseSqrt(max(dot(turned, turned), 1e-20));
    let soft = max(decal.x, 0.0001);
    let far = clamp((box.y + 0.5) / soft, 0.0, 1.0);
    let turn = clamp(facing / soft, 0.0, 1.0);
    let inside = select(0.0, 1.0, max(abs(box.x), max(abs(box.y), abs(box.z))) <= 0.5);
    let texel = texture_a_grad(box.xz + vec2<f32>(0.5, 0.5), dx.xz, dy.xz);
    return decal.y * texel.a * far * turn * inside;
}
fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {
    let r1 = scene_position(world, vec2<f32>(1.0, 0.0));
    let l1 = scene_position(world, vec2<f32>(-1.0, 0.0));
    let d1 = scene_position(world, vec2<f32>(0.0, 1.0));
    let u1 = scene_position(world, vec2<f32>(0.0, -1.0));
    let rb = scene_position(world, vec2<f32>(2.0, 0.0)) - 2.0 * r1 + world;
    let lb = scene_position(world, vec2<f32>(-2.0, 0.0)) - 2.0 * l1 + world;
    let db = scene_position(world, vec2<f32>(0.0, 2.0)) - 2.0 * d1 + world;
    let ub = scene_position(world, vec2<f32>(0.0, -2.0)) - 2.0 * u1 + world;
    let across = select(world - l1, r1 - world, dot(rb, rb) < dot(lb, lb));
    let along = select(world - u1, d1 - world, dot(db, db) < dot(ub, ub));
    let box = object_position(world);
    let dx = object_position(world + across) - box;
    let dy = object_position(world + along) - box;
    return base * texture_a_grad(box.xz + vec2<f32>(0.5, 0.5), dx.xz, dy.xz).rgb;
}
fn normal(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {
    let r1 = scene_position(world, vec2<f32>(1.0, 0.0));
    let l1 = scene_position(world, vec2<f32>(-1.0, 0.0));
    let d1 = scene_position(world, vec2<f32>(0.0, 1.0));
    let u1 = scene_position(world, vec2<f32>(0.0, -1.0));
    let rb = scene_position(world, vec2<f32>(2.0, 0.0)) - 2.0 * r1 + world;
    let lb = scene_position(world, vec2<f32>(-2.0, 0.0)) - 2.0 * l1 + world;
    let db = scene_position(world, vec2<f32>(0.0, 2.0)) - 2.0 * d1 + world;
    let ub = scene_position(world, vec2<f32>(0.0, -2.0)) - 2.0 * u1 + world;
    let across = select(world - l1, r1 - world, dot(rb, rb) < dot(lb, lb));
    let along = select(world - u1, d1 - world, dot(db, db) < dot(ub, ub));
    return cross(along, across);
}
";

/// One shared source, so every decal compiles one shader.
static SHADER: LazyLock<Arc<str>> = LazyLock::new(|| Arc::from(DECAL_SHADER));

/// The `normal` function of [`DECAL_SHADER`], which the shader of a decal
/// with a Normal Map replaces with [`BENT_NORMAL`].
const FLAT_NORMAL: &str =
    "fn normal(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {";
/// The normal map is read as the texture is, at the box's X and Z, from
/// `texture_b`. Its x bends toward where the box's X grows along the
/// surface, its y toward the box's -Z, the texture's top. Those directions
/// come from the same neighbouring points as the surface normal, so no mesh
/// tangent is needed. The bend is scaled by the Normal Strength in `decal.z`
/// and by the decal's alpha; where that is 0 the surface normal is returned
/// unchanged, as [`DECAL_SHADER`] returns it.
const BENT_NORMAL: &str =
    "fn normal(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>, decal: vec4<f32>) -> vec3<f32> {
    let r1 = scene_position(world, vec2<f32>(1.0, 0.0));
    let l1 = scene_position(world, vec2<f32>(-1.0, 0.0));
    let d1 = scene_position(world, vec2<f32>(0.0, 1.0));
    let u1 = scene_position(world, vec2<f32>(0.0, -1.0));
    let rb = scene_position(world, vec2<f32>(2.0, 0.0)) - 2.0 * r1 + world;
    let lb = scene_position(world, vec2<f32>(-2.0, 0.0)) - 2.0 * l1 + world;
    let db = scene_position(world, vec2<f32>(0.0, 2.0)) - 2.0 * d1 + world;
    let ub = scene_position(world, vec2<f32>(0.0, -2.0)) - 2.0 * u1 + world;
    let across = select(world - l1, r1 - world, dot(rb, rb) < dot(lb, lb));
    let along = select(world - u1, d1 - world, dot(db, db) < dot(ub, ub));
    let surface_n = cross(along, across);
    let box = object_position(world);
    let dx = object_position(world + across) - box;
    let dy = object_position(world + along) - box;
    let turned = cross(dy, dx);
    let facing = turned.y * inverseSqrt(max(dot(turned, turned), 1e-20));
    let soft = max(decal.x, 0.0001);
    let far = clamp((box.y + 0.5) / soft, 0.0, 1.0);
    let turn = clamp(facing / soft, 0.0, 1.0);
    let spot = box.xz + vec2<f32>(0.5, 0.5);
    let amount = decal.z * decal.y * texture_a_grad(spot, dx.xz, dy.xz).a * far * turn;
    let texel = texture_b_grad(spot, dx.xz, dy.xz).xy * 2.0 - vec2<f32>(1.0, 1.0);
    let lean = sqrt(max(1.0 - dot(texel, texel), 0.0));
    let n = surface_n * inverseSqrt(max(dot(surface_n, surface_n), 1e-20));
    let grow_x = cross(across, n) * dy.x + cross(n, along) * dx.x;
    let grow_z = cross(across, n) * dy.z + cross(n, along) * dx.z;
    let right = grow_x * inverseSqrt(max(dot(grow_x, grow_x), 1e-20));
    let up = -grow_z * inverseSqrt(max(dot(grow_z, grow_z), 1e-20));
    let bent = n * lean + (right * texel.x + up * texel.y) * amount;
    return select(bent, surface_n, amount == 0.0);
}
";

/// [`DECAL_SHADER`] with its `normal` function bending the surface by the
/// Normal Map. Only decals with a Normal Map use it, so a decal without one
/// compiles and draws exactly as before.
static NORMAL_SHADER: LazyLock<Arc<str>> = LazyLock::new(|| {
    let start = DECAL_SHADER
        .find(FLAT_NORMAL)
        .expect("the decal shader declares its normal");
    let mut source = DECAL_SHADER[..start].replacen(
        "// decal: x the share",
        "// texture_b: the Normal Map, linear data, read as texture_a is.\n// decal: z the Normal Strength; x the share",
        1,
    );
    source.push_str(BENT_NORMAL);
    Arc::from(source)
});

/// The shader of a decal with a Normal Map.
pub fn decal_normal_shader() -> &'static str {
    &NORMAL_SHADER
}

impl Decal {
    /// Where it draws among blended draws: Sorting Layer, then Order.
    pub fn sort_key(&self, layers: &crate::sorting_layers::SortingLayers) -> i32 {
        layers.sort_key(self.sorting_layer, self.sorting_order)
    }

    /// Largest side of a decal's box, in scene units.
    pub const MAX_SIZE: f32 = 10_000.0;
    /// Unity's Order in Layer range, as Sprite Renderer.
    pub const SORTING_ORDER: std::ops::RangeInclusive<i32> = -32_768..=32_767;
    /// How rough a decal is lit unless set: matte paint.
    pub const DEFAULT_ROUGHNESS: f32 = 0.9;
    /// Roughness, as a material's: the lit surface keeps at least 0.08.
    pub const ROUGHNESS: std::ops::RangeInclusive<f32> = 0.08..=1.0;
    /// Normal Strength, as a material's Normal scale.
    pub const NORMAL_STRENGTH: std::ops::RangeInclusive<f32> = 0.0..=2.0;

    pub fn validate(&self, id: &str) -> Result<(), SceneError> {
        let invalid = |field| SceneError::Invalid(format!("Decal {id} has invalid {field}."));
        let unit = |value: &f32| (0.0..=1.0).contains(value);
        if let Some(texture) = &self.texture {
            crate::validate_id(texture)?;
        }
        if !self.color.iter().all(unit) {
            return Err(invalid("color"));
        }
        if !self
            .size
            .iter()
            .all(|side| *side > 0.0 && *side <= Self::MAX_SIZE)
        {
            return Err(invalid("size"));
        }
        if !unit(&self.fade) {
            return Err(invalid("fade"));
        }
        if !Self::SORTING_ORDER.contains(&self.sorting_order) {
            return Err(invalid("sorting_order"));
        }
        if let Some(texture) = &self.normal_texture {
            crate::validate_id(texture)?;
        }
        if !Self::NORMAL_STRENGTH.contains(&self.normal_strength) {
            return Err(invalid("normal_strength"));
        }
        if !Self::ROUGHNESS.contains(&self.roughness) {
            return Err(invalid("roughness"));
        }
        if !unit(&self.metallic) {
            return Err(invalid("metallic"));
        }
        Ok(())
    }

    /// The ID its material takes in a draw plan.
    pub fn material_id(component_id: &str) -> String {
        format!("decal.{component_id}")
    }

    /// Whether a draw row's material is a decal's, from [`Self::material_id`].
    pub fn is_material_id(material_id: &str) -> bool {
        material_id.starts_with("decal.")
    }

    /// Lit and blended, with the shared decal shader reading the texture
    /// as `texture_a`. Because the shader has a `position` function the
    /// renderer draws the box's back faces with no depth test, so it shows
    /// with the camera outside the box or inside it. Opacity is 0 and the
    /// colour's alpha travels as a parameter: where the shader does not run
    /// (Legacy SDR, or while it compiles) the box draws nothing. A decal
    /// with a Normal Map takes the shader that reads it as `texture_b`, a
    /// Linear data slot, with the Normal Strength in the parameter's z.
    pub fn material(&self) -> OpaqueMaterial {
        let [r, g, b, a] = self.color;
        let mut shader_textures = vec![ShaderTexture {
            texture: self.texture.clone(),
            linear: false,
        }];
        let (shader, strength) = match &self.normal_texture {
            Some(normal) => {
                shader_textures.push(ShaderTexture {
                    texture: Some(normal.clone()),
                    linear: true,
                });
                (&NORMAL_SHADER, self.normal_strength)
            }
            None => (&SHADER, 0.0),
        };
        OpaqueMaterial {
            tint: [r, g, b],
            opacity: 0.0,
            alpha_mode: AlphaMode::Blend,
            shader_textures,
            address: TextureAddress::Clamp,
            filter: TextureFilter::default(),
            response: MaterialResponse::Dielectric {
                roughness: self.roughness,
            },
            metallic: self.metallic,
            surface_shader: Some(Arc::clone(shader)),
            material_graph: None,
            shader_parameters: BTreeMap::from([(
                "decal".to_owned(),
                [self.fade, a, strength, 0.0],
            )]),
            ..OpaqueMaterial::default()
        }
    }

    /// Takes the built-in Cube, 1 by 1 by 1 about its centre, to this box.
    pub fn box_matrix(&self) -> DMat4 {
        DMat4::from_scale(DVec3::from_array(self.size.map(f64::from)))
    }
}

/// One Decal per object, and not beside a Mesh Renderer, Sprite Renderer
/// or Water, which would draw in the same place.
pub(crate) fn validate_decal(
    object_id: &str,
    components: &[ComponentInstance],
) -> Result<(), SceneError> {
    let mut count = 0;
    for component in components {
        if let Component::Decal(decal) = &component.kind {
            decal.validate(&component.id)?;
            count += 1;
        }
    }
    if count == 0 {
        return Ok(());
    }
    if count > 1 {
        return Err(SceneError::Invalid(format!(
            "object {object_id} cannot have more than one Decal component"
        )));
    }
    if components.iter().any(|component| {
        matches!(
            component.kind,
            Component::MeshRenderer { .. } | Component::SpriteRenderer(_) | Component::Water(_)
        )
    }) {
        return Err(SceneError::Invalid(format!(
            "object {object_id} cannot combine a Decal with a Mesh Renderer, Sprite Renderer or Water"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decal_round_trips_and_is_bounded() {
        let decal = Decal {
            texture: Some("arrow".into()),
            color: [0.9, 0.5, 0.2, 0.75],
            size: [2.0, 0.5, 3.0],
            fade: 0.1,
            sorting_order: 3,
            sorting_layer: 0,
            ..Decal::default()
        };
        decal.validate("d").unwrap();
        let wire = serde_json::to_value(&decal).unwrap();
        assert_eq!(wire["texture"], "arrow");
        assert_eq!(wire["sorting_order"], 3);
        assert_eq!(serde_json::from_value::<Decal>(wire).unwrap(), decal);
        // Sorting Order is left out at 0; a saved decal re-saves to the same bytes.
        let plain = serde_json::to_value(Decal::default()).unwrap();
        assert!(plain.get("sorting_order").is_none());
        let saved =
            r#"{"texture":"scorch","color":[1.0,1.0,1.0,0.5],"size":[1.0,2.0,1.0],"fade":0.25}"#;
        let reread: Decal = serde_json::from_str(saved).unwrap();
        assert_eq!(serde_json::to_string(&reread).unwrap(), saved, "same bytes");
        let empty: Decal = serde_json::from_str("{}").unwrap();
        assert_eq!(empty, Decal::default());
        assert_eq!(
            (empty.size, empty.fade, empty.color),
            ([1.0; 3], 0.25, [1.0; 4])
        );
        empty.validate("d").unwrap();
        assert!(serde_json::from_str::<Decal>(r#"{"normal_map":"n"}"#).is_err());
        let reject = |field: &str, change: fn(&mut Decal)| {
            let mut decal = Decal::default();
            change(&mut decal);
            let error = decal.validate("mark").unwrap_err().to_string();
            assert!(
                error.contains(&format!("mark has invalid {field}.")),
                "{field}: {error}"
            );
        };
        reject("color", |d| d.color[3] = 1.5);
        reject("color", |d| d.color[0] = f32::NAN);
        reject("size", |d| d.size = [0.0, 1.0, 1.0]);
        reject("size", |d| d.size = [1.0, 10_001.0, 1.0]);
        reject("size", |d| d.size = [1.0, 1.0, f32::INFINITY]);
        reject("fade", |d| d.fade = -0.1);
        reject("fade", |d| d.fade = 1.1);
        reject("fade", |d| d.fade = f32::NAN);
        reject("sorting_order", |d| d.sorting_order = 40_000);
        let bad_texture = Decal {
            texture: Some("no spaces".into()),
            ..Decal::default()
        };
        assert!(bad_texture.validate("mark").is_err());
    }

    #[test]
    fn normal_map_strength_roughness_and_metallic_round_trip_and_are_bounded() {
        let decal = Decal {
            texture: Some("crack".into()),
            normal_texture: Some("crack-normal".into()),
            normal_strength: 1.5,
            roughness: 0.1,
            metallic: 0.25,
            ..Decal::default()
        };
        decal.validate("d").unwrap();
        let wire = serde_json::to_value(&decal).unwrap();
        assert_eq!(wire["normal_texture"], "crack-normal");
        assert_eq!(wire["normal_strength"], 1.5);
        assert_eq!(wire["roughness"].as_f64().unwrap() as f32, 0.1);
        assert_eq!(wire["metallic"], 0.25);
        assert_eq!(serde_json::from_value::<Decal>(wire).unwrap(), decal);
        // At their defaults the four are left out of the file.
        let plain = serde_json::to_value(Decal::default()).unwrap();
        for field in ["normal_texture", "normal_strength", "roughness", "metallic"] {
            assert!(plain.get(field).is_none(), "{field}: {plain}");
        }
        let empty: Decal = serde_json::from_str("{}").unwrap();
        assert_eq!(
            (
                empty.normal_texture,
                empty.normal_strength,
                empty.roughness,
                empty.metallic
            ),
            (None, 1.0, 0.9, 0.0)
        );
        // The ends of each range are accepted.
        for change in [
            |d: &mut Decal| d.normal_strength = 0.0,
            |d: &mut Decal| d.normal_strength = 2.0,
            |d: &mut Decal| d.roughness = 0.08,
            |d: &mut Decal| d.roughness = 1.0,
            |d: &mut Decal| d.metallic = 1.0,
        ] {
            let mut decal = Decal::default();
            change(&mut decal);
            decal.validate("d").unwrap();
        }
        let reject = |field: &str, change: fn(&mut Decal)| {
            let mut decal = Decal::default();
            change(&mut decal);
            let error = decal.validate("mark").unwrap_err().to_string();
            assert!(
                error.contains(&format!("mark has invalid {field}.")),
                "{field}: {error}"
            );
        };
        reject("normal_strength", |d| d.normal_strength = -0.1);
        reject("normal_strength", |d| d.normal_strength = 2.5);
        reject("normal_strength", |d| d.normal_strength = f32::NAN);
        reject("roughness", |d| d.roughness = 0.0);
        reject("roughness", |d| d.roughness = 1.1);
        reject("roughness", |d| d.roughness = f32::INFINITY);
        reject("metallic", |d| d.metallic = -0.5);
        reject("metallic", |d| d.metallic = 1.5);
        reject("metallic", |d| d.metallic = f32::NAN);
        let bad_normal = Decal {
            normal_texture: Some("no spaces".into()),
            ..Decal::default()
        };
        assert!(bad_normal.validate("mark").is_err());
    }

    #[test]
    fn roughness_and_metallic_light_the_decal() {
        let shiny = Decal {
            roughness: 0.15,
            metallic: 0.5,
            ..Decal::default()
        }
        .material();
        assert_eq!(shiny.response.roughness(), Some(0.15));
        assert_eq!(shiny.metallic, 0.5);
        // Without them the decal is lit as before: rough, not metallic.
        let plain = Decal::default().material();
        assert_eq!(plain.response.roughness(), Some(0.9));
        assert_eq!(plain.metallic, 0.0);
    }

    #[test]
    fn a_normal_map_is_read_from_the_second_slot_as_data() {
        let dented = Decal {
            texture: Some("crack".into()),
            normal_texture: Some("crack-normal".into()),
            normal_strength: 1.5,
            fade: 0.5,
            color: [1.0, 1.0, 1.0, 0.8],
            ..Decal::default()
        };
        let material = dented.material();
        assert_eq!(
            material.shader_textures,
            [
                ShaderTexture {
                    texture: Some("crack".into()),
                    linear: false
                },
                ShaderTexture {
                    texture: Some("crack-normal".into()),
                    linear: true
                }
            ]
        );
        assert_eq!(material.shader_parameters["decal"], [0.5, 0.8, 1.5, 0.0]);
        let source = material.surface_shader.as_deref().unwrap();
        assert_eq!(source, decal_normal_shader());
        assert!(source.contains("texture_b_grad(") && !DECAL_SHADER.contains("texture_b"));
        // Everything but the normal function is the plain decal's.
        let head = DECAL_SHADER.find(FLAT_NORMAL).unwrap();
        assert!(source.ends_with(BENT_NORMAL));
        assert_eq!(
            source[..source.len() - BENT_NORMAL.len()]
                .replacen("// texture_b: the Normal Map, linear data, read as texture_a is.\n// decal: z the Normal Strength; x the share", "// decal: x the share", 1),
            DECAL_SHADER[..head]
        );
        assert!(source.len() <= crate::MAX_SURFACE_SHADER_BYTES);
        // Every decal with a Normal Map shares one shader; one without
        // keeps the plain one, with strength 0 in the parameter.
        let other = Decal {
            normal_texture: Some("other".into()),
            ..Decal::default()
        }
        .material();
        assert!(Arc::ptr_eq(
            material.surface_shader.as_ref().unwrap(),
            other.surface_shader.as_ref().unwrap()
        ));
        let plain = Decal {
            normal_strength: 2.0,
            ..Decal::default()
        }
        .material();
        assert_eq!(plain.surface_shader.as_deref(), Some(DECAL_SHADER));
        assert_eq!(plain.shader_textures.len(), 1);
        assert_eq!(plain.shader_parameters["decal"], [0.25, 1.0, 0.0, 0.0]);
    }

    #[test]
    fn its_material_is_blended_and_shares_one_shader() {
        let decal = Decal {
            texture: Some("arrow".into()),
            color: [0.2, 0.4, 0.6, 0.8],
            fade: 0.5,
            ..Decal::default()
        };
        let material = decal.material();
        assert_eq!(material.alpha_mode, AlphaMode::Blend);
        assert_eq!(
            material.opacity, 0.0,
            "nothing where the shader does not run"
        );
        assert_eq!(material.tint, [0.2, 0.4, 0.6]);
        assert_eq!(material.shader_parameters["decal"], [0.5, 0.8, 0.0, 0.0]);
        assert_eq!(material.shader_parameters.len(), 1);
        assert_eq!(
            material.shader_textures,
            [ShaderTexture {
                texture: Some("arrow".into()),
                linear: false
            }]
        );
        assert!(material.base_color_texture.is_none());
        assert_eq!(material.address, TextureAddress::Clamp);
        let other = Decal::default().material();
        assert!(Arc::ptr_eq(
            material.surface_shader.as_ref().unwrap(),
            other.surface_shader.as_ref().unwrap()
        ));
        assert!(DECAL_SHADER.len() <= crate::MAX_SURFACE_SHADER_BYTES);
        assert_eq!(Decal::material_id("mark"), "decal.mark");
    }

    #[test]
    fn the_cube_takes_the_box_size() {
        let decal = Decal {
            size: [2.0, 0.5, 3.0],
            ..Decal::default()
        };
        let corner = decal
            .box_matrix()
            .transform_point3(DVec3::new(0.5, -0.5, 0.5));
        assert!((corner - DVec3::new(1.0, -0.25, 1.5)).length() < 1e-12);
    }

    #[test]
    fn one_decal_per_object_and_not_beside_a_renderer() {
        let instance = |id: &str, kind| ComponentInstance {
            id: id.into(),
            enabled: true,
            kind,
        };
        let decal = || instance("d", Component::Decal(Decal::default()));
        validate_decal("mark", &[decal()]).unwrap();
        let two = validate_decal(
            "mark",
            &[decal(), instance("d2", Component::Decal(Decal::default()))],
        );
        assert!(two.unwrap_err().to_string().contains("more than one Decal"));
        for other in [
            Component::SpriteRenderer(Default::default()),
            Component::Water(Default::default()),
        ] {
            let error = validate_decal("mark", &[decal(), instance("o", other)]).unwrap_err();
            assert!(error.to_string().contains("cannot combine"), "{error}");
        }
        let bad = Decal {
            fade: 3.0,
            ..Decal::default()
        };
        assert!(validate_decal("mark", &[instance("d", Component::Decal(bad))]).is_err());
    }
}
