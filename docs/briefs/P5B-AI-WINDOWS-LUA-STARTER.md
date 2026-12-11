# P5B-AI-WINDOWS-LUA-STARTER

**Outcome.** A Windows creator can ask Agent to create and attach a
project Lua starter. An approved app can read the registered source and
prepare its implementation through the existing Lua review.

**Why.** Windows can diagnose and review repairs to Lua that already
exists. The explicit starter command is the next missing step for
authoring a new behavior inside the editor.

**Facts.** The existing `lua_script_create` operation accepts the
`plain` and `walk_controller` templates. The Linux implementation in
`component_script_create.rs` uses the Assets worker, holds the request
commit through import, and returns the source path, asset ID, catalog
revision and digest. The Linux general file-action job is platform
specific. Windows has the Assets worker and live Lua inspection.
`PinnedDirectory` and the Windows project publisher already support
held-directory checks and no-clobber publication.

**Do.**

1. Share the starter catalog and the Lua request guards. Keep creation
   confined to regular project folders under Assets. Preserve existing
   selections and keep creation out of scene Undo. The subsequent
   component attachment uses normal Undo.
2. Add only the Windows worker path this operation needs. Pin the
   project and destination, retain the accepted catalog check, and
   publish the built-in source without overwriting a file or claiming
   an existing sidecar. Confirm the exact imported script before
   answering. Preserve cancellation before admission and drain any
   admitted publication before changing documents.
3. Update the tools and creator guide. Reuse the existing operation and
   template names and keep the advertised catalog within its budget.
4. Use a disposable Windows Button Counter copy and the stock adapter.
   Create a named plain starter in a sample Assets folder, read its
   accepted source, attach it to an object and advance Play. Keep the
   original project files unchanged.

**Done when.**

- A Windows Agent turn requires the normal project approval and creates
  exactly one ready starter with the requested name, ID, path and digest.
  Exact inspection and attachment work without a separate import step.
- Stale and occupied requests cannot publish. Focused Windows tests
  cover both templates, source and sidecar collisions, and a replaced
  or redirected destination. The ordinary Linux path still passes.
- The local gate and hosted Linux and Windows checks pass. Inspect and
  record the native Windows evidence and its provider.

**Not now.** Visual Script creation on Windows, general Windows asset
file operations, new templates or changing the reviewed Lua write path.
