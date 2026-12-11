# P5B-AGENT-ANIMATION-CLIP — Attach an exact Animation Clip to Agent

## Outcome

From Assets, a creator can attach the selected Animation Clip to Agent.
The provider reads that clip's exact ID, applies a requested key edit
through the existing guarded command, and shares the creator's Undo.

## Why

Animation Clips are editable project assets. The Assets browser already
lists them, but a creator working on one has to describe it again in
Agent. Two clips in different folders can share the same basename.

## Facts

- `component_assets.rs`, `AssetRow::agent_attachment_category`, powers
  the row menu, command palette and remappable action. Clip rows come
  from `Browser::set_clips` after `adopt_animation_clips` validates them.
- `ComponentWorkspace::animation_clip_files` is the accepted ID-to-file
  map. The raw scan can have unreadable clips and is outside the handoff.
- `AssetReference::find` and Host's current reference check use the
  attachment type, exact ID and project source. The palette uses an
  ID-only selection and already guards ambiguous IDs.
- `project_animation_clip_inspect` reads one clip with `clip_id`.
  `project_animation_clip_edit` uses its returned session token,
  scene revision and expected digest. Edit replaces the validated clip
  in one shared native Undo step. Stop Play before editing.

## Do

1. Copy Animation Clips into a disposable project and create
   `Assets/Decoy/Bob.anim.json` with a distinct sidecar ID. Confirm the
   original clip and the decoy are both visible and capture the current
   Attach to Agent availability.
2. Support the registered Ready Animation Clip row through the existing
   type-aware attachment path. Resolve by ID from the accepted clip
   map. Preserve ambiguous ID handling and use the exact clicked row
   for context menus. Recheck the accepted source when starting a turn.
3. Share the attachment ID, name and kind with the provider. Point it
   to `project_animation_clip_inspect` through `rot_tools` with the
   attached ID as `clip_id`. Keep the existing edit guard and tool
   advertising. Add Animation Clips to the existing AI guide.
4. In the disposable project, attach the original Bob clip. Ask stock
   Codex to raise the 1.5-second key to Y = 2 while keeping the other
   keys. Grant ordinary Allow Once and confirm the exact edit. Use
   native Undo and compare the original bytes.

## Done when

- Tests verify exact typed context, pre-launch revalidation, invalid or
  missing clips and a clip ID shared with another asset kind. The
  exact clicked clip still resolves. The ID-only action is disabled
  when selection is ambiguous.
- App-scoped Linux checks reach the menu, palette and remappable route
  for an unambiguous clip and remove the visible attachment.
- One real approved turn reads and edits the intended Bob clip.
  The decoy, the scene and all other authored assets match their
  original bytes. Native Undo restores the original clip.
- Affected local and exact hosted checks pass.

## Not now

Imported models, generated model clips, large-clip transport changes,
new MCP tools or edits to Animation Player.

Sample: Animation Clips, `clips.scene.json`, original Bob and a
same-basename decoy. Original ID `clip-animation-clips-bob`.
