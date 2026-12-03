# Make reference-project verification discoverable and executable

**Outcome.** A reviewer can identify exactly which example projects play in the gate, which need GPU/platform checks and which serve only as import fixtures.

**Facts at `4feeb7c3`.** [A16](../PARITY-PLAN.md#4-architecture-decisions) promises headless Play for example projects. All 32 sampled content scenes loaded in the audit. Seven filenames had no literal reference in the scanned sources; that search does not establish a missing test. [The gate](../../scripts/check.py) already runs workspace tests and separate Vulkan checks.

1. Inventory projects, existing tests and dynamically discovered coverage. Give each runnable reference project a named exercising route, or document a specific qualification exception. Reuse existing tests and avoid duplicating expensive platform runs.
2. For uncovered playable examples add a narrow headless behavioral assertion at a known tick. For Bridge Delivery, check a crossing; for a two-camera sequence, check the directed camera at a cue. Keep render-only checks in their appropriate GPU or hosted route.
3. Show that a deliberate sample behavior regression fails the assigned check, restore the fixture, and run the gate. Align A16's wording with the resulting inventory.

**Sample.** Use the tracked projects under examples/. Preserve separate manual and physical-hardware qualification.
