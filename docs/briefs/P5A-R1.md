# P5A-R1 · Restore the saved Level 1 Play Check

Lane Repair · Size S · Depends on P4-EXIT

**Outcome.** The checked-in Canopy test passes against current Level 1 content and still tests the original flag assertion.

**Why.** Phase 5A review refers to the saved check. The hosted relocated replay uses its inputs but does not validate its saved identity.

**Facts.**

- The editor Play Checks worker pins the saved scene, action map, resources and tick interval. A native MCP run on current trunk returned `stale` for the scene/source and resources.
- The case contains 268 input frames and expects `complete-canvas` to be enabled.

**Do.**

1. Open Level 1 from a complete disposable sample copy and wait for imports. Use Window → Play Checks. In Results, Run Saved Check confirms the stale result. In Edit Check, Reopen Check, Capture Current Identity, then Save Check. The existing worker's Load, Capture and Save with a compare-and-save receipt are an alternative.
2. Run Saved Check again. An approved MCP adapter can independently start it and inspect the operation with assertion details. Preserve every frame and expectation, and copy only the validated identity into the tracked sidecar.
3. Add one focused editor test named `canopy_saved_flag_check_matches_current_content`. Compare the tracked sidecar's four pins to the production capture path for the imported sample. Run the focused test and the normal gate.

**Done when.** The saved case passes at tick 268 with the original assertion reading true. The tracked case retains the exact frames and expectation, and future identity drift fails the focused test.

**Sample.** The checked-in Canopy Level 1 scene and sidecar.

**Not now.** Player sidecar packaging, new Play Check APIs, and the physical Windows exit checks.
