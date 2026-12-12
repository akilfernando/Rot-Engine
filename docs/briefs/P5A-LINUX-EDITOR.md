# P5A-LINUX-EDITOR · Extract and run Rot on Linux

Lane Distribution · Size M

**Outcome.** One private Linux x86-64 archive with a matched release editor, player and MCP adapter, a writable example, notices and first steps. A creator can try Rot without Rust or a checkout.

**Why.** The source setup hides missing files and build-machine dependencies. We need a portable editor before a first-time creator can judge the workflow.

**Facts.** Start at `scripts/package_app.py` (Motion Lab, not the editor), `scripts/install_local.py` and `scripts/tests/test_package_app.py`. The Build dialog and CLI use `player_beside_editor` in `component_build/project_request.rs`. The adapter lookup in `ai_apps.rs` prefers its sibling, then PATH. Button Counter uses two scenes, .rot-project.json, two Visual Scripts, Marker.lua and their sidecars. The existing archive helpers can read regular inputs, validate notices and publish without overwriting. The workspace dependency list also includes unused platforms.

**Do.**

1. Add `scripts/package_editor.py`, `packaging/EDITOR-BINARY-README.txt` and `scripts/tests/test_package_editor.py`. Select explicit files only. Reuse the existing package helpers where they fit. Leave Motion Lab behavior intact.
2. Build all three binaries in one locked release invocation without inspection, with checkout and home paths remapped. Use an Ubuntu 24.04 x86-64 build environment. Give the packager the release directory and a new output path. Check binary architecture, interpreter, shared libraries, GLIBC floor and private paths. Retain the third-party texts, supplements for active dependencies of all three binaries, source licenses and sample. Keep the archive relocatable. Avoid unrelated checkout files, build caches and credentials.
3. Test missing or linked inputs, an extra private sample file, collision with an existing archive, unsuitable binaries and a relocated successful extraction. Run the Python distribution tests and the normal gate.
4. From an unrelated directory, extract under a new profile, check the sibling adapter and use the extracted editor to build the extracted sample. Move the game. Verify the two scenes and three presses reach Tally with the carried count. Record the exact runtime tested and distinguish any automated test from the separate creator trial.

**Done when.** One actual archive passes checks and independent relocation without source or Cargo on the runtime path. Publication fails closed for incomplete inputs or an existing destination. The guide explains launch, dependencies, AI being optional, and changing Marker and building the game. No installation or public upload.

**Sample.** [Button Counter](../../examples/content/button-counter/README.md). The unmodified Marker starts at 0.5 and ends at 2.0. After setting Y to 1.0, expect 2.5.

**Not now.** Windows packaging, signing, installing, a public release or claiming another-machine or human verification.
