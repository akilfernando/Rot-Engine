# P5B-AGENT-WINDOWS-IMPORTED-ASSET — Attach a registered import on Windows

## Facts

- The Windows Agent pane already holds scene-local conversations, selection
  and Console fault attachments. It starts the stock adapter after Send
  and still requires native approval before reading the project.
- Linux Assets can attach registered meshes, textures, sounds and scripts.
  Its other attachment types use separate catalog records. Both platforms
  already expose exact imported entries through asset_entry_inspect.
- AssetStore distinguishes the stable ID, accepted content, path, kind and
  import status. The attachment describes one accepted registration.

## Steps

1. Enable **Attach to Agent** on a ready registered mesh, texture, sound
   or script in Windows Assets. Use the clicked ID and existing selection
   command. Keep the current Agent draft and show an accessible Remove control.
2. Reuse the attachment prompt and normal approval path. Send the ID, name
   and kind as reference data. Reject a removed, missing, changed or ambiguous
   registration before provider startup. Preserve the conversation fence.
3. Explain Windows support in the AI guide.

## Checks

- On hosted Windows, attach one of two similarly named disposable imports.
  Check removal, replacement, no launch before Send, ordinary Allow Once,
  and exact asset_entry_inspect readback by the stock adapter.
- Check the stale state, another saved scene and the original asset bytes.
- On Linux, exercise the shared attachment rendering and send path.
  Run the local gate and both hosted gates on the integrated candidate.
