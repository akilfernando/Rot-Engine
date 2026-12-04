# P5B-AI-PLAY-CHECK — Diagnose and rerun a named Play Check

**Outcome.** From a concrete failed Play Check, an approved app can show
what went wrong, propose a focused repair and prove the same saved check
passes after the creator reviews the change.

**Why.** A creator must be able to distinguish a proposed gameplay fix
from a result verified against the project's existing expectations.
This trial also shows which release steps still need the creator.

**Facts checked at `04a7efe4`.**

- Rot Yard's [Sliding Gate Travel](../../examples/rot-yard/README.md)
  checks the panel's local position after 120 named-input ticks.
  [Sliding Gate Motion](../../examples/rot-yard/Assets/Sliding%20Gate%20Motion.lua)
  caps travel each tick. The editor and CLI run the same saved check.
- The [MCP Play Check tools](../../crates/rot-mcp/src/play_check_tools.rs)
  start the active saved scene's check in isolation and provide a pinned
  receipt with expected and actual assertion values.
- [AI Connection](../guide/ai.md#review-a-lua-change) can review attached
  Lua. A source change makes a saved check out of date. The editor can
  capture its new saved-scene identity while keeping the same frames and
  expectations. No MCP command performs that capture today.

**Do, in order.**

1. Copy Rot Yard, run its stock **Sliding Gate Travel** check in the
   editor and verify the expected position and tick 120. Seed a slower
   gate in the copy and capture the saved scene again without changing
   the frames or expectations. Confirm a position failure rather than an
   out-of-date check or a script error. Record the actual result.
2. Ask a fresh real docked or external app to reproduce the named
   failure through Rot MCP, explain the observed difference and stage a
   focused Lua repair. Review the exact diff in AI Connection. Check the
   working file before Apply, then verify the imported version after it.
3. Demonstrate the stale receipt after the repair. Recapture the check
   through the editor with the original input and assertions. Run it again
   through the app and independently with AI disconnected. Verify the
   original requirement at tick 120 and that the named check still
   detects the seeded failure. Record approvals, actual wait and the
   creator's handoffs. Put useful directions in the creator guide.

**Done when.** The stock sample and repaired copy pass the same frames
and expectations. The seeded copy gives a useful failure. A real app
locates it without a shell, and the creator can verify the reviewed fix
with the same native check. If an existing capability blocks the trial,
record the actual refusal and open its smallest product fix before
claiming the workflow is complete.

**Not now.** Updating assertions automatically, starting builds through
MCP, general debugger additions, or changing the checked-in Rot Yard.

**Sample.** A disposable copy of Rot Yard's Lift Dock.
