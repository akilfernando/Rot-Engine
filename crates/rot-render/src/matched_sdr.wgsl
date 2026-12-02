// Copyright (c) 2023 Tomasz Stachowiak. SPDX-License-Identifier: MIT
// Test-only translation of pinned tony_mc_mapface.hlsl. See fixtures/sdr/tony.
@group(1) @binding(0) var tony_lut: texture_3d<f32>;
@group(1) @binding(1) var tony_sampler: sampler;

fn tony(stimulus: vec3<f32>) -> vec3<f32> {
    let encoded = stimulus / (stimulus + 1.0);
    let uv = encoded * (47.0 / 48.0) + (0.5 / 48.0);
    return textureSampleLevel(tony_lut, tony_sampler, uv, 0.0).rgb;
}
