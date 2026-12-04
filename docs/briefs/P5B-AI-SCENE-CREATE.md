# P5B-AI-SCENE-CREATE — Propose a new scene from the open project

**Outcome.** An approved app can suggest a new scene. The creator reviews
the suggested name, edits it if desired, and creates the scene through
Rot's existing New Scene dialog.

**Why.** The verified Two Rooms flow can open an existing saved scene.
Starting another room is still a manual handoff during an AI turn.

**Facts checked at `ce8e7db1`.**

- New Scene validates the name, previews its sibling filename and creates
  a current-format scene with sun, camera and the current input actions.
  Its preparation and publication check project identity and avoid
  overwriting an existing file. Unsaved changes have native choices.
- The reviewed scene request already checks the current document and
  revision, shows the source app in AI Connection, and orders local
  acceptance against explicit disconnect.

**Do, in order.**

1. Add Linux `project_scene_create_request` under `rot_tools`. Require
   the suggested name and the current session and scene revision. Use
   existing name validation. Share the pending slot and origin lifecycle
   with saved-scene Open. Return the proposed native name and filename.
2. On the creator's Review New Scene Request action, hand the suggested
   name to the native New Scene dialog. Keep the editable name, filename
   preview, ordinary Save, Discard and Cancel choices, and existing
   publication checks. Require fresh input in the dialog before it can
   create. Dismiss and Cancel leave the project unchanged.
3. Review the authority and keyboard paths independently. Check declined,
   existing-name and stale-source cases against the ordinary native path,
   with no file writes on refusal.
4. Use a disposable Two Rooms copy. A real docked app proposes a named
   room. Rename it in the native dialog and confirm. Verify that only
   the creator's filename exists, existing project files and input
   actions are preserved, and a fresh approved app can inspect the room.

**Done when.** A real app proposes a new room and the creator chooses
the final name in the editor. The normal scene file is saved and opens
in the same editor. The transition uses the existing approval lifecycle
and no project data changes before the creator's confirmation.

**Sample.** Disposable copy of Two Rooms, adding a provisional Landing.
