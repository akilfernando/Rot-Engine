# P5A-KIT-NOTICES · Keep source details with the desktop kit and game

Lane Distribution · Size S

**Outcome.** A creator inspecting the editor download and the game they share can find the supplemental notices for the dependencies the build selected, including the qualifications recorded for those sources.

**Why.** Trial 3 for Linux shipped two Rhai notices even though the lockfile no longer contains Rhai. An active Windows supplement could name Linux-only packages. Some game source notes were lost. Neither target nor game should lose a credit for a selected dependency or a component outside Cargo.

**Facts.** At `1f8307ae`, `scripts/package_app.py::supplemental_texts` verifies the declared hashes. `notices` filters Windows entries but serializes all the original associations. `scripts/package_editor.py` stages the original catalogs and a separate broad workspace inventory, including font credits. `scripts/game_notices.py::render` selects the union of supported player builds and includes `note` but drops `notes`. See the source qualifiers on the Parry and Rapier entries. The original Khronos reference at `.reuse/dep5` in commit `180b1a7b` and `crates/rot-render/src/composite.wgsl` read “The Khronos Group, Inc.”. Rot’s separate attribution drops the comma. The Windows MIT template is labeled in `packaging/windows-license-sources.json` because the package declares MIT and provides no license text.

**Do.**

1. Run `python3 -m unittest discover -s scripts/tests -p 'test_*notices.py'` and the package tests. Extend the relocated editor fixture and game tests to demonstrate the current leaks and missing qualifiers. Cover a shared entry with one matching version and an inactive entry. Require component credits even without packages. Keep package-scoped component credits tied to the selected versions and separate from package-wide coverage. Keep rejecting wrong digests and missing readable text.
2. Use one package-name and version selection rule for Linux and Windows supplemental texts. Apply it to the shipped source indexes, preserving their schema and metadata. Keep different associations of a shared file, source URLs, exact bytes, hashes and the explicit Windows template note. Retain the separate workspace inventory. Do not remove upstream files from the repository. Limit changes to common package helpers, the editor kit and their tests. Preserve checksum checks even for skipped entries.
3. Include both forms of source qualification in game notices. Fix the Khronos comma in Rot's own label and reference comment, update its SHA-256 in `packaging/license-sources.json`, and regenerate with `python3 scripts/game_notices.py`. Leave the renderer untouched. Explain how the inventories differ in the two private kit README files.
4. Run the package and game tests, `python3 scripts/game_notices.py --check` and the full gate. Repackage the Linux kit and a Windows test fixture. Verify the real selected sets for Linux, Windows GNU and MSVC, the template disclosure and all standalone credits. Export a moved game with the fresh editor and compare its included notice bytes with the regenerated file. Verify the next paired private kits again.

5. Check Motion Lab, which uses the shared Linux packager. The distributed instructions still say it accepts Rhai, `--project` and `--script`. In `examples/motion-lab/src/main.rs`, unknown options fail and a standalone program requires a scene, a demo or a creation descriptor. Correct those claims in the source and binary kit instructions. Package a release build, relocate it and exercise both documented headless routes and the runtime speed override. Confirm the scene stays unchanged.

**Done when.** Selected packages, component credits and source qualifications agree between each supplemental file and its index. No inactive Rhai associations leak into this layer. Moved games contain the qualified, reproducible notice inventory. Source provenance checks are separate from approval to distribute.

**Sample.** Button Counter, Motion Lab and the private Linux and Windows editor kits.

**Not now.** Replacing a dependency, changing license terms or declaring legal clearance.
