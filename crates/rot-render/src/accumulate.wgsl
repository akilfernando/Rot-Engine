// Adds one of a picture's samples to the sum of those before it, in linear
// light, with the ambient occlusion and bloom the composite would add. The
// composite then grades and tonemaps the finished average once.
struct Sample {
    // x: this sample's share, y: bloom intensity, z: ambient occlusion on, w: HDR
    values: vec4<f32>,
    // xy: 1 / size in pixels
    texel: vec4<f32>,
};
@group(0) @binding(0) var<uniform> sample_values: Sample;
@group(0) @binding(1) var scene: texture_2d<f32>;
@group(0) @binding(2) var sum: texture_2d<f32>;
@group(0) @binding(3) var linear_sampler: sampler;
@group(0) @binding(4) var bloom: texture_2d<f32>;
@group(0) @binding(5) var occlusion: texture_2d<f32>;

@vertex fn vs(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

@fragment fn fs_add(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let at = vec2<i32>(position.xy);
    let uv = position.xy * sample_values.texel.xy;
    var color = textureLoad(scene, at, 0).rgb;
    if sample_values.values.w > 0.5 {
        color = max(color, vec3<f32>(0.0));
        if sample_values.values.z > 0.5 {
            color *= textureSampleLevel(occlusion, linear_sampler, uv, 0.0).r;
        }
        color += textureSampleLevel(bloom, linear_sampler, uv, 0.0).rgb * sample_values.values.y;
    }
    return vec4<f32>(textureLoad(sum, at, 0).rgb + color * sample_values.values.x, 1.0);
}
