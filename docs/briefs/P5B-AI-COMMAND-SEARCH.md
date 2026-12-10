# P5B-AI-COMMAND-SEARCH — Find MCP commands by task

## Outcome

An AI client can ask Rot for a short list of matching commands and tell
which it can call directly. The full catalog remains available.

## Why

Parity adds useful operations behind `rot_tools`. A fresh client that
needs a prefab's uses or the Game camera currently reads the full nested
list, guesses a name, or falls back to unrelated reads. This is the
[next experiment in the authoring rollout](../DIRECTION.md#ai-authoring-rollout).

## Facts

- `crates/rot-mcp/src/tool_catalog.rs` lists nested commands and topics
  through `handle`. It can answer without project access. The tool
  definition already has an `arguments` object.
- `main.rs::tool_definitions`, `tool_catalog::advertised` and
  `descriptions.rs::DESCRIPTIONS` supply names, call routes and summaries.
  `tool_list_is_small_and_every_tool_is_described` enforces the 15,000-byte
  cap on the advertised response.
- The editor already exposes Find Uses through `asset_find_uses`,
  Game camera selection through `player_view_inspect`, and Create Prefab
  Variant through the advertised `scene_prefab`.

## Do

1. Measure current `tools/list` and the unfiltered `rot_tools list` from a
   pinned adapter. Keep an identical editor for the paired trials.
2. Add `{"action":"list","arguments":{"query":"prefab variant"}}`.
   Search existing command names and summaries case-insensitively.
   Require all words. Put exact names and name matches first and
   break ties by name. Reply with up to 12 names, summaries, whether they
   are advertised, and the total match count. Treat a valid no-match
   request as an empty list. Refuse blank, oversized or malformed input.
   Keep the unfiltered list, topics, `describe` and `call` compatible.
3. Put the search syntax in visible tool help and the AI guide. Keep the
   advertised tool count, budget, capability and approval paths.
4. Exercise the wire contract and a disposable editor. Compare fresh
   Codex and Claude Code sessions on the same plain prefab-use, Game
   camera and direct prefab-variant requests before and after. Count
   accepted operations, refusals, discovery bytes and fallbacks. Verify
   the named uses, camera and variant from editor receipts or saved
   files. Check native Find Uses and Create Prefab Variant with the agent
   disconnected.

## Done when

- Old list output agrees with the baseline. Filtered requests are bounded,
  deterministic and useful for both call routes. Empty and invalid
  requests give distinct results. Catalog reads do not open a bridge.
- The advertised result stays under 15,000 bytes; existing command guards
  and errors are covered by the normal MCP tests.
- The paired cases show when the smaller list helps and where each
  client still falls back. Report incomplete results against their
  actual cause. The native editor still provides the corresponding
  authored state through its usual controls.

## Not now

Protocol pagination, an external index, new commands or permission changes.

Sample: Nested Prefabs and Camera Tools.
