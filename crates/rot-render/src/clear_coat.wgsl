// Clear coat: a thin clear layer over the material with its own roughness
// and the mesh's own normal. It reflects as the engine's nonmetallic
// response does, and the material under it gets what the coat lets through,
// on the way in and on the way out.
var<private> coat_strength: f32;
var<private> coat_roughness: f32;
var<private> coat_normal: vec3<f32>;
// The share of the light toward the camera that passes the coat.
var<private> coat_out: f32;
// What an even light from every side loses on the way in: 0.04 and the
// average of Schlick's curve over the half space, 0.96 / 21.
const ROT_COAT_AVERAGE: f32 = 0.0857142857;
fn rot_coat_reflectance(cosine: f32) -> f32 {
    return coat_strength * (0.04 + 0.96 * pow(1.0 - clamp(cosine, 0.0, 1.0), 5.0));
}
fn rot_coat_begin(strength: f32, roughness: f32, normal: vec3<f32>, view: vec3<f32>) {
    coat_strength = clamp(strength, 0.0, 1.0);
    coat_roughness = clamp(roughness, 0.08, 1.0);
    coat_normal = safe_unit(normal);
    coat_out = 1.0 - rot_coat_reflectance(dot(coat_normal, view));
}
fn rot_coated_response(albedo: vec3<f32>, n: vec3<f32>, view: vec3<f32>, light: vec3<f32>, response: vec4<f32>, metallic: f32) -> vec3<f32> {
    let under = direct_response(albedo, n, view, light, response, metallic);
    if coat_strength <= 0.0 {
        return under;
    }
    let coat = direct_response(vec3<f32>(0.0), coat_normal, view, light, vec4<f32>(1.0, coat_roughness, 0.0, 0.0), 0.0);
    return under * (coat_out * (1.0 - rot_coat_reflectance(dot(coat_normal, light)))) + coat * coat_strength;
}
// An even light from every side.
fn rot_coated_ambient(albedo: vec3<f32>) -> vec3<f32> {
    return albedo * (coat_out * (1.0 - coat_strength * ROT_COAT_AVERAGE)) + vec3<f32>(1.0 - coat_out);
}
// The reflections in the coat, from the sky and the reflection probes.
fn rot_coat_reflection(view: vec3<f32>, local: vec4<f32>, global_ibl: bool, ao: f32) -> vec3<f32> {
    let nv = max(dot(coat_normal, view), 1e-4);
    let direction = reflect(-view, coat_normal);
    let brdf = ROT_COAT_BRDF.rg;
    let lod = coat_roughness * 4.0;
    let occlusion = clamp(pow(nv + ao, exp2(-16.0 * coat_roughness - 1.0)) - 1.0 + ao, 0.0, 1.0);
    let remainder = max(0.0, 1.0 - local.z - local.w);
    var seen = vec3<f32>(0.0);
    if global_ibl && remainder > 0.0 {
        seen = textureSampleLevel(ibl_specular, ibl_sampler, direction, lod).rgb * remainder;
    }
    if local.z > 0.0 {
        seen += sample_local_reflection(local.x, direction, lod, local.z);
        if local.w > 0.0 {
            seen += sample_local_reflection(local.y, direction, lod, local.w);
        }
    }
    return seen * ((0.04 * brdf.x + brdf.y) * coat_strength * occlusion);
}
