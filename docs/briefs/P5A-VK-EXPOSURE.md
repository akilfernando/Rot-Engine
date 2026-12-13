# P5A-VK-EXPOSURE · Validate auto exposure on Vulkan

Lane First desktop release · Size S

**Outcome.** A creator sees the same adaptation to bright and dark areas in Play and in a desktop game. Creating the post-processing pipelines emits no Vulkan layout error.

**Why.** All 64 offscreen probes can produce the right image yet fail validation. In a release check at `82998f8a`, Khronos reported `VUID-StandaloneSpirv-None-10684`. An offline check found the same error in one of 70 entry points, `meter`. The generated SPIR-V applies ArrayStride to an array in Workgroup storage. This also occurs before the allocation change.

**Facts.** In `crates/rot-render/src/post_exposure.wgsl`, one group of 16 × 16 invocations samples a 64 × 64 grid. A 256-element workgroup array holds partial sums. Binding 3 already stores the adapted value and average in the first two of four floats. In `post_lens.rs` the layout minimum and per-view allocation are both 16 bytes. The meter dispatch uses exactly one workgroup. The test in `post_gpu.rs` covers uniform plates, adaptation, limits and reset. Start with `cargo test -p rot-render --locked post_processing_stack_gpu_probe -- --ignored --test-threads=1` on Vulkan with the Khronos validation layer and check its raw log. Check both the validator and the image.

**Do.**

1. Add a focused regression using the engine's Naga parser and validator. Require the storage binding and its actual size to agree with the Rust layout and reject a return to the offending workgroup array. Demonstrate the failure on the current shader.
2. Keep the 16-byte header at binding 3. Put 256 scratch floats after it, one set for each view with exposure enabled. Use one Rust size for the layout minimum and the allocated storage. Preserve the single group, grid, summation order and first-frame, clamp and adaptation math. Use a uniform storage barrier after input and every reduction step. Explain why only one workgroup may use this scratch.
3. Add a spatially nonuniform input to the existing probe. Make a missing half of the reduction or a stale partial fail. Preserve the tests for adaptation, first-frame reset and disabled settings.
4. Verify generated SPIR-V and the raw Khronos log across the offscreen probes. Compare before and after in release with a varied image sequence and query timestamps on the reference GPU. Recheck Gallery timing. Have a separate reviewer check synchronization and layout.

**Done when.** The CPU regression, the mixed image check and the original probes pass. The generated meter validates under Vulkan 1.3. The offscreen log contains no validation errors with synchronization checks active. Exposure matches the reference on repeated dark, bright and spatially varied inputs. Report GPU cost and memory per view. Run `python3 scripts/check.py --base main`, `--gpu` and `--gpu-timing`.

**Sample.** Use the existing post-processing stack scenes in `post_gpu.rs` and Game and player views of Harbor Bell in a scratch project. No change to the saved look or creator settings.

**Not now.** HAL or compiler changes, relaxing validation, changes to the exposure algorithm, new settings, format changes or unrelated tuning.
