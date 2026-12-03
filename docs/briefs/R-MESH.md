# Reconcile GPU mesh allocation with asset admission

**Outcome.** Creators can inspect truthful mesh memory costs. A storage optimization earns adoption by preserving supported assets, pixels and performance.

**Facts at `4feeb7c3`.** [Mesh upload](../../crates/rot-render/src/asset_gpu.rs) and [vertex layout](../../crates/rot-render/src/lib.rs) give uncoloured vertices a white colour payload of eight bytes each. Source admission does not count absent colours. [ADR 0041](../decisions/0041-compact-mesh-gpu-storage.md) records the original compact-storage contract.

1. Count and report source bytes, actual live GPU bytes and retired generation bytes separately. Validate with known counts of coloured and uncoloured vertices and with live replacement. Use the accepted memory baseline for context.
2. Prototype optional colour storage or an equivalent measured implementation. Compare mixed scenes on the same hardware and release settings, including depth, shadows, custom materials and near-limit imports. Preserve existing admissible projects and appearance.
3. Run GPU probes and compare frame-time tails and bytes. Keep the accounting fix even if the layout experiment shows no useful benefit. Document the measured trade-off; seek approval before changing content admission.

**Sample.** Use an uncoloured mesh, an otherwise identical vertex-coloured mesh and a mixed scene.
