# P5A-DRAW-GROUPS · Reduce draw preparation in large scenes

Lane Performance · Size S

**Outcome.** Leave more of the frame for the editor and game in scenes with no material definitions. Keep the same visible pixels, draw order and shadow casters in the editor and player.

**Why.** A creator blocking out a large level may place thousands of stock or imported meshes and vary their colors before adding materials. At 50,000 objects, preparing the mixed scene consumes about half the 16.67 ms frame budget on this laptop. This is a CPU cost before presentation and authoring UI. The focused editor target remains a separate check.

**Facts.** At `e7c8958b`, `crates/rot-render/src/lib.rs::build_draw_groups_inner` groups non-blended draws by mesh key, primitive, binding, double-sided flag, alpha mode and casting. If `scene.materials` is empty then the lookup returns None even for an unknown ID. `draw_material_binding` returns the same sampling=1 default, double-sided is false and alpha is opaque. The remaining keys are ordered. The capture path also builds source rows. Preserve their exact alignment. Keep existing selection, occlusion, LOD, skin, sprite, foliage, particle and shadow handling.

In a private experiment, reducing just that ordered key for empty material libraries outside capture improved p50 CPU preparation in two matched sets of four runs each. In the second, mixed 50k went from 8.71 to 7.34 ms and the stock scene from 4.70 to 4.12 ms. Earlier experiments using cached consecutive entries and extra bucket indirection gave no reliable gain. Reconfirm using the proposed source.

**Do.**

1. Compare the same draw data when the material library is empty and with an unused material forcing the full path. Include nonconsecutive matching draws, different primitive and imported geometry, unknown IDs, transforms and instance color, casting and shadow-only draws. Verify keys, order, ranges, instance bytes and captured source order. A material actually in use must keep its own binding, alpha and sidedness. Cover LOD or foliage and mixed visibility using the existing tests.
2. Keep one construction and accumulation path and use a reduced ordered key only when the omitted fields are constant. Avoid new passes, per-object allocations, global state, cached scene identities, changes to the GPU interface or reordering. Leave the general case and capture exact. Recheck the tests from step 1.
3. Run the release benchmarks in `crates/rot-render/README.md` and alternate before and after on the same 5k and 50k workloads, the mixed 50k scene, and a scene with materials. Record hardware, workload, CPU p50/p95, frame time and draw counts. Compare offscreen images of identical inputs. Investigate regressions. Run the full gate and all GPU probes. Obtain independent review of group ordering and capture invariants.

**Done when.** Exact parity checks and probes pass. Both large scenes reliably prepare faster across matched runs without a material slowdown on the other workloads. If the gain fails to repeat or correctness is uncertain, leave the old renderer intact. Report any remaining budget gap without turning offscreen timings into editor frame rates.

**Sample.** The generated 5,000 and 50,000 object benchmark scenes, the mixed 50,000 object saved scene and a material-bearing scene.

**Not now.** New rendering features, changing visible quality or revising the editor frame budget.
