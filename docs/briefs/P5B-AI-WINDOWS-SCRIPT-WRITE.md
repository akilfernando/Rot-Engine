# P5B-AI-WINDOWS-SCRIPT-WRITE — Keep a replacement bound to its Windows asset

## Outcome

An approved app can replace the registered Windows Visual Script it
inspected and read back the same ID. A newer source or a changed
registration stops publication and keeps the creator's files intact.
This gives creator-reviewed Apply a checked Windows writer to use.

## Facts

- `component_visual_script_source.rs` admits `visual_script_source_replace`
  with scene, asset and digest guards. `project_assets.rs` owns the work
  and confirms the import by ID and digest before replying.
- The existing `publish_visual_script` and `replace_catalog_visual_script`
  check the catalog and source digest. The latter checks before staging
  the replacement and does not verify the current `.rotmeta` sidecar.
- Linux reviewed writes in `project_assets/reviewed_source_write.rs`
  verify source, sidecar and staging identity at publication. The caller
  holds the catalog lock through those checks and the replacement.
- Windows `project_assets::run` already checks the captured project folder
  identity and whether the worker is still attached. `PinnedDirectory`
  rejects reparse components and holds Windows ancestor handles.
  `platform/file_identity.rs` opens leaves without following reparse
  points and reads the actual handle identity.

## Do

1. Follow the existing guarded worker publication path. On Windows,
   keep the source parent and its ancestors pinned through the write.
   Use the no-follow file helpers and the existing project identity and
   catalog lock. Keep request admission, watcher refresh and adapter
   schema as they are.
2. Validate and flush a staged replacement before the final checks.
   Recheck the registered file identity and expected raw digest, verify
   the adjacent sidecar against the accepted catalog with
   `verify_registered_source_sidecar`, and verify the staged identity
   and active worker before publishing. Replace in one step and clean up
   a refused stage. Keep the existing refusal codes and make the cause
   visible for a changed registration. Preserve the source and sidecar
   on refusal and the registered ID and sidecar on success.
3. Cover one successful exact replacement and reimport, a newer source,
   a changed sidecar before watcher reconciliation, a reparse parent
   refusal and an inactive worker. Exercise the existing MCP replace
   and readback in a disposable Button Counter project on hosted Windows.
   Compare source, sidecar and scene bytes on both success and refusal.
4. Have Astra review the Windows publication and test interleavings.
   Run focused local Linux regressions and both exact hosted gates.

## Done when

- Windows success returns the new digest for the original asset ID.
  A newer source survives, a changed registration is refused, and a path
  outside the pinned project cannot be published. Refusal cleans up the
  staged bytes. CI runs the focused Windows checks and normal adapter path.
- The native graph workflow and Linux review and replacement still pass.
- The rollout records what the hosted Windows test verified and leaves
  the creator-review proposal flow queued behind this writer.

## Not now

The proposal UI, Linux writer redesign, Lua, starter creation, or an OS
transaction for unrelated outside writers. Report the limits of the last
file check and atomic rename precisely.

Sample is a disposable copy of `examples/content/button-counter`.
