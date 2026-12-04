# P5B-AI-BUILD-REQUEST — Let an approved app request a standalone build

**Outcome.** From a saved project on Linux, an approved app can ask the
creator to build it. The creator opens Rot's ordinary Build card, checks
what will ship, chooses the destination and starts the build. The app can
follow the particular request to its outcome.

**Why.** In the release trial an app can run a saved gameplay check, but a
client with only Rot MCP has no way to hand the same project to the native
builder. Build status alone can describe an older, unrelated operation.

**Facts checked at `4e52c54e`.**

- [Export tools](../../crates/rot-mcp/src/export_tools.rs) expose the
  read-only `creation_export_inspect`. The generic legacy start and
  cancel names remain retired.
- [File → Build](../../crates/rot-editor/src/scene_editor/component_workspace.rs)
  opens the existing Build card. The
  [builder](../../crates/rot-editor/src/scene_editor/component_build.rs)
  verifies saved project inputs, stages output and publishes it without
  replacing an occupied destination. The current or last native build in
  its inspect response has no request identity.
- [Local review admission](../../crates/rot-editor/src/bridge.rs) already
  orders a creator's confirmed action against revoke, normal owner exit
  and retirement on Linux. [Reviewed Lua](../../crates/rot-editor/src/scene_editor/component_lua_review.rs)
  uses it for a proposal that survives a finished provider turn.

**Do, in order.**

1. On a disposable Canopy Crossing copy, confirm an approved MCP app can
   read Build status but cannot request the build. Build normally once to
   get a real earlier receipt and a relocated replay reference.
2. Add `creation_build_request` and `creation_build_request_inspect`
   through `rot_tools`. A saved-scene request uses current session, scene
   and asset guards. Accept one pending request for the document. Return
   its ID and make its requesting app visible in **AI Connection**.
   Inspect by that ID returns its actual pending, cancelled, running or
   final state and published location when available. Keep the existing
   generic Build inspection and the primary catalog size.
3. Route the creator's **Review Build Request** action through the normal
   Build command. Show the startup scene and native options, and keep
   output selection and the final Build click in the creator's hands.
   A request performs no filesystem publication or focus change by itself.
   Recheck document and saved inputs before admitting the worker. Reuse
   native no-replace publication and local cancellation. Attribute
   completion only to the exact worker admitted for that request.
4. Prove native Build still works with AI disconnected. In a real docked
   turn request a build, finish the turn, then review, choose a disposable
   destination and press Build. After a fresh approved turn, read the
   exact receipt and verify a moved copy with the standalone replay.
   Review authority independently. Exercise unapproved calls, busy or
   stale requests, explicit revoke before Build, document replacement,
   stale saved build inputs and cancellation or a competing destination.

**Done when.** The real app can request, finish its turn and later identify
the build the creator started. The saved game replays from the relocated
output. A request alone writes no build and grants no output or launch
authority. A changed or retired scope cannot start a new worker, and an
old native build cannot fulfill a request. The editor keeps ordinary Build
and cancellation behavior. Run the focused regressions, native smoke and
change gate, and report the platform scope.

**Not now.** Caller paths or launcher options, remote cancellation,
automatic saving or launching, remote deployment, or changing approval
scope between documents.

**Sample.** A disposable copy of Canopy Crossing.
