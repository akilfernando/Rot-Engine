# P5B-AGENT-ASSET-CONTEXT — Attach a project asset to Agent

## Facts

- Linux Agent can attach one or more selected Hierarchy objects. Its
  prompts carry stable object IDs. The Assets browser holds a separate
  selection, which clears when the creator selects a Hierarchy object.
- The Assets context menu already has a route for actions on the exact
  clicked row. Registered meshes, textures, sounds and scripts each have
  a stable ID in `AssetStore`, which is also what `asset_entry_inspect`
  reads. The browser also has rows for other project records.
- Each sent turn already asks for Allow Once. The panel is parked when
  entering Prefab Mode and gets a fresh conversation for that visit.

## Steps

1. Add **Attach to Agent** to the registered asset's Assets menu. Make
   the selected asset available through the same command in the palette
   and Shortcuts. The action shows Agent with one named attachment.
2. Make the attachment removable and usable alongside the existing
   Hierarchy selection. At send time, use the current registered entry.
   Include its exact ID, kind and display name as reference data. Keep
   the attachment in the current conversation while the editor is open.
3. Explain the action in the AI guide. Use the existing editor
   connection and approval flow.

## Checks

- Show the accessible attachment and remove control at normal and
  compact widths. Check the menu and command palette.
- Cover the prompt before and after attachment, removal, and a
  registration that has disappeared. Verify a fresh scene or prefab
  conversation starts without it.
- In a disposable Basic 3D project, copy the registered Rot Yard Gate
  Latch sound and attach it from Assets. Then select the Cube and use a
  newly approved real docked turn to add an Audio Source for that sound.
  Verify the exact asset and object IDs, ordinary Save and native Undo.
- Run the editor gate and independently review how the prompt obtains
  and retains the creator's attachment.
