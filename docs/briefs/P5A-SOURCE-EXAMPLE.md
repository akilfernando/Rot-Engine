# P5A-SOURCE-EXAMPLE · Test a standalone Motion Lab project

Lane Ship · Size S

**Outcome.** A creator can export the editable Motion Lab source, move it to a new folder, run its tests offline with cached dependencies and play the example without the original checkout.

**Why.** The exported README instructs a developer to test the workspace before modifying it. The current kit makes a fresh export look broken. The developer cannot distinguish a problem with their change from an incomplete sample.

**Facts.** At e884e6e4, `python3 scripts/new_app.py target/tmp/Motion` produces the reduced workspace. In a moved copy with the checkout unavailable, `cargo test --locked --offline --workspace --no-fail-fast` ran 1,895 tests. 41 failed in assets, behavior, rendering and scenes. The README in `packaging/MOTION-SOURCE-README.md` mentions 14. `scripts/new_app.py::export` copies TEST_INPUTS individually via `package_app.read_regular` and rejects missing compile-time includes. It does not pick up files opened later. Examples include the chase camera's `.rot-project.json` (look_x), `docs/VISUAL-SCRIPT.md`, the Harbor score and sound, and the gallery. The shadow and import round trips also expect a representative set of saved scenes and sidecars. `scripts/tests/test_package_app.py` moves a real export and checks individual inputs against its manifest. The full engine source archive is separate.

**Do.**

1. Reproduce the reduced kit failure after moving the result. Map actual failures to the files opened by the existing tests. Keep the example application and all test expectations intact.
2. Add a focused failing packaging test. Check real representative run-time inputs in a moved export, including the hidden input settings. Verify omission of a new, unlisted neighbor. Missing or symlinked required sources must fail without leaving a destination.
3. Include a reviewed set of tracked fixture files and relevant credits in TEST_INPUTS. Keep explicit file selection and the existing regular-file and checksum path. Exclude user files, caches and other projects. Avoid copying entire directories of content.
4. Update the exported README with the verified commands. Run all three documented check and test commands in a moved, isolated workspace with cached dependencies and no checkout. Run the two headless examples. Check the manifest against the source inputs, the packaging tests and the repository gate.

**Done when.** The original export reproduces the failure. The new export passes every default workspace test without accessing the checkout. Both headless commands work after moving the kit. Missing and substituted fixtures fail before publication, and unlisted files stay out.

**Sample.** Motion Lab, the chase camera action map, Harbor Bell and the Rot Yard gallery.

**Not now.** New gameplay, changing test thresholds, optional GPU benchmarks, vendoring registry dependencies or changing the editor binary package.
