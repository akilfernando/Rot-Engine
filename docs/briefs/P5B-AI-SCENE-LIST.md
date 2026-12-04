# P5B-AI-SCENE-LIST — Discover the current project's saved scenes

**Outcome.** An approved app can list the same saved scenes a creator sees
in **Project Scenes**, with the open, startup and startup destination
markers. It can help choose the next scene while the editor stays where
the creator left it.

**Why.** To reuse a player in a second level, an agent needs to know which
levels are already saved and which one the creator is editing. Today the
agent can inspect the open scene but needs a file name from the person
before planning across scenes. A reliable list keeps the next handoff
inside Rot and avoids guessing a file path.

**Facts checked at `dc068b05`.**

- [Project Scenes](../../crates/rot-editor/src/scene_editor/project_scenes.rs)
  already uses an asynchronous, cancellable project scan.
  [ProjectDirectory](../../crates/rot-editor/src/scene_editor/project_startup.rs)
  bounds it to the accepted project folder, refuses links and does not
  decode each scene to list it.
- `scene_inspect` reads the active document and
  `creation_export_inspect` reads build status. The MCP catalog has
  no counterpart to the native Project Scenes list.
- The [approval bridge](../../crates/rot-editor/src/bridge.rs) can hold a
  read lease while the worker completes and refuses delivery after the
  owner or document is no longer current.

**Do, in order.**

1. Use a disposable project with a saved room and its next level. Confirm
   the native Project Scenes list and that an approved app cannot ask
   for those saved names through the MCP tool catalog.
2. Add the read-only `project_scene_list` under `rot_tools`. Reuse the
   Project Scenes scan, cancellation and order. Return project-relative
   file names and structured open, startup and start destination markers.
   Give the app a bounded page, a listing token and the next offset.
   Require offset and token together on continuation. A changed listing
   asks the app to start from page one. No directory is passed by the app.
3. Use the active project's directory and the exact document to deliver
   the result. A revoked, expired or superseded read drops its output.
   Keep browsing off the UI thread. Keep the same native picker and
   catalog declaration budget.
4. Compare native and MCP lists in the disposable project. Use another
   project and a displaced or changed listing to exercise guards.
   Ask a real docked client to report the available rooms and which is
   open. Have the creator open the next room through Project Scenes,
   then confirm the next approved read identifies it as open. Run the
   focused regressions, native smoke and change gate.

**Done when.**

- An approved app can discover the two saved files and current markers
  that the editor shows. Listing keeps the document, dock and focus
  unchanged. A continued listing cannot quietly mix changed pages.
- An unapproved app reads no names. Stale document, cancellation and
  another project's files cannot appear in the result. A scan does not
  open any file as a scene.
- The real client and the native picker agree, and a human-driven scene
  switch is reflected in the next approved read.

**Not now.** Opening, making or deleting scenes through MCP, reading their
contents from the list, setting Scenes in Build, or changing approval.

**Sample.** A disposable two-scene Basic 3D project.
