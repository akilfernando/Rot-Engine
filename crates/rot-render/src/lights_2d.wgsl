// Point Light 2Ds added up in one layer of a view's light texture. Each is a
// square around its disc, drawn where its plane is in the view.
struct Camera { view_projection: mat4x4<f32>, eye_mode: vec4<f32>, wind: vec4<f32> };
@group(0) @binding(0) var<uniform> camera: Camera;

struct Light {
    @location(0) center_outer: vec4<f32>,
    @location(1) right_inner: vec4<f32>,
    // w: half the cone in radians, or none when it is negative.
    @location(2) up_cone: vec4<f32>,
    @location(3) color: vec4<f32>,
};
struct Lit {
    @builtin(position) position: vec4<f32>,
    // Scene units from the light, along its right and up axes.
    @location(0) offset: vec2<f32>,
    @location(1) @interpolate(flat) radii_cone: vec3<f32>,
    @location(2) @interpolate(flat) color: vec3<f32>,
};

@vertex
fn vs(@builtin(vertex_index) vertex: u32, light: Light) -> Lit {
    let corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(-1.0, 1.0),
        vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0),
    );
    let outer = light.center_outer.w;
    let offset = corners[vertex] * outer;
    let world = light.center_outer.xyz
        + light.right_inner.xyz * offset.x
        + light.up_cone.xyz * offset.y;
    return Lit(
        camera.view_projection * vec4<f32>(world, 1.0),
        offset,
        vec3<f32>(light.right_inner.w, outer, light.up_cone.w),
        light.color.rgb,
    );
}

@fragment
fn fs(in: Lit) -> @location(0) vec4<f32> {
    let distance = length(in.offset);
    // Equal radii still fade over a pixel, so the edge is not jagged.
    let fade = max(in.radii_cone.y - in.radii_cone.x, max(fwidth(distance), 1e-6));
    let near = clamp((in.radii_cone.y - distance) / fade, 0.0, 1.0);
    var share = near * near * (3.0 - 2.0 * near);
    let half_cone = in.radii_cone.z;
    if half_cone >= 0.0 {
        // Full over the middle three quarters of the cone.
        let turned = atan2(abs(in.offset.x), in.offset.y + 1e-12);
        share *= 1.0 - smoothstep(0.75 * half_cone, half_cone, turned);
    }
    return vec4<f32>(in.color * share, 1.0);
}
