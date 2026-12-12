# P5B-AGENT-REVEAL

## Outcome

A creator can take over an object or asset from the current Agent conversation on Linux and Windows. An external app's offer stays in AI Connection.

## Why

While asking Agent about one target, a creator may see another app's Show action in the conversation. The Windows receipt also sends a docked creator away from the conversation.

## Facts

At c408fc56, scene_editor/component_workspace.rs calls show_handoff from agent_pane for every offer. connection/native.rs uses the same widget. component_handoff.rs reports a platform-specific location and keeps an unscoped withdrawal notice. component_scene_request.rs already identifies a docked origin using is_panel_name and its document epoch. The bridge and both reveal commands exist.

## Do

1. Run cargo test -p rot-editor handoff::tests. Preserve the shared offer and guarded acceptance. Use the scene request precedent to scope the Agent entry and notices. Leave all offers accessible in AI Connection.
2. Point the receipt, rot_tools help and guides to the correct location. No change to arguments or permissions.
3. Extend the Button Counter app-scoped smoke with a private Agent provider and stock adapter. Check selection before and after creator action and an external offer with Agent open.

## Done when

- Both offers survive normal turn completion and reveal the exact target only on creator action. Dismiss keeps selection. An external offer and stale notices from other documents stay out of Agent.
- Focus and Enter work on a docked action. Check the native captures, guarded acceptance and stale withdrawal tests, MCP smoke and change gate. Exercise both platforms through the existing Windows job and Linux locally.

## Not now

No new tools, automatic selection, provider changes or trust changes.

Sample is a disposable copy of Button Counter.
