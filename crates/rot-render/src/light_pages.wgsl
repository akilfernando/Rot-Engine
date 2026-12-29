// Fills the pages light_shapes.rs binds.
@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var smooth_sampler: sampler;

struct Page {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex fn vs(@builtin(vertex_index) index: u32) -> Page {
    let at = vec2<f32>(f32((index & 1u) << 1u), f32(index & 2u));
    return Page(vec4<f32>(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0, 0.0, 1.0), at);
}

@fragment fn copy(page: Page) -> @location(0) vec4<f32> {
    return textureLoad(source, vec2<i32>(page.position.xy), 0);
}

// A cookie, or its next smaller mip: clear parts of the picture stop light.
@fragment fn shrink(page: Page) -> @location(0) vec4<f32> {
    let color = textureSample(source, smooth_sampler, page.uv);
    return vec4<f32>(max(color.rgb * color.a, vec3<f32>(0.0)), 1.0);
}
