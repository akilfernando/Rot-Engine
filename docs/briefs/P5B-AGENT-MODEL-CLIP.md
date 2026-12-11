# P5B-AGENT-MODEL-CLIP — Attach one animation from an imported Model

## Outcome

Choose a named animation from a registered Model in Assets and attach it
to the Linux Agent draft. An approved turn reads its exact owning file
and duration while the selected scene object and animation stay in place.

## Facts

- `AssetStore::model(id)` returns an accepted Model and its clips by
  name. `AssetStore::clip_owner(id)` returns the exact accepted Model
  and clip name. IDs derive from model ID and accepted clip name and
  have the form `glb-clip-` followed by a SHA-256 digest.
- `Browser::show` has the Model tile context menu. `Browser::inspect`
  has the keyboard-accessible Asset Actions menu. Both can use the
  accepted store already available in `component_dock.rs`.
- Current Agent Model attachments are typed and compared with the
  accepted ID and source before starting a provider. File-backed
  Animation Clips are a separate attachment and tool path.
- Root Motion's `Assets/Walker.glb` is registered as `walker`. Its
  `WalkBack` clip lasts 1.25 seconds. The placed `Walker Figure`
  starts with the 14-second `Route` clip.

## Do

1. Add **Attach Clip to Agent** to an accepted Model's Assets tile
   context menu and Asset Actions. List only its accepted clip names
   in a scrollable menu. The clicked Model's exact ID and source choose
   the clip and preserve the current selection. Keep ambiguous bare-ID
   Asset Actions disabled. Reuse the existing attachment gate and draft.
2. Store the exact generated clip ID, owner ID and accepted name in the
   attachment key. Resolve by owner and name, checking the clip ID,
   so each Agent redraw avoids a project-wide clip scan. Show the clip
   name and owning path. Recheck the source before starting a turn.
   Keep file-backed Clip attachments and conversation storage as they are.
3. Add hidden `kind: "model_clip"` to `asset_entry_inspect`. Use the
   exact generated ID as `asset_id`. Return the owning model ID and path,
   accepted name and duration, and target count with normal guards.
   Keep raw animation bytes and detailed tracks out of this read. Verify
   exact validation, isolation from file-backed entries, stale owner or
   missing clip handling, and byte-identical advertised tools.
4. In a disposable Root Motion project, duplicate the GLB into a second
   folder with its own sidecar ID. Use the native menu and Asset Actions,
   preserve selection, then use stock docked Codex with Allow Once.
   Ask for the attached file and duration. Verify one exact lookup of
   the original WalkBack and compare the scene and authored asset bytes.
   Run the focused local tests and both exact hosted gates.

## Done when

- Stock Codex reports `Assets/Walker.glb` and 1.25 seconds after reading
  the original generated WalkBack ID. The scene's Route and all authored
  files are preserved.
- Context and Asset Actions select the intended generated clip. A
  vanished or replaced attachment cannot start a turn. Whole Model and
  file-backed Animation Clip attachments preserve their local behavior.

## Not now

New animation editing operations, a new pane, or changing the source model.

Sample is a disposable copy of `examples/content/root-motion`.
