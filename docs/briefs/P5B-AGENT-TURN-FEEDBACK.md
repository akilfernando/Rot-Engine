# P5B-AGENT-TURN-FEEDBACK — Keep docked turn feedback in Agent

## Outcome

A docked turn shows progress and its result in Agent. External app
connections continue to announce arrival and departure.

## Why

The native prefab attachment captures showed a completed answer next
to a “Codex in Agent disconnected” toast. The read succeeded. The dock
starts a fresh session for each Send, so those transport changes occur
in routine authoring and compete with the result in the transcript.

## Facts

- `ai_indicator.rs::refresh_ai_status` reads approved native peers.
  `AiStatus::set_connected` currently announces the first change in its
  connected list. That same list drives the indicator tooltip.
- `trust::is_panel_name` recognizes the two reserved Agent identities.
  The bridge approves those identities only with the active editor-owned
  turn credential. Classify from that identity rather than display text.
- `agent_panel.rs` already shows starting, request activity, completion,
  Stop and errors. AI Connection separately shows the live peer and
  approval controls.

## Do

1. Limit connection and disconnection toasts to external peers. Keep
   every approved peer in the indicator and leave the existing activity,
   approval, stopping and failure feedback on its current path.
2. Check external toast order when a docked peer enters or leaves in
   the same update. Prove transition to a docked reply and back to the
   draft without the transport toasts in the native editor.
3. Extend the existing Agent native smoke to exercise the result on
   Linux and Windows. Keep external approval and disconnect coverage.

## Done when

Focused tests cover mixed and docked-only transitions. Native Agent
approval, a readable reply, Stop and external connection notifications
are verified. The local and hosted workspace checks pass.

## Not now

Changes to provider execution, peer approval and connection lifetime.

Sample: Ask Agent about Blue Stall in Nested Prefabs and read its result
as Agent returns to the composer.
