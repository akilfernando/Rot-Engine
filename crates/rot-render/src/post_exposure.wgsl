// Auto exposure: one workgroup meters the average log2 luminance of the
// scene colour on a 64 x 64 grid, then moves the adapted exposure toward the
// value that maps that average to mid grey, at most `step` stops this frame.
struct Exposure {
    params: vec4<f32>, // x: min stops, y: max stops, z: step (stops), w: 1 = start adapted
};

struct ExposureState {
    current: f32,
    average: f32,
    padding: vec2<f32>,
    // A single workgroup owns this per-view array. The barriers below
    // synchronize only the invocations in that workgroup.
    partial: array<f32, 256>,
};

@group(0) @binding(0) var<uniform> u: Exposure;
@group(0) @binding(1) var source: texture_2d<f32>;
@group(0) @binding(2) var linear_clamp: sampler;
@group(0) @binding(3) var<storage, read_write> state: ExposureState;
@group(0) @binding(4) var adapted: texture_storage_2d<r32float, write>;

const MID_GREY: f32 = 0.18;

@compute @workgroup_size(16, 16)
fn meter(@builtin(local_invocation_id) id: vec3<u32>, @builtin(local_invocation_index) index: u32) {
    var sum = 0.0;
    for (var j = 0u; j < 4u; j++) {
        for (var i = 0u; i < 4u; i++) {
            let cell = vec2<f32>(id.xy * 4u + vec2<u32>(i, j)) + 0.5;
            let rgb = textureSampleLevel(source, linear_clamp, cell / 64.0, 0.0).rgb;
            let luminance = dot(max(rgb, vec3<f32>(0.0)), vec3<f32>(0.2126, 0.7152, 0.0722));
            sum += log2(max(luminance, 1.0e-4));
        }
    }
    state.partial[index] = sum / 16.0;
    storageBarrier();
    for (var stride = 128u; stride > 0u; stride >>= 1u) {
        if index < stride {
            state.partial[index] += state.partial[index + stride];
        }
        storageBarrier();
    }
    if index == 0u {
        let average = state.partial[0] / 256.0;
        let goal = clamp(log2(MID_GREY) - average, u.params.x, u.params.y);
        var current = clamp(state.current, u.params.x, u.params.y);
        if u.params.w > 0.5 {
            current = goal;
        } else {
            current += clamp(goal - current, -u.params.z, u.params.z);
        }
        state.current = current;
        state.average = average;
        textureStore(adapted, vec2<i32>(0), vec4<f32>(current, 0.0, 0.0, 1.0));
    }
}
