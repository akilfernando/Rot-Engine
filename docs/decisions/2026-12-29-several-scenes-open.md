# Several scenes open together

2026-12-29, P5B-290.

One scene is active. The Inspector, Save, AI apps and every other part of the
editor that says "the scene" mean that one. The others are parked documents,
held as Prefab Mode holds the scene under a prefab, each with its own
selection, Undo and unsaved mark. With one scene open the list is empty and
nothing new runs.

- **One active scene, not a merged document.** A merged scene would need new
  IDs, one Undo for several files and a rule for every setting a scene has.
  Swapping whole documents keeps each file's IDs and bytes, and Prefab Mode
  had already proved the swap.
- **Equal IDs.** Two files may hold the same object ID. What another scene
  draws is named by a number that is never used twice, and is mapped back
  only by the list of open scenes. A document that becomes active takes
  revisions above the last one's, so nothing kept by revision is reused.
- **The Undo of a move runs in both scenes or in neither.** Taking back one
  half would lose the objects or leave them in both files. One half alone is
  allowed only when the other scene closed and its file does not have the
  move.
- **No references between scenes.** They are emptied after the person agrees.
  A field that must name an object refuses the move instead.
- **Play uses the additive route.** The other scenes are baked like the
  scenes a Script names and queued where a Script's `on_start` would queue
  them, so the order, the IDs and the refusals are the game's.
- **A switch ends an AI app's token**, as entering Prefab Mode does. No tool
  writes to a scene that is not active.
- **Lights of the other scenes are not drawn.** Two suns or two skies would
  show neither scene as it is. Play does use their lights, as the game does.

Not built: references between scenes, baking light or navigation over several
scenes, and loading parts of a world by distance.
