# Reduce rendering cost while preserving the authored look

The December 2 rendering direction separates quality from art direction. Scene Display currently applies the entire `PostProcess::performance()` value. This restores neutral grading, disables authored effects and selects FXAA. Cinematic deliberately authors a complete look.

1. Reproduce from a saved Surface HDR scene using a non-default tonemapper, grading, bloom and AO. Trace the native draft/apply path and the existing guarded MCP Scene Display edit.
2. Make the Performance action change the sampling/AA setting only. Preserve all authored display, grading, bloom, AO, material, lighting and shader values, including unapplied draft edits. Keep the explicit Cinematic look and serialized files compatible. Name or explain the action so its effect is discoverable. The agent can use the existing guarded state-edit mechanism when it provides the equivalent result. Avoid an additional command if it duplicates that capability.
3. Exercise applying the change, Undo and save/reopen. Verify a non-default grade, the AA value and stale edit protection where applicable. Check existing package/export tests and a representative editor/built result. Compare at identical resolution and framing. This package establishes the fidelity contract and makes no universal speed claim.
