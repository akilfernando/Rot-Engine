# Make large subtree delete and Undo scale with scene size

**Outcome.** Moving an otherwise identical subtree to the beginning of a scene file should not make Delete and Undo stall.

**Facts at `4feeb7c3`.** [ComponentSession::remove_subtrees](../../crates/rot-scene/src/component_session.rs) marks descendants once, then emits individual removals. Vec::remove and its inverse insert shift surviving nodes repeatedly. The duplicate path already moves ordered batches. A release session benchmark measured median front/back deletes of 641.60/6.48 ms and Undo of 643.37/0.68 ms for half of 20,000 objects.

1. Reproduce with 5k, 10k and 20k nodes, one subtree containing half the scene, placed first or last. Alternate order over five release trials. Time the actual session delete and Undo outside fixture creation. The previous result is a baseline on the i9-13900H.
2. Use an ordered bulk change and inverse that move survivors once. Cover interleaved siblings, overlapping selections, Timeline cleanup, designated cameras, prefabs and rollback after invalid edits.
3. Compare resulting content and exact order after Undo/Redo with the previous semantics. Verify a native delete and the corresponding guarded edit on disposable content. Re-run paired timings, including the cheap tail case, and the gate. Retain the change if front-case timings improve materially without a material tail-case regression.

**Sample.** Generate the identical hierarchy in both orders. Keep whole-scene validation in this repair.
