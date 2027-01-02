# Prefab size and updated copies

Decided by the agent in P5B-321, not by the user. The brief decided that
copies keep their pose, and that Play Checks ask for Save.

- **The scene's session knows why it is unsaved.** It notes the state a
  prefab refresh left an unedited document in. Undo of a later edit comes
  back to that state; Save ends it. The note moves with the document between
  active and open beside, so no list is kept elsewhere.
- **A prefab put back takes the mark away.** The session keeps the scene as
  it was before the first refresh and compares. This costs the memory of that
  scene until Save. If a material changed meanwhile, the mark stays, as Save
  would write that.
- **The mark is the `*` of any unsaved scene**, with one more line in its
  hover text. Save, Save All, closing and building treat the scene as
  unsaved, because its file is older than what is shown.
- **Materials alone still leave an opened scene clean**, and are still an
  Undo step in the active one, as before. After a prefab they are no step and
  are written with the same Save.
- **What is kept beside a scene's file is still found.** The Agent pane finds
  a conversation and a goal by the file, which a refresh does not touch.
- **The root's Scale can be changed in Prefab Mode.** It is stored in the
  prefab now, so there must be a way to change it. Only later copies take it.
  A variant keeps the scale it was made with.
