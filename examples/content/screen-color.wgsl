// The left side uses cool tones and the right side uses warm tones.
fn screen_color(rgb: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {
    let luminance = dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    let cool = mix(vec3<f32>(0.015, 0.035, 0.10), vec3<f32>(0.35, 0.82, 1.0), luminance);
    let warm = mix(vec3<f32>(0.12, 0.025, 0.012), vec3<f32>(1.0, 0.73, 0.32), luminance);
    return select(cool, warm, uv.x >= 0.5);
}
