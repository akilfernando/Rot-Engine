// Script debug lines: each instance is one world-space piece, drawn as a
// quad a fixed number of target pixels wide over the finished scene.
struct Camera {
    view_projection: mat4x4<f32>,
    eye_mode: vec4<f32>,
}
@group(0) @binding(0) var<uniform> camera: Camera;

struct Lines {
    // Target width and height in pixels, then half the line width in pixels.
    target_size: vec2<f32>,
    half_width: f32,
    pad: f32,
}
@group(1) @binding(0) var<uniform> lines: Lines;

struct Piece {
    @location(0) from_point: vec3<f32>,
    @location(1) to_point: vec3<f32>,
    @location(2) color: vec4<f32>,
}

struct Varying {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec4<f32>,
}

@vertex
fn vs(@builtin(vertex_index) vertex: u32, piece: Piece) -> Varying {
    var a = camera.view_projection * vec4(piece.from_point, 1.0);
    var b = camera.view_projection * vec4(piece.to_point, 1.0);
    var out: Varying;
    out.color = piece.color;
    // Keep the part in front of the near plane (z = 0 in clip space).
    if (a.z < 0.0 && b.z < 0.0) {
        out.position = vec4(0.0, 0.0, 2.0, 1.0);
        return out;
    }
    if (a.z < 0.0) {
        a = mix(a, b, a.z / (a.z - b.z));
    } else if (b.z < 0.0) {
        b = mix(b, a, b.z / (b.z - a.z));
    }
    let half_size = lines.target_size * 0.5;
    let screen_a = a.xy / a.w * half_size;
    let screen_b = b.xy / b.w * half_size;
    let span = screen_b - screen_a;
    let span_length = length(span);
    let along = select(vec2(1.0, 0.0), span / max(span_length, 1e-6), span_length > 1e-5);
    let across = vec2(-along.y, along.x);
    // Two triangles: corners 0..5 as (end, side).
    let corners = array<vec2<f32>, 6>(
        vec2(0.0, -1.0), vec2(1.0, -1.0), vec2(1.0, 1.0),
        vec2(0.0, -1.0), vec2(1.0, 1.0), vec2(0.0, 1.0),
    );
    let corner = corners[vertex];
    let end = select(a, b, corner.x > 0.5);
    // Square ends half a width long, so box corners meet.
    let offset_pixels = (across * corner.y + along * (corner.x * 2.0 - 1.0)) * lines.half_width;
    let offset = offset_pixels / half_size * end.w;
    // A small pull towards the camera keeps a line on a surface visible.
    out.position = vec4(end.xy + offset, max(end.z - 2e-4 * end.w, 0.0), end.w);
    return out;
}

@fragment
fn fs(input: Varying) -> @location(0) vec4<f32> {
    return input.color;
}
