# P5B-AI-SCENE-OPEN — Request a saved scene in the same editor

**Outcome.** An approved app can name a saved scene it found in the
current project. The creator sees the requesting app and the exact
filename, then can open that scene through the normal editor workflow.

**Why.** In the Two Rooms trial, the app could find both rooms and edit
the shared player. The creator still had to find and open the next room.

**Facts checked at `7a8a84b2`.**

- `project_scene_list` reads the native Project Scenes inventory and
  returns an exact filename and listing ID. `project_connect` selects or
  launches an editor.
- Native Project Scenes pins the chosen file, loads it on a worker and
  offers the ordinary Save, Discard and Cancel choices if needed. The
  owning editor revokes its old connection and rechecks the chosen pin
  during document replacement.
- Native Open can migrate an older scene. A request can use the same
  pinned loader path with migration disabled.
- The reviewed Build request already retains a pending local proposal
  across normal app exit and clears it on explicit revocation.

**Do, in order.**

1. Add Linux `project_scene_open_request` under `rot_tools` with the
   current scene token and revision, the listing ID and exact filename.
   Use the current project rows on a worker, check the listing, and pin
   the requested sibling. Respond with the target awaiting local review.
2. Show the app and target in AI Connection. Keep one pending request.
   The creator can dismiss it or choose Open, which uses the pinned
   Project Scenes load and ordinary unsaved-scene controls. Limit this
   route to current-format saved scenes. Give a clear error when the file
   or source document changes. Before local acceptance, invalidate on an
   explicit disconnect, Stop, trust revoke or document retirement.
3. Follow the normal document switch. Let a fresh session use existing
   discovery and approval to continue. Record an independent review of
   the request's authority and file handling.
4. In a disposable Two Rooms copy, make a real docked agent list the
   second room and request it. Show that the first room remains open
   until the creator confirms. Verify the new room in a fresh approved
   turn. Exercise dismissal and an altered target without a switch or
   writes. Verify the ordinary dirty scene decision and manual picker.

**Done when.** A real app can request a listed sibling scene. The creator
reviews the exact target and opens it through the normal editor path.
The previous one-time connection and scene guard cannot access the new
document. Pending requests and their negative fixtures do not write.

**Sample.** Disposable copy of Two Rooms with one shared player prefab.
