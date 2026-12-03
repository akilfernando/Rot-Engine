# Decode animation clips once per load and account for their total cost

**Outcome.** Starting an animated game or changing scenes avoids duplicate clip decoding and makes the cumulative resource cost visible.

**Facts at `4feeb7c3`.** [CreationManifest::load_animations](../../crates/rot-app/src/creation.rs) decodes each clip for validation then returns encoded bytes. [Build](../../crates/rot-editor/src/scene_editor/component_build.rs) and [the player](../../crates/rot-player/src/player.rs) decode them again. The loop applies a per-file limit. Old and destination resources can coexist during an asynchronous switch.

1. Identify callers requiring encoded bytes and callers requiring decoded data. Carry validated immutable data to the latter. Track cumulative encoded/decoded bytes with checked arithmetic. Use the memory baseline before changing resource limits.
2. Compare cold startup and switches between scenes with shared, then disjoint clips. Check decode count, peak RSS, failure rollback for a bad destination, equivalent poses and correct refresh when bytes change under the same asset ID.
3. Run focused Build/player tests and the gate. Document measured time and memory. Bring any proposed stricter cap that rejects previously working projects back to the user.

**Sample.** Exercise an existing animated scene and a two-scene transition.
