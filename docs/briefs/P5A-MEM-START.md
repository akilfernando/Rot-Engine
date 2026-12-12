# P5A-MEM-START · Lower the editor's cold memory peak

Lane Desktop performance · Size S

**Outcome.** Opening the project hub or a Basic 3D project stays within 300 MB on the reference machine with all the same drawing and editing features.

**Why.** Cold peak RSS over five trials at `cbf28852` was 304.9 MiB at the hub and 326.6 MiB in Basic 3D. Both exceed 286.1 MiB. A device allocation experiment cut both below the limit.

**Facts.** Run `python3 -m unittest discover -s scripts/tests -p test_measure_memory.py` for the measurement parser. On a clean checkout, `machine()` in `scripts/measure_memory.py` indexes an empty list for clean Git status. Both `scene_editor.rs` and `rot-app/src/host.rs` call `rot_render::configure_setup`. See `from_memory_hints` in `third_party/wgpu-hal/src/lib.rs` for Vulkan's block sizes. The Empty template can display a flat background without installing the 3D renderer. Its driver's cold shader cost is separate.

**Do.**

1. Cover clean and dirty status in the Python tests. Fix the empty output case without changing the sampling rules. Reproduce the [memory method](../PERFORMANCE.md#memory-figures) with release binaries in one checkout. Keep the before figures.
2. In `crates/rot-render/src/lib.rs` request memory-efficient device allocations for Rot's default setup. Retain requested features, validation, explicit custom allocation settings and the full scene. Do not change the bundled driver code.
3. Rebuild the same profile. Measure all four scenarios cold and warm in five trials. Check a release build without inspection separately. Exercise a large scene and the offscreen probes. Run the Gallery budget after prebuilding on a quiet GPU. Record results and exceptions.

**Done when.** The clean status test catches the previous failure. Both editor cold medians are under 286.1 MiB, Basic 3D renders and the built game still starts. The affected gate, `python3 scripts/check.py --gpu` and `python3 scripts/check.py --gpu-timing` pass. Report the separate empty-player result even if the budget remains open. Hidden windows provide no frame-rate evidence.

**Sample.** The hub, Basic 3D, Empty and a 50,000-object scene.

**Not now.** Changing the player window or graphics quality, weakening validation, driver cache tricks, changing budgets or closing Phase 5A.
