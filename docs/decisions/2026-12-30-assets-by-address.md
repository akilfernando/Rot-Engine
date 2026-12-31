# Assets loaded by address

A creator gives an asset an address. `host.assets.load(address, done)` reads
it while the game runs, and the game lets it go when nothing uses it.

**When `done` runs.** On a fixed tick: 30 ticks after the one that asked, or
the number the script gives. The files are read and decoded on another
thread. If they are not ready when the tick comes, the tick waits, as a World
Part does. So a slow disk can hold a frame up, but recorded input, a network
game and a Play Check give the same result on every computer. An asset that is
loaded already, an address nobody has and a damaged file are all answered by
`done` too, never by an error at the call. An asset that is loaded already is
answered on the next tick.

**Who owns it.** The scene that loaded it. A handle holds the asset until the
script releases it. After that a file stays as long as an object of the scene
names it or can place what names it (a prefab in a script property, a World
Part's scene), and goes at the next look, at most 15 ticks after the last one.
One rule says what an object needs (`rot-scene/src/asset_needs.rs`), for the
build, Play and the player. Two loads of one address share the files and have a
handle each. A scene that ends lets go of its handles, unless a script called
`keep` on one: that asset is in the next scene too, until the scene after it.
An object that is kept takes its own files along. A load is let go when its
script goes before `done` ran. A scene that has some of the files itself
changes none of this, only what a build reads.

**The documents.** Prefabs, materials and Animation Clips are small and stay in
memory from the start of the game. Only meshes, textures, sounds and model
clips come and go. So a prefab can always be placed. If its files are not
loaded (a restored save, or a spawn another player sent), the tick that places
it reads them.

**What a save holds.** The prefab's asset ID, as for any spawned object, not
its address. A creator can change the address, and an old save still restores.
A restored object uses its files as any other object does.

**The build.** Scenes are built as before. What they do not hold goes in
`addressed/`, once. A project without addresses gets no such folder.
