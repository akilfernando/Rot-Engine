// Attachment inspection samples the exact emitted buffer, without later compositing.
@group(0) @binding(0) var color_image: texture_2d<f32>;
@group(0) @binding(0) var depth_image: texture_depth_2d;

struct Output {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex fn vs(@builtin(vertex_index) index: u32) -> Output {
    let uv = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return Output(vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0), vec2<f32>(uv.x, 1.0 - uv.y));
}

fn pixel(uv: vec2<f32>, size: vec2<u32>) -> vec2<i32> {
    return min(vec2<i32>(uv * vec2<f32>(size)), vec2<i32>(size) - 1);
}

@fragment fn color(v: Output) -> @location(0) vec4<f32> {
    let rgb = textureLoad(color_image, pixel(v.uv, textureDimensions(color_image)), 0).rgb;
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}

@fragment fn depth(v: Output) -> @location(0) vec4<f32> {
    let value = textureLoad(depth_image, pixel(v.uv, textureDimensions(depth_image)), 0);
    return vec4<f32>(vec3<f32>(value), 1.0);
}


@fragment fn mask(v: Output) -> @location(0) vec4<f32> {
    let value = textureLoad(color_image, pixel(v.uv, textureDimensions(color_image)), 0).r;
    return vec4<f32>(vec3<f32>(value), 1.0);
}

// Motion vectors in NDC: an unset pixel is black; an offset shows its x in
// red and its y in green, a tenth of the view at full brightness.
@fragment fn velocity(v: Output) -> @location(0) vec4<f32> {
    let value = textureLoad(color_image, pixel(v.uv, textureDimensions(color_image)), 0).xy;
    if value.x >= 16384.0 {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    return vec4<f32>(clamp(abs(value) * 5.0, vec2<f32>(0.0), vec2<f32>(1.0)), 0.2, 1.0);
}
