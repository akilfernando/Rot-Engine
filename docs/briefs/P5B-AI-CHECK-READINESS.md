# P5B-AI-CHECK-READINESS — Explain an out-of-date Play Check

**Outcome.** The creator can see whether Rot is waiting for the first
asset import or whether a saved Play Check no longer matches its inputs.
The agent can read the same reason through its existing tools.

**Why.** The Two Rooms trial changed the first scene and the project's
Lua resources. Both saved checks showed the same Out of date guidance.
Rot already recorded the different causes, but the editor hid them
behind a hover. An earlier trial also found that starting a check during
initial asset import could show Out of date before the catalog settled.

**Facts checked at `09b7479c`.**

- The check worker compares the saved scene, input map, resource and
  fixed-tick identities. MCP and CLI reports already carry its diagnostic.
- Single results and Run All hide the stale reason behind the same
  recapture hint. The snapshot path can reach the worker before the
  editor has its first asset catalog.
- Reopen reads the case itself. Run All prepares its own isolated asset
  snapshot. Neither needs to wait for the editor's catalog.

**Do, in order.**

1. Show the existing stale reason with the recovery hint in the single
   and Run All results. Use ordinary selectable text in the same result
   card. Preserve the existing result statuses and assertions.
2. Reuse the editor's initial asset-load state to give Run, Capture and
   Save a clear wait message before they take a snapshot. The same guard
   applies to MCP Start after its current scene and asset guards. Keep
   Reopen, Inspect, and Run All available under their existing rules.
3. Test the pending-import response, an ordinary accepted check after
   loading, and visible stale reasons in both results views. Keep the
   saved check bytes, file formats and ordinary stale detection.
4. Use a disposable copy of the Two Rooms transition from before the
   checks were refreshed. Compare the edited first room with the
   unchanged Atrium's resource-only reason. Ask a real docked app to
   identify the mismatch and the recovery step from a saved check
   result. Refresh the existing identity in Rot and replay the same
   inputs and expectations. Exercise initial loading deterministically
   if it finishes before native input can reach the editor.

**Done when.** Both reasons are visible in Rot, early Run gives a wait
message, and the original case can pass after a deliberate refresh.
The same run and inspection actions still work through MCP.

**Not now.** Changing which resources a case pins, recording gameplay
input, or allowing a check to run with a stale identity.

**Sample.** Disposable Two Rooms with its original saved checks.
