# Folders in the Hierarchy

Package P5B-305. What was built and why.

**One key in the scene file.** `folders` has a `list` (ID, name, folder it is
in; the order shown) and `objects`, which gives the folder of each object that
is in one. It is not a field of the object. So an object copied into a prefab,
a clip or a running game brings no folder along, nothing that reads objects
had to learn of folders, and one object cannot be in two. Only an object at
the top of the scene is in a folder; its children follow it.

**The format version stays 23.** The key is left out when there is no folder,
so every other scene keeps its bytes. An editor from before refuses a scene
that has one with ``invalid scene JSON: unknown field `folders` `` and a list
of the fields it knows, and does not change the file. Version 24 would rewrite
every scene to say the same less clearly. The price: the message does not say which version
is needed, and removing the last folder is the only way back to an older
editor.

**A damaged file is refused, not repaired.** A folder in a missing folder or
in itself, two folders with one ID, and an object that is missing or has a
parent are each named in the message. Two versions merged by hand can hold
such a line: it has to be taken out by hand. A repair would hide what the
merge lost.

**No object changes place.** A folder never changes the order of the objects
in the file, which is the order the game draws and starts them in. Only
dropping an object beside another moves it, as before.

**The game has none.** Folders are dropped where a scene becomes a running one
(`RuntimeScene::from_components`), where Play starts, and where a build writes
its scene.

**Eye, lock and folding are the editor's.** They are kept per scene beside
those of objects, by folder ID, and hold for what is put in later. Deleting a
folder never deletes objects.
