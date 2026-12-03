# Optional mesh colour storage: measured experiment, not adopted

Date 2026-12-03. Status: measured experiment for package R-MESH. The accounting fix shipped; the storage change did not. Nothing about content admission changed. Agent recommendation, not a user decision.

## Context

Mesh admission counts source bytes: 24 per vertex for position and normal, plus 8 for colours only when the source has them. The renderer stores every vertex at 32 bytes and gives an uncoloured vertex an eight-byte white colour. [ADR 0041](0041-compact-mesh-gpu-storage.md) described a 24-byte upload; the colour field was added later and the equality drifted.

## What shipped

Renderer metrics now report three separate mesh numbers: `asset_source_mesh_bytes` (admitted source payload of the live meshes), `asset_live_mesh_bytes` (actual GPU buffer sizes) and `asset_retired_mesh_bytes` (buffers held only by the generation waiting for queue completion). Retired bytes used to count unchanged meshes shared by both generations twice; they now count them once, as live. Texture retirement keeps its earlier conservative count. The editor Profiler's Tracked Assets row shows the breakdown on hover. The headless `rot-render` summary prints all three.

## Measured bytes

- Probe fixture in `geometry_probe.rs`: a 100-vertex coloured UV mesh and a 60-vertex uncoloured mesh. Source 5,464 bytes, GPU 5,944. The 480-byte difference is 60 × 8. Replacing the uncoloured mesh with an otherwise identical coloured one gives source = GPU = 5,932, and 1,932 retired bytes until completion.
- Shipped examples: 11,541 glTF vertices, 9,476 of them uncoloured, so the padding costs 75,808 bytes (74 KiB) across all example assets. Counted from the glTF POSITION accessors and COLOR_0 presence, before import. For context, the [memory baseline](../PARITY-PLAN.md#memory-figures) records a 314.7 MiB cold peak RSS for the built Basic 3D template.
- Worst case: a closure of position/normal-only geometry at the 256 MiB source cap uses up to a third more vertex memory on the GPU, about 341 MiB, and up to twice that while a full replacement retires.

## Candidate design, not prototyped

Move colour to its own vertex stream, so position and normal return to 24 bytes for every mesh. A coloured mesh binds its own 8-byte stream. An uncoloured mesh binds one shared 8-byte white buffer at stride 0, the same pattern as the zero-UV and default-tangent buffers. Bind groups and pipeline layouts would not change. Costs: a fifth vertex-buffer slot in the scene, depth, cutout-shadow, selection and frame-debugger pipelines and their draw sites; a colour-stride pipeline variant for custom shaders that declare location 6, doubling their eager variant set; and the same for the cutout shadow pipelines. Built-in shaders already split coloured and white entry points, so they would need no new variants.

## Why it was not adopted

The saving is exact and small for current content, and large only for near-cap colourless imports. The cost is extra pipelines and a binding on every draw. That frame-time cost needs matched release measurements on a quiet machine. Today the workstation is shared with other agents' builds, so a frame-time comparison would not be honest. Revisit it when a project approaches the mesh cap or a measured memory peak points at mesh padding. Measure byte savings with the metrics above, and compare frame-time tails in mixed, shadowed and custom-material scenes.
