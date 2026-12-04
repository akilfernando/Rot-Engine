# P5B-AI-TOOL-DISCOVERY — Can an AI client find the operations that are not advertised?

**Outcome.** We know, from real clients and plain requests, how often an AI finds an operation that sits behind `rot_tools`, and the tool list is reshaped only as far as that evidence asks.

**Why.** The user asked on 2026-12-05 whether the saturated tool list lowers the quality of MCP use and asked for this to be added to Sol's authoring work. Written by the parity session from its own measurements; Sol owns the order, the scope and the method.

**Facts.** Measured on 2026-12-05 against a local adapter built on 2026-12-02 with a throwaway home folder; the byte cap and its test are current at `8f97638c`.

- `tools/list` is held under 15,000 bytes by `tool_list_is_small_and_every_tool_is_described` (`crates/rot-mcp/src/main.rs`). The parity session's helpers last reported 14,954 bytes. The cap dates from `31e930ff` (2026-11-19), "Advertise a compact MCP command catalog".
- In the measured build: 34 advertised tools, 14,780 bytes. Input schemas were 10,139 bytes (69%), descriptions 2,290 (15%, about 67 bytes a tool). `scene_components_edit` alone was 2,811 bytes (19%).
- `rot_tools` is described in one sentence: "List commands and reference topics, describe either by name, or call an additional command." It names no category. Its `list` returned 39 more commands and 2 topics in about 11,000 bytes. Packages since then have added more behind it (sorting layers, input actions, quality levels, timeline, music, visual scripts, reflection bakes, build and scene requests).
- The server instructions (617 bytes, outside the cap) end with "Use rot_tools to discover additional editor commands".
- Some clients do not load schemas up front: they show the model tool names only and fetch a schema on a search. For those, an operation behind `rot_tools` is not a name the search can match.
- The only discovery check the parity session found is in `31e930ff`: "Claude Code discovered, described and used the older scene_color command through rot_tools after explicit test-editor approval." The list was 32 tools and 11,345 bytes then. Parity helpers verify with a scripted client that already knows each name.
- Open rows in [follow-ups.csv](../follow-ups.csv), area AI workflow: `scene_animation_set` is not advertised (P5B-123); the flattened edit list does not say which operation takes which field (P5B-120); Tilemap paint arguments appear only in describe (2D).

**Suggested steps.** Sol decides.

1. **Measure first.** Ten or so plain requests whose answer needs a hidden operation ("make this platform one-way", "add a Background sorting layer", "let the player pick Low quality", "fill this room with tile 3", "play the Walk clip"), each run cold through at least two real clients, one of which defers schemas. Count: found on the first try, found after a retry, did it another way, gave up. Record calls and bytes read.
2. **Cheapest change, if discovery is poor.** Name the categories behind `rot_tools` where every client sees them: in the server instructions (free of the cap) and in the `rot_tools` description. Re-run step 1.
3. **Reclaim space, if the list itself is the limit.** The flattened `scene_components_edit` schema is the largest single item; say which operation takes which field, or move per-operation detail to describe.
4. **Revisit the cap** with the numbers: what each client pays per conversation for 15,000 bytes, and what advertising the most-missed operations would cost.

**Done when.** The counts from step 1 are recorded with client names and versions; any change made is re-measured; the three follow-up rows above are closed, kept or reworded on that evidence.

**Not now.** New operations, changes to what the parity packages expose, the Agent pane.
