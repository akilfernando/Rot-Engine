# P5B-AI-PREFAB-READBACK — Read a saved prefab by exact ID

## Outcome

After making a Prefab Variant, an approved app can look up the returned
asset ID and read its registered source and direct base without paging the
project catalog.

## Why

In the [variant trial](../DIRECTION.md#ai-authoring-rollout), Claude made
and received a valid Evening Lantern variant. Its next exact lookup used
`asset_entry_inspect` and returned `asset_not_found`. The detailed command
already guides apps to exact asset inspection for other registered assets.

## Facts

- `rot-editor/src/scene_editor/component_mcp.rs::inspect_asset_entry`
  reads the current AssetStore row with the `asset` and `asset_revision`
  envelope. The editor adds the ordinary scene readback guards.
- The editor stores accepted prefab files by exact ID in `prefab_files`.
  AssetStore rejects prefab ID collisions with imported asset IDs.
  `prefab_variants.rs` inserts a newly saved variant before returning its
  ID. The cached accepted file has its project-relative `source` and raw
  file `hash`.
- `rot_scene::component_scene::PrefabSource::read_json` parses the accepted
  bytes. `variant_base` returns the direct root link. Resolving the prefab
  into its flattened placement source drops the link.
- `asset_reveal_request` still resolves an imported AssetStore row. The
  ordinary `asset_revision` follows that store's catalog and is not a
  distinct prefab file revision.

## Do

1. Keep the existing imported-asset lookup first and its row unchanged.
   If the accepted `prefab_files` map has the ID, return `asset.kind` as
   `prefab` with its `id`, project-relative `source`, `source_hash` and
   `base_asset_id`. A regular prefab has a null base. Read the direct
   base from the accepted document. Use the existing asset revision and
   scene envelope. Do not refresh, read the filesystem or resolve the
   full project from this exact lookup.
2. Keep the same read-only command and input schema shape. Explain the
   prefab fields in the MCP description and guide. Scope the reveal
   instruction to mesh, texture, sound and script so a prefab report
   does not imply editor reveal support.

## Done when

- Check exact lookup of a regular prefab and a variant with the expected
  direct base, raw hash and current catalog revision. Verify the unknown
  ID and imported asset paths preserve their behavior. Test the accepted
  cache survives a later disk-only edit without any inspection writes.
- With the unchanged Nested Prefabs fixture and a prior saved Evening
  Lantern variant, verify the baseline refusal and candidate output on
  isolated stdio with ordinary approval. Continue the same real Claude
  Code readback request on the candidate. Confirm its answer, the flags
  and original files, and no changes to either editor undo or disk.
- Pass local affected-package and hosted Linux and Windows checks. Keep
  the advertised tool list below 15,000 bytes.

## Not now

Models or materials, browsing new prefab information in the editor, and
expanding reveal, attachment or authoring permissions.

Sample: Nested Prefabs and the saved Evening Lantern variant.
