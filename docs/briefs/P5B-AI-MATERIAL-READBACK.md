# P5B-AI-MATERIAL-READBACK — Read one registered material by ID

## Outcome

An approved AI app can read an attached material's exact registered
identity and effective instance entry without paging through the catalog.

## Why

In the Worn Red attachment trial, Codex tried an exact asset lookup,
received asset_not_found and recovered with the paged material list.
The creator had already supplied the exact material ID by attaching it.

## Facts

- `component_mcp.rs`, `inspect_assets`, lists accepted material files
  and their resolved instance metadata. It gets the effective hash from
  `material_resolved` without re-reading source. Broken instances stay
  outside that accepted map.
- `inspect_asset_entry` supplies the approved exact read for imported
  assets and prefabs. Imported IDs have priority over prefabs when the
  catalogs share an ID. The command is available through `rot_tools`.
- The Agent material attachment sends the exact ID and kind `material`
  and currently names the paged `asset_inspect` route.

## Do

1. Reproduce the accepted Worn Red entry in the paged catalog and refusal
   from the existing exact read. Use an isolated material instances copy
   with an identically named file and another ID.
2. Offer one resolved material entry through `asset_entry_inspect`.
   Reuse the paged material metadata for name, source, effective hash,
   and authored instance parent and overrides when present. Add its
   kind and raw source hash in the exact entry. Preserve the old ID
   priority and allow `kind: material` for the material namespace.
   Keep the current approval, revision envelope and existing exact
   argument shape. Use accepted memory without project enumeration.
3. Point material attachments and the guide to the exact, typed route.
   Keep the paged catalog and other kinds unchanged.

## Done when

- An exact read matches the paged registered entry and accepted hashes,
  and `kind: material` selects the right type on a cross-kind collision.
  Unknown and unresolved materials are refused without changing files,
  the scene, Undo, or the asset revision.
- A real client after ordinary Allow Once reads the attached Worn Red
  by ID through the focused route and reports the registered source and
  direct parent. Verify against the fixture and check the reply size.
  Record any extra catalog fetch or retry.
- Run the affected local and hosted checks and verify the old exact
  lookup, paged catalog and advertised tool budget remain good.

## Not now

New material mutations, revealing material rows from outside Agent,
reading unregistered scene materials or changes to saved formats.

Sample: Material Instances and Worn Red with a same-basename decoy.
