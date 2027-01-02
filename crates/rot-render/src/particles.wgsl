struct Camera {
    view_projection: mat4x4<f32>,
    eye_mode: vec4<f32>,
    right: vec4<f32>,
    up: vec4<f32>,
    view_z: vec4<f32>,
};
struct IblUniform {
    // Matches the scene lighting buffer. The first fifteen vectors store sky and IBL.
    sky_and_ibl: array<vec4<f32>, 15>,
    fog_color_mode: vec4<f32>,
    fog_params: vec4<f32>,
    fog_extra: vec4<f32>,
};
@group(0) @binding(0) var<uniform> camera: Camera;
@group(1) @binding(0) var base_color_texture: texture_2d<f32>;
@group(1) @binding(1) var base_color_sampler: sampler;
@group(2) @binding(4) var<uniform> ibl: IblUniform;

struct Billboard {
    @builtin(position) position: vec4<f32>,
    @location(0) corner: vec2<f32>,
    @location(1) world: vec3<f32>,
    @location(2) @interpolate(flat) color: vec4<f32>,
};

@vertex
fn vs(
    @builtin(vertex_index) vertex: u32,
    @location(0) position_size: vec4<f32>,
    @location(1) color: vec4<f32>,
) -> Billboard {
    let quad = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(-1.0, 1.0),
        vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0),
    );
    let corner = quad[vertex];
    let world = position_size.xyz
        + (camera.right.xyz * corner.x + camera.up.xyz * corner.y) * (position_size.w * 0.5);
    return Billboard(camera.view_projection * vec4<f32>(world, 1.0), corner, world, color);
}

// A billboard that may be turned and also carries its sheet frame.
struct LookBillboard {
    @builtin(position) position: vec4<f32>,
    @location(0) corner: vec2<f32>,
    @location(1) world: vec3<f32>,
    @location(2) @interpolate(flat) color: vec4<f32>,
    // The frame in the low 16 bits, columns - 1 and rows - 1 above it.
    @location(3) @interpolate(flat) cell: u32,
};

@vertex
fn vs_look(
    @builtin(vertex_index) vertex: u32,
    @location(0) position_size: vec4<f32>,
    @location(1) color: vec4<f32>,
    @location(2) rotation: f32,
    @location(3) cell: u32,
) -> LookBillboard {
    let quad = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(-1.0, 1.0),
        vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0),
    );
    // The texture turns with the quad: only the offset rotates.
    let corner = quad[vertex];
    let c = cos(rotation);
    let s = sin(rotation);
    let turned = vec2<f32>(c * corner.x - s * corner.y, s * corner.x + c * corner.y);
    let world = position_size.xyz
        + (camera.right.xyz * turned.x + camera.up.xyz * turned.y) * (position_size.w * 0.5);
    return LookBillboard(camera.view_projection * vec4<f32>(world, 1.0), corner, world, color, cell);
}

// A trail ribbon, drawn one segment per instance between two points.
struct TrailVertex {
    @builtin(position) position: vec4<f32>,
    // -1 on one edge of the ribbon, 1 on the other.
    @location(0) across: f32,
    @location(1) world: vec3<f32>,
    @location(2) color: vec4<f32>,
};

fn trail_corner(
    vertex: u32,
    a_point: vec4<f32>,
    a_tangent: vec4<f32>,
    a_color: vec4<f32>,
    b_point: vec4<f32>,
    b_tangent: vec4<f32>,
    b_color: vec4<f32>,
) -> TrailVertex {
    // A negative width on the second point starts another trail: nothing
    // joins the two, so the segment collapses to a point outside the view.
    if b_point.w < 0.0 {
        return TrailVertex(vec4<f32>(0.0, 0.0, -2.0, 1.0), 0.0, vec3<f32>(0.0), vec4<f32>(0.0));
    }
    let ends = array<u32, 6>(0u, 0u, 1u, 0u, 1u, 1u);
    let sides = array<f32, 6>(-1.0, 1.0, -1.0, 1.0, 1.0, -1.0);
    let at_b = ends[vertex] == 1u;
    let side = sides[vertex];
    let point = select(a_point, b_point, at_b);
    let tangent = select(a_tangent, b_tangent, at_b);
    let color = select(a_color, b_color, at_b);
    // Face the camera: across the ribbon is across both its direction and
    // the line of sight. Edge-on, it narrows to nothing rather than fail.
    let perspective = camera.eye_mode.w > 0.5;
    let to_camera = select(camera.view_z.xyz, camera.eye_mode.xyz - point.xyz, perspective);
    let across = cross(tangent.xyz, to_camera);
    let length_across = length(across);
    let unit = select(vec3<f32>(0.0), across / max(length_across, 1e-12), length_across > 1e-6);
    let world = point.xyz + unit * (abs(point.w) * side);
    return TrailVertex(
        camera.view_projection * vec4<f32>(world, 1.0),
        side,
        world,
        vec4<f32>(color.rgb, color.a * tangent.w),
    );
}

@vertex
fn vs_trail(
    @builtin(vertex_index) vertex: u32,
    @location(0) a_point: vec4<f32>,
    @location(1) a_tangent: vec4<f32>,
    @location(2) a_color: vec4<f32>,
    @location(3) b_point: vec4<f32>,
    @location(4) b_tangent: vec4<f32>,
    @location(5) b_color: vec4<f32>,
) -> TrailVertex {
    return trail_corner(vertex, a_point, a_tangent, a_color, b_point, b_tangent, b_color);
}

// A ribbon that shows a picture: the same, with where the picture is.
struct PictureVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) across: f32,
    @location(1) world: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(3) along: f32,
};

@vertex
fn vs_trail_picture(
    @builtin(vertex_index) vertex: u32,
    @location(0) a_point: vec4<f32>,
    @location(1) a_tangent: vec4<f32>,
    @location(2) a_color: vec4<f32>,
    @location(3) b_point: vec4<f32>,
    @location(4) b_tangent: vec4<f32>,
    @location(5) b_color: vec4<f32>,
    @location(6) a_along: f32,
    @location(7) b_along: f32,
) -> PictureVertex {
    let corner = trail_corner(vertex, a_point, a_tangent, a_color, b_point, b_tangent, b_color);
    // The corners that `trail_corner` puts at b.
    let at_b = vertex == 2u || vertex >= 4u;
    return PictureVertex(
        corner.position,
        corner.across,
        corner.world,
        corner.color,
        select(a_along, b_along, at_b),
    );
}

struct LoopCorner {
    vertex: TrailVertex,
    place: LoopPlace,
};

// Where a corner lies in its stretch. Each value changes evenly over the
// stretch's plane, so both triangles agree on it.
struct LoopPlace {
    // How far it is from the line across a, and across b.
    gone: vec2<f32>,
    // The same for all corners of a stretch. First the side whose edge is cut
    // short, -1 or 1, or 0 where none is. That side and the whole edge across
    // from it make a triangle, whose tip is where the lines across a and b
    // meet as seen. Then what turns `rise` into a height on either line.
    cut: vec3<f32>,
    // How far it is from the whole edge, 0, to the tip, 1, and what to divide
    // that by on the line across a and across b. Both lines pass the tip, each
    // at a depth of its own, so without perspective the two are 1.
    rise: vec3<f32>,
};

// A corner of one stretch of a loop: [`trail_corner`], with two differences.
// The line across a corner lies halfway between the two ways as seen, so both
// stretches there share it and neither turns over. And an edge ends where the
// lines across the stretch's two ends meet in this view: a loop that is too
// small for its width, or looks it from the side, is filled up to there rather
// than folded over.
fn loop_corner(
    vertex: u32,
    a_point: vec4<f32>,
    a_tangent: vec4<f32>,
    a_color: vec4<f32>,
    b_point: vec4<f32>,
    b_tangent: vec4<f32>,
    b_color: vec4<f32>,
) -> LoopCorner {
    var corner = trail_corner(vertex, a_point, a_tangent, a_color, b_point, b_tangent, b_color);
    if b_point.w < 0.0 {
        let nowhere = LoopPlace(vec2<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0));
        return LoopCorner(corner, nowhere);
    }
    let at_b = vertex == 2u || vertex >= 4u;
    let side = corner.across;
    let to_b = b_point.xyz - a_point.xyz;
    let way = -to_b / max(length(to_b), 1e-12);
    let a_view = toward_camera(a_point.xyz);
    let b_view = toward_camera(b_point.xyz);
    let a_across = loop_across(a_tangent.xyz, way, a_view);
    let b_across = loop_across(b_tangent.xyz, way, b_view);
    // Across the planes through the eye and each end's line, which an end
    // without width has too.
    let a_plane = cross(a_view, a_across);
    let b_plane = cross(b_view, b_across);
    let point = select(a_point.xyz, b_point.xyz, at_b);
    let a_half = a_across * abs(a_point.w);
    let b_half = b_across * abs(b_point.w);
    let across = select(a_half, b_half, at_b);
    // Where each end's line meets the other end's plane, as a share of its half
    // width, or 0 where it never does.
    let turn = vec2<f32>(dot(b_plane, a_half), dot(a_plane, b_half));
    let meets = select(
        vec2<f32>(dot(b_plane, to_b), -dot(a_plane, to_b)) / turn,
        vec2<f32>(0.0),
        turn == vec2<f32>(0.0),
    );
    let meet = select(meets.x, meets.y, at_b);
    var reach = 1.0;
    if meet * side > 0.0 {
        reach = min(abs(meet), 1.0);
    }
    corner.across = side * reach;
    corner.world = point + across * corner.across;
    corner.position = camera.view_projection * vec4<f32>(corner.world, 1.0);
    // Shares of the stretch's length, weighted so that they run evenly along
    // the longer edge where the widths differ.
    let length_seen = vec2<f32>(dot(a_plane, to_b), -dot(b_plane, to_b));
    let whole = select(length_seen, vec2<f32>(1.0), length_seen == vec2<f32>(0.0));
    let lean = abs(turn / whole.yx);
    let gone = vec2<f32>(
        dot(a_plane, corner.world - a_point.xyz),
        dot(b_plane, corner.world - b_point.xyz),
    ) / whole * (1.0 + lean);
    // How much deeper the tip lies on b's line than on a's.
    let b_tip = toward_camera(b_point.xyz + b_half * meets.y);
    let deeper = dot(a_view, b_tip) / dot(a_view, a_view);
    let full = abs(meets) + 1.0;
    if meets.x * meets.y <= 0.0 || min(full.x, full.y) >= 2.0 || deeper <= 0.0 {
        return LoopCorner(corner, LoopPlace(gone, vec3<f32>(0.0), vec3<f32>(0.0)));
    }
    let cut = vec3<f32>(sign(meets.x), 1.0 / full.x, deeper / full.y);
    var rise = vec3<f32>(0.0, 1.0, 1.0);
    if side == cut.x {
        let share = (reach + 1.0) / select(full.x, full.y, at_b);
        let on_a = vec3<f32>(share, 1.0, 1.0 - share + share / deeper);
        let on_b = vec3<f32>(share * deeper, 1.0 - share + share * deeper, 1.0);
        rise = select(on_a, on_b, at_b);
    }
    return LoopCorner(corner, LoopPlace(gone, cut, rise));
}

// Across a corner of a loop, one long or nothing. `way` is the stretch's own
// way, and the corner's tangent is halfway between it and the other stretch's.
fn loop_across(tangent: vec3<f32>, way: vec3<f32>, to_camera: vec3<f32>) -> vec3<f32> {
    let view = normalize(to_camera);
    let own = as_seen(way, view);
    let sum = own + as_seen(2.0 * dot(tangent, way) * tangent - way, view);
    if dot(sum, sum) > 1e-8 {
        return normalize(cross(sum, view));
    }
    if dot(own, own) == 0.0 {
        return ribbon_across(tangent, to_camera);
    }
    // Straight back as seen: along the stretch, and both stretches have to
    // choose the same end. Where the tangent does not tell, an axis does.
    let lean = dot(own, cross(tangent, view));
    let axis = select(select(own.z, own.y, abs(own.y) > 1e-3), own.x, abs(own.x) > 1e-3);
    return select(own, -own, select(lean, axis, abs(lean) < 1e-3) < 0.0);
}

// A way as it looks along `view`, one long, or nothing where it points there.
fn as_seen(way: vec3<f32>, view: vec3<f32>) -> vec3<f32> {
    let flat_way = way - view * dot(way, view);
    let size = length(flat_way);
    return select(vec3<f32>(0.0), flat_way / max(size, 1e-12), size > 1e-5);
}

fn toward_camera(point: vec3<f32>) -> vec3<f32> {
    return select(camera.view_z.xyz, camera.eye_mode.xyz - point, camera.eye_mode.w > 0.5);
}

// Across a ribbon as `trail_corner` takes it, one long or nothing.
fn ribbon_across(tangent: vec3<f32>, to_camera: vec3<f32>) -> vec3<f32> {
    let across = cross(tangent, to_camera);
    let size = length(across);
    return select(vec3<f32>(0.0), across / max(size, 1e-12), size > 1e-6);
}

@vertex
fn vs_loop(
    @builtin(vertex_index) vertex: u32,
    @location(0) a_point: vec4<f32>,
    @location(1) a_tangent: vec4<f32>,
    @location(2) a_color: vec4<f32>,
    @location(3) b_point: vec4<f32>,
    @location(4) b_tangent: vec4<f32>,
    @location(5) b_color: vec4<f32>,
) -> TrailVertex {
    return loop_corner(vertex, a_point, a_tangent, a_color, b_point, b_tangent, b_color).vertex;
}

// A stretch of a loop that shows a picture. Where its edge ends in one point,
// one of its two triangles is gone, and a place in the picture carried by the
// corners would slant across the other. So it is worked out at each pixel from
// the lines across both ends, which the next stretches share. Where no edge is
// cut short, the corners still carry the place across. See [`LoopPlace`].
struct LoopPictureVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) across: f32,
    @location(1) world: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(3) gone: vec2<f32>,
    // Where the picture is at a and at b.
    @location(4) @interpolate(flat) alongs: vec2<f32>,
    @location(5) rise: vec3<f32>,
    @location(6) @interpolate(flat) cut: vec3<f32>,
};

@vertex
fn vs_loop_picture(
    @builtin(vertex_index) vertex: u32,
    @location(0) a_point: vec4<f32>,
    @location(1) a_tangent: vec4<f32>,
    @location(2) a_color: vec4<f32>,
    @location(3) b_point: vec4<f32>,
    @location(4) b_tangent: vec4<f32>,
    @location(5) b_color: vec4<f32>,
    @location(6) a_along: f32,
    @location(7) b_along: f32,
) -> LoopPictureVertex {
    let corner = loop_corner(vertex, a_point, a_tangent, a_color, b_point, b_tangent, b_color);
    return LoopPictureVertex(
        corner.vertex.position,
        corner.vertex.across,
        corner.vertex.world,
        corner.vertex.color,
        corner.place.gone,
        vec2<f32>(a_along, b_along),
        corner.place.rise,
        corner.place.cut,
    );
}

// Match the surface shader's fog using the same scene lighting packet.
fn apply_fog(color: vec3<f32>, world_pos: vec3<f32>, view_depth: f32) -> vec3<f32> {
    let mode = ibl.fog_color_mode.w;
    if mode < 0.5 {
        return color;
    }
    let persp = camera.eye_mode.w > 0.5;
    let ray = world_pos - camera.eye_mode.xyz;
    let dist = select(max(view_depth, 0.0), length(ray), persp);
    var factor = 0.0;
    if mode < 1.5 {
        factor = clamp(
            (dist - ibl.fog_params.x) / max(ibl.fog_params.y - ibl.fog_params.x, 1e-4),
            0.0,
            1.0,
        );
    } else {
        var height_scale = 1.0;
        let falloff = ibl.fog_params.z;
        if falloff > 1e-5 {
            if persp {
                let y0 = camera.eye_mode.y - ibl.fog_params.w;
                let a = clamp(falloff * y0, -40.0, 40.0);
                let b = falloff * ray.y;
                if abs(b) < 1e-4 {
                    height_scale = exp(-a);
                } else {
                    height_scale = exp(-a) * (1.0 - exp(-clamp(b, -40.0, 40.0))) / b;
                }
            } else {
                let y = world_pos.y - ibl.fog_params.w;
                height_scale = exp(-clamp(falloff * y, -40.0, 40.0));
            }
        }
        let optical = max(ibl.fog_params.x * dist * max(height_scale, 0.0), 0.0);
        if mode < 2.5 {
            factor = 1.0 - exp(-optical);
        } else {
            factor = 1.0 - exp(-(optical * optical));
        }
    }
    let clamped = clamp(factor, 0.0, clamp(ibl.fog_extra.x, 0.0, 1.0));
    return mix(color, ibl.fog_color_mode.rgb, clamped);
}

fn shade(in: Billboard, base: vec4<f32>) -> vec4<f32> {
    let tint = in.color * base;
    let depth = -dot(camera.view_z, vec4<f32>(in.world, 1.0));
    return vec4<f32>(apply_fog(tint.rgb, in.world, depth), tint.a);
}

@fragment
fn fs_textured(in: Billboard) -> @location(0) vec4<f32> {
    let uv = vec2<f32>(in.corner.x, -in.corner.y) * 0.5 + vec2<f32>(0.5);
    return shade(in, textureSample(base_color_texture, base_color_sampler, uv));
}

// One frame of a sprite sheet. Filtering never reaches a neighbouring frame:
// the level of detail stops where a frame is still two texels across, and
// the coordinates stay half a texel of that level inside the frame.
@fragment
fn fs_sheet(in: LookBillboard) -> @location(0) vec4<f32> {
    let frame = in.cell & 0xffffu;
    let columns = ((in.cell >> 16u) & 0xffu) + 1u;
    let rows = (in.cell >> 24u) + 1u;
    let grid = vec2<f32>(f32(columns), f32(rows));
    let origin = vec2<f32>(f32(frame % columns), f32(frame / columns));
    let inside = vec2<f32>(in.corner.x, -in.corner.y) * 0.5 + vec2<f32>(0.5);
    let uv = (origin + inside) / grid;
    let size = vec2<f32>(textureDimensions(base_color_texture, 0));
    let texels = uv * size;
    let footprint = max(length(dpdx(texels)), length(dpdy(texels)));
    let frame_texels = min(size.x / grid.x, size.y / grid.y);
    let deepest = min(
        max(floor(log2(frame_texels)) - 1.0, 0.0),
        f32(textureNumLevels(base_color_texture) - 1u),
    );
    let level = clamp(log2(max(footprint, 1e-6)), 0.0, deepest);
    // Trilinear filtering reads the next level up too.
    let inset = 0.5 * exp2(ceil(level)) / size;
    let low = origin / grid + inset;
    let high = (origin + vec2<f32>(1.0)) / grid - inset;
    let base = textureSampleLevel(
        base_color_texture,
        base_color_sampler,
        clamp(uv, low, max(low, high)),
        level,
    );
    return shade(Billboard(in.position, in.corner, in.world, in.color), base);
}

// Solid along the ribbon with softened edges across it.
@fragment
fn fs_trail(in: TrailVertex) -> @location(0) vec4<f32> {
    let edge = 1.0 - smoothstep(0.6, 1.0, abs(in.across));
    let depth = -dot(camera.view_z, vec4<f32>(in.world, 1.0));
    return vec4<f32>(apply_fog(in.color.rgb, in.world, depth), in.color.a * edge);
}

// The picture along a ribbon. Its height lies across, its top on the left of
// a path seen from the camera, and its alpha shapes the edges. Filtering never
// reaches from one edge to the other, as on a sheet.
fn picture(in: PictureVertex, along: f32) -> vec4<f32> {
    let across = 0.5 - in.across * 0.5;
    let size = vec2<f32>(textureDimensions(base_color_texture, 0));
    // From the unbroken length, so the level does not jump between copies.
    let texels = vec2<f32>(in.along, across) * size;
    let footprint = max(length(dpdx(texels)), length(dpdy(texels)));
    let deepest = f32(textureNumLevels(base_color_texture) - 1u);
    let level = clamp(log2(max(footprint, 1e-6)), 0.0, deepest);
    let inset = min(0.5 * exp2(ceil(level)) / size.y, 0.5);
    let base = textureSampleLevel(
        base_color_texture,
        base_color_sampler,
        vec2<f32>(along, clamp(across, inset, 1.0 - inset)),
        level,
    );
    return shade(Billboard(in.position, vec2<f32>(0.0), in.world, in.color), base);
}

// Once over the ribbon, with a sampler that ends where the picture does.
@fragment
fn fs_trail_picture(in: PictureVertex) -> @location(0) vec4<f32> {
    return picture(in, in.along);
}

// Again and again, also where the texture's own Edges are Clamp.
@fragment
fn fs_trail_tiled(in: PictureVertex) -> @location(0) vec4<f32> {
    return picture(in, fract(in.along));
}

// The same around a loop.
@fragment
fn fs_loop_picture(in: LoopPictureVertex) -> @location(0) vec4<f32> {
    let share = clamp(in.gone.x / max(in.gone.x + in.gone.y, 1e-12), 0.0, 1.0);
    let along = mix(in.alongs.x, in.alongs.y, share);
    // From the whole edge: 1 in the ribbon's middle and 2 at its other edge. On
    // the line across either end it is the height there.
    let divide = mix(in.rise.y * in.cut.y, in.rise.z * in.cut.z, share);
    let height = in.rise.x / max(divide, 1e-12);
    let across = select(in.across, in.cut.x * (height - 1.0), in.cut.x != 0.0);
    return picture(
        PictureVertex(in.position, across, in.world, in.color, along),
        fract(along),
    );
}

@fragment
fn fs_soft(in: Billboard) -> @location(0) vec4<f32> {
    let mask = 1.0 - smoothstep(0.15, 1.0, dot(in.corner, in.corner));
    return shade(in, vec4<f32>(1.0, 1.0, 1.0, mask));
}
