// Area Lights, for the variant light_shapes.rs makes.
//
// The first layer of ibl_brdf_lut is then a page of 64x64 tables side by
// side: the sky's, then the two of scripts/make_area_light_table.py.
fn rot_shape_table(table: f32, at: vec2<f32>) -> vec4<f32> {
    let texel = vec2<f32>(table * 64.0, 0.0) + clamp(at, vec2<f32>(0.5), vec2<f32>(63.5));
    return textureSampleLevel(ibl_brdf_lut, ibl_sampler, texel / ROT_PAGE_SIZE, 0, 0.0);
}

// The angle between p and q = p + e along the unit normal of their plane.
// The cross product with the edge itself keeps small far shapes exact, and
// the ratio is acos(x) / sin(acos(x)), fitted by the table's script.
fn rot_arc(p: vec3<f32>, q: vec3<f32>, e: vec3<f32>) -> vec3<f32> {
    let turned = cross(p, e);
    let lengths = max(sqrt(dot(p, p) * dot(q, q)), 1e-20);
    let x = clamp(dot(p, q) / lengths, -1.0, 1.0);
    let a = abs(x);
    let over = 1.5707963 + (1.6372260 + (0.3550309 + 0.0045516 * a) * a) * a;
    let under = 1.0 + (1.6789100 + (0.7948504 + 0.0938444 * a) * a) * a;
    var ratio = over / under;
    if x < 0.0 {
        ratio = 3.14159265 * lengths / max(length(turned), 1e-20) - ratio;
    }
    return turned * (ratio / lengths);
}

// The share of the hemisphere's cosine a flat shape covers, in w, and a
// direction toward the part of it above the horizon, in xyz. `ax` and `ay`
// are its half axes and the receiver's normal is +Z. Four sides are a
// rectangle; sixteen are a disc, with the disc's area.
fn rot_form_factor(center: vec3<f32>, ax: vec3<f32>, ay: vec3<f32>, sides: u32) -> vec4<f32> {
    let facing = dot(cross(ax, ay), center);
    let d2 = max(dot(center, center), 1e-20);
    if dot(ax, ax) + dot(ay, ay) < 2.5e-4 * d2 {
        // Under two degrees across: a point with the shape's solid angle.
        let area = select(4.0, 3.14159265, sides > 4u);
        let solid = abs(facing) * area / (d2 * sqrt(d2));
        return vec4<f32>(center, solid * max(center.z, 0.0) / (sqrt(d2) * 3.14159265));
    }
    var at = vec2<f32>(1.0, 1.0);
    var turn = vec2<f32>(0.0, 1.0);
    if sides > 4u {
        at = vec2<f32>(1.0130021, 0.0);
        turn = vec2<f32>(0.9238795, 0.3826834);
    }
    var sum = vec3<f32>(0.0);
    var leaves = vec3<f32>(0.0);
    var enters = vec3<f32>(0.0);
    var cut = false;
    var p = center + ax * at.x + ay * at.y;
    for (var side = 0u; side < sides; side++) {
        let next = vec2<f32>(at.x * turn.x - at.y * turn.y, at.x * turn.y + at.y * turn.x);
        let q = center + ax * next.x + ay * next.y;
        let e = ax * (next.x - at.x) + ay * (next.y - at.y);
        if p.z >= 0.0 && q.z >= 0.0 {
            sum += rot_arc(p, q, e);
        } else if p.z >= 0.0 {
            let t = p.z / (p.z - q.z);
            leaves = vec3<f32>(p.xy + e.xy * t, 0.0);
            sum += rot_arc(p, leaves, e * t);
            cut = true;
        } else if q.z >= 0.0 {
            let t = p.z / (p.z - q.z);
            enters = vec3<f32>(p.xy + e.xy * t, 0.0);
            sum += rot_arc(enters, q, e * (1.0 - t));
            cut = true;
        }
        at = next;
        p = q;
    }
    if cut {
        sum += rot_arc(leaves, enters, enters - leaves);
    }
    sum *= sign(facing);
    return vec4<f32>(sum, max(sum.z, 0.0) / 6.2831853);
}

// How far a surface moves off itself to read an Area Light's shadow map, in
// metres along its normal: the two texels the filter reaches where the
// surface lies along the map's depth, and nothing where it faces the map.
fn rot_area_shadow_step(light: LocalLight, world: vec3<f32>, normal: vec3<f32>) -> f32 {
    if light.params.x >= 0.0 {
        return 0.0;
    }
    let delta = light.position_range.xyz - world;
    let size = abs(delta);
    var ahead = max(size.x, max(size.y, size.z));
    var facing = dot(normal, select(vec3<f32>(0.0), vec3<f32>(1.0), size == vec3<f32>(ahead)));
    var spread = 1.0;
    if light.params.z > 1.5 {
        ahead = max(dot(delta, light.spot_axis_outer.xyz), 0.0);
        facing = dot(normal, light.spot_axis_outer.xyz);
        spread = 3.7320508;
    }
    let sine = sqrt(max(1.0 - facing * facing, 0.0));
    return 2.0 * sine * ahead * 2.0 * spread / ROT_SHADOW_TILE;
}

// What one Area Light adds, before its shadow. `light.params.x` is minus
// one more than the row of its shape, which holds: right and half its width,
// up and half its height, then its sides, whether it lights from both, and
// one over its area.
fn rot_area_light(light: LocalLight, world: vec3<f32>, albedo: vec3<f32>, n: vec3<f32>, view: vec3<f32>, response: vec4<f32>, metallic: f32) -> vec3<f32> {
    let shape = local_lights[u32(-light.params.x) - 1u];
    let delta = light.position_range.xyz - world;
    // Positive in front of the light, as its axis points back from its rays.
    let ahead = dot(delta, light.spot_axis_outer.xyz);
    if abs(ahead) < 1e-5 || (ahead < 0.0 && shape.spot_axis_outer.y < 0.5) {
        return vec3<f32>(0.0);
    }
    let half_size = vec2<f32>(shape.position_range.w, shape.color_inv_range_sq.w);
    let sides = u32(shape.spot_axis_outer.x);
    // Range counts from the nearest point of the shape.
    let aside = vec2<f32>(dot(delta, shape.position_range.xyz), dot(delta, shape.color_inv_range_sq.xyz));
    var outside = max(length(aside) - half_size.x, 0.0);
    if sides == 4u {
        outside = length(max(abs(aside) - half_size, vec2<f32>(0.0)));
    }
    let q = min((outside * outside + ahead * ahead) * light.color_inv_range_sq.w, 1.0);
    let smooth_range = 1.0 - q * q;
    let nv = dot(n, view);
    if smooth_range <= 0.0 || (response.x >= 0.5 && nv <= 0.0) {
        return vec3<f32>(0.0);
    }
    let radiance = light.color_inv_range_sq.rgb * (shape.spot_axis_outer.z * smooth_range * smooth_range);
    // The receiver's frame: the normal up, the view over the first axis.
    var across = view - n * nv;
    if dot(across, across) < 1e-7 {
        across = cross(n, select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(n.y) > 0.9));
    }
    let t1 = normalize(across);
    let frame = mat3x3<f32>(t1, cross(n, t1), n);
    // A tenth of a millimetre off the surface, so a wall that a light is set
    // into does not catch it by rounding.
    let center = delta * frame - vec3<f32>(0.0, 0.0, 1e-4);
    let ax = shape.position_range.xyz * half_size.x * frame;
    let ay = shape.color_inv_range_sq.xyz * half_size.y * frame;
    let diffuse_form = rot_form_factor(center, ax, ay, sides);
    if response.x < 0.5 {
        return radiance * albedo * (diffuse_form.w * 3.14159265);
    }
    let sine = sqrt(max(1.0 - nv * nv, 0.0));
    let half_vector = safe_unit(safe_unit(diffuse_form.xyz) + vec3<f32>(sine, 0.0, nv));
    let vh = clamp(sine * half_vector.x + nv * half_vector.z, 0.0, 1.0);
    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    let fresnel = f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - vh, 5.0);
    let diffuse = albedo * (1.0 - metallic) * (vec3<f32>(1.0) - fresnel) * diffuse_form.w;
    // The highlight: the shape under the lobe's own transform.
    let roughness = clamp(response.y, 0.08, 1.0);
    let cell = vec2<f32>((roughness - 0.08) / 0.92, sqrt(1.0 - min(nv, 1.0))) * 63.0 + 0.5;
    let m = rot_shape_table(1.0, cell);
    let k = rot_shape_table(2.0, cell);
    let lobe = mat3x3<f32>(
        vec3<f32>(m.x, 0.0, m.w),
        vec3<f32>(0.0, m.z, 0.0),
        vec3<f32>(m.y, 0.0, k.x),
    );
    let seen = rot_form_factor(lobe * center, lobe * ax, lobe * ay, sides);
    // The table's lobe has the right size and place but not GGX's long tail.
    // A shape that covers little of it takes the surface's own response
    // toward the shape's middle, over the lobe's there; one that covers it
    // all takes the lobe's whole light.
    let det = m.x * k.x - m.y * m.w;
    let turned = seen.xyz;
    let toward = safe_unit(vec3<f32>(
        (k.x * turned.x - m.y * turned.z) / det,
        turned.y / m.z,
        (m.x * turned.z - m.w * turned.x) / det,
    ));
    let local = lobe * toward;
    let reach = max(length(local), 1e-20);
    let density = max(local.z, 0.0) * det * m.z / (3.14159265 * reach * reach * reach * reach);
    var ratio = vec3<f32>(0.0);
    if toward.z > 0.0 && density > 0.0 {
        let h = safe_unit(toward + vec3<f32>(sine, 0.0, nv));
        let h_view = clamp(sine * h.x + nv * h.z, 0.0, 1.0);
        let a2 = pow(roughness, 4.0);
        let curve = 1.0 - h.z * h.z + a2 * h.z * h.z;
        let lambda = toward.z * sqrt(nv * nv * (1.0 - a2) + a2) + nv * sqrt(toward.z * toward.z * (1.0 - a2) + a2);
        let ggx = a2 / (3.14159265 * curve * curve) * 0.5 / max(lambda, 1e-7) * toward.z;
        ratio = (f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - h_view, 5.0)) * min(ggx / density, 8.0);
    }
    let covering = f0 * k.y + (vec3<f32>(1.0) - f0) * k.z;
    let highlight = mix(ratio, covering, clamp(seen.w, 0.0, 1.0)) * seen.w;
    return radiance * (diffuse + highlight);
}

