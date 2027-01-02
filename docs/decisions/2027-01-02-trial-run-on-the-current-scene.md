# Trying a Play Check on the current scene

Decided by the agent in P5B-324, not by the user. The brief decided that such
a run is temporary, looks different from a saved-check result, and needs a
scene digest that is the only mismatch.

- **The button belongs to a scene file, not to one version of it.** Results
  offers **Run on Current Scene** after an out-of-date result and again after
  such a run, so a creator can edit, save and run without a strict run in
  between. The worker reads the scene, inputs and resources afresh each time
  and refuses when more than the scene changed.
- **Another open scene neither shows nor starts it.** With scenes open
  beside each other, the result is there again when its scene is the active
  one. Opening a scene in place of another ends a run and drops the
  results, as it did before.
- **A check that already matches is refused**, with the advice to run the
  saved check. Otherwise a real pass could be read as a temporary one.
- **A scene file changed during the run gives Out of date**, as the result
  would describe a scene that is no longer there.
- **The object list follows the last save.** Unsaved edits do not change it.
  The editor notes the saved objects whenever a scene is saved, also with the
  dialog closed. For a scene whose saved version it has not seen, and for a
  check that loads another scene, the ID is typed as before and the field's
  tip says why. In a single-scene check an ID that only exists while the game
  runs can no longer be typed, and shows as Missing.
- **Receipts say it in fields.** A run on the current scene has
  `current_scene: true`, and an out-of-date result that can be tried has
  `can_run_current_scene: true`. Both name the scene file without its folder.
