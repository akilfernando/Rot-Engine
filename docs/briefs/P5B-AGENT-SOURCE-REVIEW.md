# P5B-AGENT-SOURCE-REVIEW — Open a pending source review from Agent

## Outcome

A creator can open a docked Agent's pending Lua or Visual Script
proposal from Agent, then use the ordinary editor diff and apply
or discard controls.

## Why

The existing docked Lua repair trial stages a reviewed change and
posts a reply. The creator then opens AI Connection to find the review
button. The native editor already has the diff and all of its guards.

## Facts

- `component_workspace.rs::agent_pane` renders the active conversation
  and handoff controls. `component_script_review.rs::ScriptReview`
  holds the pending draft, open diff, publication and result.
- The draft carries the app's authenticated identity and document
  epoch. `trust::is_panel_name` recognizes the reserved docked clients.
  A normal turn exit can leave its review available. Explicit
  disconnect, lost access or a document transition withdraws it.
- `show_script_review_entry` opens the existing guarded diff.
  `native_connection_ui` renders that modal even when its side panel
  is closed. Both Lua and Visual Script use this route.

## Do

1. Show the existing review action in Agent when an accepted proposal
   belongs to a docked app and the current document. Reuse the existing
   diff modal and click-time origin checks.
2. Show publishing and the result in Agent when the creator opened
   the review there. Keep the existing AI Connection workflow for
   external proposals and the normal controls for closing, discarding
   and applying a diff.
3. Extend the native Agent Lua repair smoke to open the first and
   second proposals through Agent. Check the exact diff, preserve the
   source until Apply, exercise Discard, and show successful import
   and repaired Play. Check that an external source proposal still
   uses its existing AI Connection entry.

## Done when

The native creator can complete the source review from Agent, with
fresh approval for the turn and existing guards for Apply. The
review is available after the provider finishes and leaves with
its document or a disconnection. Local and hosted checks pass on
Linux and Windows. The creator guide names the entry in Agent.

## Not now

Build, Play Check and scene request cards use their existing routes.

Sample: Fix the Marker Lua fault in Button Counter and review the
one-line correction directly from its Agent turn.
