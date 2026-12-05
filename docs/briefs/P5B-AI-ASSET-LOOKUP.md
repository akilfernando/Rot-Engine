# P5B-AI-ASSET-LOOKUP — Follow a moved asset by ID

**Outcome.** A connected developer who knows a registered asset ID can
read its current source path and status in one call after a manual move.

**Observed on `485acf37`.** In Canopy Crossing, moving
`Assets/player.lua` and its sidecar to `Assets/Controllers/Runner.lua`
kept the accepted source hash and `player-lua` ID. Before and after
the move, a scoped adapter needed two `asset_inspect` calls and about
29 KB of results to find that one entry. The same two-page cost was
observed for the relocated `hud-hearts` texture. The four saved scenes
were unchanged.

**Facts checked.** `asset_inspection::page` returns summaries from the
accepted `AssetStore`. The store can retrieve a registered ID directly.
The same project can have separate model, prefab and material catalogs.
This brief covers entries in the `assets` list. Find Uses work stays
with the Assets parity owner.

**Do, in order.**

1. Add the hidden, read-only `asset_entry_inspect` command with one exact
   `asset_id`. Return `asset` in the same shape as its catalog row
   and the accepted `asset_revision`. Reuse the row formatter. Unknown
   IDs should say to use the registered Assets catalog. Report a known
   Missing or Invalid entry with its existing status and diagnostics.
   Use the existing connection approval. The lookup performs no import,
   filesystem access, scene edit or usage scan.
2. Cover exact argument validation, discovery through `rot_tools`,
   catalog parity for Ready and unsuccessful imports, and unknown IDs.
   Keep `tools/list` under its existing limit and the original pages.
   Point the existing AI context guide to the exact lookup.
3. Repeat the Canopy script and texture moves on disposable copies.
   Compare calls and result bytes for the same entries. In a real
   approved client, ask for the moved HUD texture's current path, status
   and ID without telling it a tool name. Open another course normally
   and confirm the same asset IDs remain in use and the editor can
   Play it. Check the saved files.

**Done when.** The direct read identifies the accepted moved source
and same ID. The existing pages, native asset move and room attachments
work through their current paths. A real app finds and verifies the address.
