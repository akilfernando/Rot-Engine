# P5B-AI-BRIEF — Agree on a playable first deliverable

## Outcome

A broad creation request in Agent leads to an editable brief. Start sends the answers and begins work in one action. Clear edits stay direct.

## Why

A creator who asks for a game should know what they can play at the end of this pass. They should be able to change the proposed rules and look without restating their request.

## Facts

- At 9d011aba, AgentPanel::context in crates/rot-editor/src/scene_editor/agent_panel.rs supplies a bounded request and three recent turns. Host::tick_agent_panel retires a panel peer at the end of a turn.
- rot_tools routes additional operations using tool_catalog.rs. The editor checks the peer and document in the ordinary bridge dispatch. A tool call cannot wait indefinitely for an answer.
- rot_support::authoring_guides::search serves the bundled guide index. The source of the reported personal-skill message is unknown.

## Do

1. Start with cargo test -p rot-editor agent_panel. Add a guarded agent_brief_request operation for the active docked turn using the existing rot_tools schema, dispatch and owner checks. Return awaiting_answers immediately. Never parse assistant prose. Reject invalid, duplicate and stale cards.
2. Tell installed providers to use it before editing for new game and genuinely ambiguous creation requests. Include the built-in guide choices and checks directly. Keep bounded tasks direct.
3. Show Scope, Mechanics, Presentation and the editable finish line in Agent. Offer a polished vertical slice, wider prototype or full game, recommendations and free text. For a full game show ordered milestones starting with the playable deliverable.
4. Bind the answers to the original request, provider and document. Start a fresh ordinary turn with typed answers on Start. Preserve existing approval, attachments, cancellation and failure recovery. Cancel restores the request. Make all controls reachable in compact docks.
5. Update Help and MCP guidance. Extend the native Agent smoke and test with a real client on a disposable project.

## Done when

The broad request produces one card and no project edit before Start. Changed answers reach the execution turn once. A fresh bounded edit bypasses the card. Enter, Escape, Tab, interrupted turns, malformed arguments, scene changes and failed starts have coverage. Check screenshots at 1280×800 and 1920×1080, mcp_smoke.py and the branch gate.

## Not now

Goal persistence, autonomous continuation, approval changes and Preview have separate checkpoints.

## Sample

Use a disposable Button Counter copy for the transport smoke and ask for an original poker-inspired card game. A person can cancel and continue by hand.
