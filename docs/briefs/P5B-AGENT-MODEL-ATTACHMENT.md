# P5B-AGENT-MODEL-ATTACHMENT — Attach an exact imported Model

## Outcome

Attach a registered Model from Assets to the Linux Agent draft. A fresh
approved turn can read its exact project path and accepted import setup
when another model has the same filename.

## Facts

- `component_assets.rs` marks the Model rows from `AssetStore::models()`.
  A file with a model extension can also appear before an import is
  accepted. Use the accepted row and `AssetStore::model(id)`.
- The current typed attachment uses ID, category and source to resolve
  the displayed reference and recheck it between Send and startup.
  Bare IDs can overlap file-backed asset namespaces. The selected-row
  shortcut already refuses an ambiguous ID. The context action carries
  the clicked row's category.
- `asset_entry_inspect` currently has exact imported asset, prefab and
  material lookup, with an explicit material namespace. Model data is
  only on paged `asset_inspect`. A full model can hold 256 clips, so the
  exact read needs a compact result.
- Generated LODs has `Assets/Rock.glb`, registered as `lod-rock`, with
  50% and 25% LODs. Its GLB has one node and one material, with no clips.

## Do

1. Add `kind: "model"` to the hidden `asset_entry_inspect` schema and
   validation. Resolve only the accepted model with that ID. Return
   ID, kind, current registered path, accepted hash and status, node,
   material, skin and clip counts, Import Scale and generated LOD ratios.
   Preserve current scene and asset guards and the existing default and
   material lookup precedence. Keep detailed model pages as they are.
2. Add the typed Model attachment through the existing asset resolver,
   Assets menu, palette and remappable action. Resolve the active
   accepted model when showing the attachment and when starting a turn.
   Preserve the current selection when attaching by context. Keep the
   ambiguous selected ID refusal and give same-ID typed tiles distinct
   UI identity. Show the full project path in the attachment tooltip.
   Send only the bounded model reference and exact lookup instructions.
   Leave saved conversation format and provider access unchanged.
3. Add focused tests for exact model lookup and typed attachment, a
   pending or unregistered model, same-ID namespaces, and stale or
   replaced attachment handling. Verify the advertised tool list stays
   byte-identical and the model reply is bounded for large catalogs.
4. Drive the actual editor in a private Linux display. In a disposable
   Generated LODs copy, add a byte-identical `Assets/Decoy/Rock.glb` with
   a distinct ID and 75% LOD, plus another model to select. Check Assets,
   palette, remap and removal. Give stock docked Codex Allow Once and
   ask for the attached path and LOD percentages. Verify its exact call
   and result, and compare the scene and authored assets before and
   after. Run both exact hosted gates.

## Done when

- Codex reads `lod-rock` with `kind: "model"`, reports `Assets/Rock.glb`
  and 50% and 25%, and leaves the disposable project intact.
- The attachment still points to the clicked model when a different
  model is selected. An ambiguous shortcut and an unaccepted model
  cannot attach the wrong item. Existing asset attachment paths pass.

## Not now

Attaching generated model clips, raw source transfer or new model edits.

Sample is a disposable copy of `examples/content/auto-lod`.
