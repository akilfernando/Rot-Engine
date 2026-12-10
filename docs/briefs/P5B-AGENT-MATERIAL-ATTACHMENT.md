# P5B-AGENT-MATERIAL-ATTACHMENT — Attach a project material to Agent

## Outcome

A creator can attach the exact material or material instance in Assets
and ask the docked agent to apply it to an object. The attachment reaches
the approved turn by its stable ID.

## Why

The Assets attachment controls accept imported assets and prefabs. A
creator working on a look still has to describe a project material by
name, which becomes ambiguous when libraries use the same filename.

## Facts

- `component_assets.rs` routes the clicked row by ID and category and the
  global command from the browser selection. The selection is ID-only.
  Ready project material rows come from `material_files`. Broken
  instances can still appear in the browser for repair.
- `component_material.rs` resolves accepted project files into
  `material_resolved`. `asset_inspect` already lists material IDs,
  source, instance parent and current asset revision. The guarded
  `scene_material_assign` route assigns an ID with ordinary scene Undo.
- `agent_panel.rs` retains one typed attachment in the live conversation.
  `connection/panel.rs` checks the snapshot before startup and supplies
  the existing document-bound approval.

## Do

1. Reuse Attach to Agent for a registered, resolved material or instance
   row. Keep the clicked row exact. Refuse a selected ID when another row
   shares it and the category cannot be determined. Preserve existing
   ordinary asset, prefab and authored-edit behavior.
2. Use the accepted material identity for the attachment display and
   startup recheck. Pass its exact ID, basename and kind `material`.
   Direct the turn to the material rows in `asset_inspect`. Use existing
   assignment, approval and Undo. Keep attachments scoped to their live
   conversations.
3. Update the existing Agent attachment guide.

## Done when

- Check row context and selection, same name with different IDs,
  duplicate ID ambiguity, unresolved or removed material, and source
  replacement at Send. Keep existing attachment and document tests.
- In an isolated material instances sample, attach Worn Red despite
  another file with the same basename and a different ID. Verify the
  Assets menu, palette, remapped shortcut and removal. A real docked
  turn after Allow Once uses the attached ID to assign only Swapping
  Crate. Native Save verifies the binding, other scene fields and
  original asset bytes. Ordinary Undo restores the old binding.
- Run the local and hosted checks and verify the native controls in
  a compact window.

## Not now

New MCP read or edit commands, local unregistered scene materials,
models, animation clips, changes to material formats or approval.

Sample: Material Instances, Worn Red and Swapping Crate.
