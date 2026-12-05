# P5B-AI-SHARED-LUA — Review shared project Lua

**Outcome.** An approved app can read a project Lua module by its asset
ID and propose a diff. The creator can apply it once and see the same
change wherever the module is used.

**Why.** Canopy's menus and courses already share a progression module.
A Linux baseline found it in the asset catalog but both source operations
rejected it because no open scene component attaches it directly. The
same app could inspect the attached menu script. The module's bytes
were preserved.

**Facts checked at `b7a24689`.**

- `component_lua_review.rs` ties inspection, proposal and revalidation
  to a matching attachment. The predicate also excludes Prefab Mode.
- `AssetStore::ready_script` returns accepted catalog source. The runtime
  admits project `Assets/**/*.lua` modules independently of attachment.
  Actual `require` paths are resolved when scripts run.
- `project_assets/lua_source_write.rs` already publishes nested script
  assets after checking accepted bytes, live source and metadata identity,
  and confirms reimport of the same asset ID. The local diff and Apply
  path already pin the editor session, revisions and digest.

**Do, in order.**

1. Use the same catalog-ID route for any Ready, visible lowercase `.lua`
   source under the approved project's `Assets/`, including unattached
   scripts. Keep the Prefab Mode exclusion and accepted-source read.
   Reuse one eligibility check during inspection, proposal and Apply.
   Keep source requests bound to a catalog ID and the current project.
2. Keep the existing reviewed diff, creator Apply, stopped-Play guard,
   source and metadata checks, and same-ID reimport. Add checks for
   an attached script, a shared module, a never-attached Lua asset,
   and a refusal outside the accepted scope. Check that a stale draft
   cannot replace a conflicting manual file edit.
3. Update the existing hidden command descriptions and Lua review
   guide. Explain how to find a module ID and inspect its accepted source.
   Keep usage counts about direct attachment. Document the review scope
   in terms of the catalog rather than a complete dependency map.
4. Make a disposable two-scene project with an attached caller in each
   scene and one shared module. Ask a real app to propose a small shared
   change. Show the exact native diff, Apply, and run the same checkable
   action in both scenes after reopening. Verify that the module retained
   its ID and path and the caller files and scenes kept their contents.
   Stage a second diff, edit the module independently, check its refusal,
   and reconnect to read the newer accepted source. Smoke the first
   approved change in a relocated Linux build.

**Done when.** A real app reads and proposes a shared module edit through
Rot. Creator Apply changes the shared behavior in both scenes. A conflict
preserves the creator's source. Native and MCP checks cover the existing
review and project boundaries.

**Sample.** Use Canopy Crossing for the stock refusal and a disposable
Two Rooms copy for the shared behavior and conflict.
