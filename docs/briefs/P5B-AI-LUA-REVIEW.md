# P5B-AI-LUA-REVIEW — Review an agent's Lua change in Rot

**Outcome.** An approved app can propose one edit to an existing runtime
Lua asset in the current Linux project. The creator can see the exact diff
in AI Connection after the turn, then Apply or Discard. The accepted edit
imports through Assets and can be played and built normally.

**Why.** The Basic 3D Walk Controller already works from the editor and
through MCP. A real client made it walk and another trial verified the
Inspector handoff. Extending it with a distinct behavior such as sprint
still requires a person to edit the file. Let the agent offer the change
while the creator keeps control of the script that will run.

**Facts checked at `2896357b`.**

- [The MCP create schema](../../crates/rot-mcp/src/visual_script_tools.rs)
  accepts the built-in Lua starter. Source inspect and replace are for
  Visual Scripts. The [dock](../../crates/rot-editor/src/scene_editor/agent_panel/process.rs)
  hosts both providers through MCP.
- [The accepted Script snapshot](../../crates/rot-assets/src/lib.rs)
  already returns stable asset ID, metadata, digest and source. The
  [Visual Script worker](../../crates/rot-editor/src/scene_editor/project_assets.rs)
  confirms the new digest only after targeted reimport. Its existing
  path-based write is specific to Visual Script. The Linux asset worker
  already has a held project directory and opens project folders beneath it.
- [The bridge](../../crates/rot-editor/src/bridge.rs) retires a docked turn
  on ordinary completion. The review item is a local draft with a
  second, native authorization. [Decision](../decisions/2026-12-04-reviewed-lua-proposals.md).

**Do, in order.**

1. Reproduce the source-edit gap from a disposable Basic 3D Walk Controller.
   Confirm the existing native way to edit its source and the built-in
   starter's held-key movement.
2. Add `lua_script_source_inspect` and `lua_script_source_propose` under
   `rot_tools`. Inspect only accepted, attached runtime `.lua` asset
   bytes under normal `Assets/` folders. Page with the existing source
   digest and UTF-8 byte offset contract. Propose one immutable replacement
   using asset ID, the scene and asset pins, source digest, and text with
   optional ordered UTF-8 byte range. Use the existing source and transport
   bounds. Check Lua text syntax without running the source. Answer
   `awaiting_review` and a proposal ID. A second proposal returns
   `proposal_busy`. Editing permission and lease admission apply to the
   proposal. The model has no Apply operation.
3. Show the proposed path, trusted app name and exact changed lines in AI
   Connection. **Apply** and **Discard** act on the displayed proposal.
   Keep it through ordinary turn completion. Discard it on explicit
   Stop or disconnect of its origin, explicit revocation, Stop Listening,
   document retirement or project switch. Keep the UI reachable by keyboard
   and allow dismissal of review without accepting the draft.
4. At local Apply, recheck the exact document, scene and accepted catalog,
   script binding and original file digest. Work while stopped and within
   the existing publish lifecycle. Reuse a held project directory, no-link
   traversal and descriptor-relative read and replacement. Keep the old
   document attached through an admitted write. Report a conflict with
   the newer source intact. Confirm success only after reimport matches
   the proposed digest. Distinguish any write with unconfirmed import.
5. Have signed-in docked Codex propose a sprint change using Rot only.
   Review after the turn, apply and verify normal versus sprint movement.
   Try the same review with an approved external client, including Discard
   and an external editor change before Apply. Reopen the project and
   verify the same behavior in a relocated Linux build. Document the
   workflow, run focused refusal and cleanup checks, independent review,
   the change gate and a native smoke.

**Done when.**

- Stock walking, manual source editing and catalog IDs still work. A real
  client can propose a new behavior from the existing Lua source and the
  creator can see and choose its diff after the turn.
- Invalid, unauthenticated, stale, wrong-document or displaced-file
  operations leave source untouched. Stop, revocation and close clear
  waiting drafts. Cancelled or rejected proposals do not write. No native
  action may approve a substitute behind the displayed diff.
- The approved edit persists, imports as the same asset and changes Play
  and a relocated build. If a write reached disk but acceptance is
  unresolved, the creator sees that outcome and Rot does not replay it.

**Not now.** Creating arbitrary files or Lua modules, editing Editor Scripts,
direct provider filesystem access, accepting several edits at once, or new
platform support. The existing manual Lua editing path stays available.

**Sample.** [Basic 3D Walk Controller](../guide/walk-controller.md).
