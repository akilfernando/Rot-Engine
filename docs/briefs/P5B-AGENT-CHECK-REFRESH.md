# P5B-AGENT-CHECK-REFRESH — Review a saved Play Check refresh in Agent

## Outcome

A creator reviews and confirms or dismisses a docked Agent's request to
refresh an out-of-date saved Play Check without leaving the conversation.

## Facts

- `component_play_check_refresh.rs` prepares the named review and renders
  its changes and Confirm/Dismiss controls in AI Connection. It pins the
  original authority, document epoch, scene revision and asset identity.
- The signed-in Rot Yard trial found and prepared the request from a plain
  prompt. The creator still had to open AI Connection. The existing review
  keeps recorded inputs and expectations and approves only the new identity.
- `agent_pane` in `component_workspace.rs` already presents reviewed
  source actions. `Authority::client_name` provides the authenticated app
  identity and `trust::is_panel_name` recognizes reserved Agent clients.

## Do

1. Offer the existing review from Agent for a docked request in its active
   document. Name the saved check and show what will change and what is
   retained. Keep confirmation and dismissal keyboard usable in the compact
   dock. Report the actual review location in the request response.
2. Reuse the confirmation and dismissal handlers and their authority and
   saved-data checks. Keep the external AI Connection workflow and leave
   the case bytes unchanged until confirmation.
3. Extend the Rot Yard native smoke to exercise the docked route after
   provider completion, Dismiss, Confirm and replay. Keep the existing
   external refresh smoke and verify its review is absent in Agent.
4. Update the creator guide and repeat the docked request with signed-in
   Codex in an isolated Linux copy. Use the hosted Windows fixture to check
   the same docked controls and replay.

## Done when

In Rot Yard, the dock names Sliding Gate Travel and says that it keeps the
inputs and expectations. Dismiss preserves all bytes. A new request survives
provider completion. Confirmation refreshes only the saved identity and
the same 120 frames and two assertions pass. External and docked requests use
the correct review surfaces. Linux and Windows checks pass.

Sample: Rename the Lift Dock Camera in the Inspector, then ask Agent to
prepare a refresh of the saved Sliding Gate Travel Play Check.
