# P5B-AI-BUILT-PLAY-CHECK — Verify a relocated Development Build

**Outcome.** A creator can run the saved startup-scene Play Check against
its own cooked content in a relocated Development Build. The standalone
player prints the usual pass, failure or stale result as JSON.

**Observed on `ef0ce57b`.** Rot Yard’s saved Sliding Gate Travel check
passed in the editor CLI at tick 120. A relocated Development Build
consumed all 120 of the same supplied frames and reached local position
`[3, 1.2, 0]`. The build had no packaged check. The player’s
`--play-check` command tried the legacy loader and refused the cooked
component scene with “Component scenes use load_runtime_scene.”

**Do, in order.**

1. On the shared Build path, consider the startup-scene sidecar only
   for Development Build. Use the existing bounded Play Check reader,
   saved scene pin, accepted resource closure and project physics to
   verify the authored identity. Reuse the Build worker for verification.
   Package only current single-scene cases. Omit an invalid or stale
   case with an actionable Build diagnostic. Keep ordinary publication
   and the gameplay build usable. A missing sidecar needs no warning.
2. Copy the exact case bytes to the existing package location and bind
   them to the manifest settings, cooked startup scene and encoded
   resources used by that scene. Use a separate small component stamp,
   package-relative paths, the existing per-resource bounds and bounded
   streaming reads. Reuse available staging digests when practical.
   Keep the ordinary cook key, publication and legacy case format.
3. `application --play-check` checks that binding and runs the component
   case in the existing isolated fixed-step checker with the loaded
   cooked scene, mesh collisions, clips, sound durations and manifest
   physics. It reads no user saves and starts no window, GPU or network.
   Preserve the legacy loader for legacy cases. Report a missing case,
   altered package or bad case with one actionable JSON result and exit
   code 2. A successful check returns its actual assertions and exit 0.
4. Use the authored Rot Yard Lift Dock check with Lift Dock as startup.
   Verify a Development Build after relocation from an unrelated
   working directory and with the source project moved away. Compare
   exact ticks and values with the editor CLI. Exercise a real failed
   assertion, a changed authored dependency before Build, tampered cooked
   content, Release and legacy behavior, and isolated Lua saves. Record
   packaging and replay cost using the same project and profile. Check
   the creator-approved Build path and update the existing guide.

**Done when.** The relocated Development Build's own player can prove
its saved gate result without a separate input file or the authored
project. Tests catch divergent cooked input and incorrect assertion
reporting. A stale authored case cannot be published as current.

**Later.** Start with the root startup scene and existing single-scene
Play Check semantics. Cases expecting a room load, additive parts or
linked prefabs refreshed during the cook are outside this slice. A
separate AI request to run a shipped application is future work.

**Sample.** A disposable copy of `examples/rot-yard` using
`lift.scene.json` as the startup scene.
