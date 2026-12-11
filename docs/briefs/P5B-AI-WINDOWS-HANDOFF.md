# P5B-AI-WINDOWS-HANDOFF — Review an external app handoff in Windows

## Outcome

An approved local AI app can offer an exact registered asset or scene
object to the creator in Windows AI Connection. The creator chooses
Show in Assets or Show in Hierarchy to take over at that target.

## Why

The Linux handoff trials let the creator inspect and continue work on
the exact item referenced by the app. Windows already connects approved
apps, but its editor refuses these handoff operations. Creators need
the same way to take over work on Windows.

## Facts

- `component_handoff.rs`, `nonvisual.rs` and `connection/native.rs`
  hold the existing pending offer and native review path. The editor
  already shares platform-neutral Assets and Hierarchy reveal.
- `asset_reveal_request` uses the exact asset ID, asset revision,
  scene revision and session token. `scene_object_reveal_request` uses
  the object ID and scene guards. Both return `awaiting_creator`.
- In `bridge.rs`, the offer retains its originating authority. Local
  review rechecks consent and the pinned authority under their locks
  when the creator activates the reveal. Normal adapter EOF permits an
  already admitted offer to remain. Explicit disconnect, revocation or
  a retired document/endpoint invalidates its offer.
- The existing Windows `mcp_sessions_smoke.py` run uses the private
  named pipe, disposable Canopy Crossing, app-scoped inspection,
  ordinary approval and SwiftShader. It already verifies two
  independent approved apps and explicit and UI disconnect.
- On the combined Lua revision, all five Linux handoff tests and both
  bridge review authority tests passed.

## Do

1. Follow the Linux-only gates from the existing dispatch, offer state
   and poll through native AI Connection and authority withdrawal.
   Enable those same paths for Windows. Preserve the live-edit,
   maximized-Play, stale-document, catalog, target and consent checks.
2. Keep AI Connection review reachable on both platforms. Direct the
   Windows result and guide to AI Connection. Keep the Linux Agent
   panel as another path to the same review.
3. In the existing native smoke, offer Canopy's registered
   `platformer-progress-lua` and a currently unselected coin with the
   exact inspected guards. Verify staging preserves selection, then
   use the native review to prove the exact target. Verify a confirmed
   originating-app disconnect withdraws its offer, and a sibling
   disconnect preserves the other app's pending offer. Keep the scene
   revision and authored bytes throughout the reveal actions.
4. Run the focused handoff and bridge tests on Linux, a Windows
   cross-check if the existing toolchain supports it, the independent
   authority review, and the exact hosted gate including native smoke.

## Done when

- App-scoped Windows verification reaches both actions with the
  stock adapter, proves the exact target after creator activation and
  independently verifies originating and sibling disconnect behavior.
- The Linux regressions and existing normal EOF vs explicit disconnect
  and revocation tests pass. Affected local and hosted checks pass.
- The user-facing guide describes the Windows review location.

## Not now

Docked providers on Windows, macOS support, transport or trust
redesign, or source editing and new project permissions.

Sample: disposable Canopy Crossing Level 1 in the existing independent
AI session smoke, with Progress Lua and two coins.
