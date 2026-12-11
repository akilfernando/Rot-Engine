# P5B-AGENT-CONSOLE-FAULT — Draft with a selected Console fault

## Outcome

A creator can select a Lua runtime fault in Console and bring the exact
source and line into an editable Agent draft. The creator reads the
reference in Agent and chooses when to Send and approve a turn.

## Why

The Basalt Pass review demonstrated a Lua fault followed by a one-line
reviewed repair. Console already identifies the source and line. The
creator currently has to re-enter those facts or ask the agent to
reproduce the fault. The handoff should use the fault the creator saw.

## Facts

- `component_chrome.rs`, `log_frame_messages`, sees the typed
  `rot_behavior::Diagnostic` and an exact matching `ProjectSource`
  from `RuntimeUi::project_error_source`. Console currently stores
  message text and a location. Ordinary script logs also have locations.
- `console.rs`, `Console::ui`, already shows Open Source beside the
  selected detail and dispatches requests through `component_dock.rs`.
- `ProjectSource::observe` compares the captured asset and digest with
  the current catalog. It reports Changed or Unavailable. Approved source
  reads are the authority for the actual file when the turn begins.
- A Console row may outlive a run. A runtime frame can belong to a scene
  reached after Play changes scenes. `document_epoch` and the frame's
  scene identity can fence the reference to the authored document.

## Do

1. In a disposable Basalt Pass copy, misspell `controller:move` as
   `controller:mvoe` in `Assets/Walk.lua` and trigger the fault through
   native Play. Inspect the selected Console row alongside a seeded Agent
   draft. Record the existing source action and exact fault.
2. Capture the typed current-scene runtime fault when it reaches Console.
   Add **Draft in Agent** beside Open Source for the selected eligible
   row. Keep ordinary messages and source navigation working. Check the
   document and exact catalog digest at handoff and before Send. Ignore
   faults belonging to other runtime scenes or an earlier editor document.
3. Open Agent with one visible, removable fault reference. Keep a nonempty
   draft byte-for-byte. Offer a short editable request in an empty draft.
   Pass bounded diagnostic data separately from the creator's request,
   including the exact script asset, project-relative source, line and
   captured digest. Use ordinary Send and transient approval. Point the
   agent to an exact current-source read before proposing any change.
4. Update the existing AI guide for the explicit handoff.

## Done when

- Tests distinguish an actual project-backed runtime fault from a generic
  script log, changed digest, different document and a post-transition
  fault. Removing the reference or sending with an invalid one leaves
  the creator's draft usable. The request and diagnostic stay separate.
- App-scoped Linux checks verify keyboard reach, exact source and line,
  preservation of existing draft, and visible removal. The handoff yields
  zero provider launches, approvals and file writes until deliberate Send.
- A stock docked provider receives one transient approval, reads the
  exact broken source and leaves the smallest correction for Lua review.
  The creator applies it and runs the original saved Play Check. Verify
  scene and check bytes against the original.
- The affected local and exact hosted checks pass.

## Not now

All Console messages, multiple fault attachments, automatically sending,
persistent conversation fault attachments, new MCP actions or direct Lua
file writes.

Sample: disposable Basalt Pass, Wayfarer, Walk.lua and Grounded Dodge.
