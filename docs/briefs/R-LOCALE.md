# Preserve localization across player scene transition and Reset

**Outcome.** A built player switches scenes, resets, and still resolves the selected language.

**Facts at `2aafab5e`.** [PlayerApp::commit_start_transition](../../crates/rot-player/src/player.rs) copies `save_store`, `catalog`, `input_settings`, `audio_settings`, `physics_settings` and `gamepad_connected` onto `candidate`, but omits `candidate.string_table = self.string_table.clone()`. After `candidate.reset()` consumes `initial_session`, any subsequent `PlayerApp::reset` builds a fresh `SceneSession` with `self.string_table == None`, silently dropping all localized strings.

1. Carry `self.string_table` onto `candidate` in `PlayerApp::commit_start_transition` and verify that selected language / localization state survives both the transition and a subsequent `Reset`. Keep broader player/editor lifecycle unification out of this fix.
2. Add a regression test in `rot-player` that fails on the original code: start a multi-scene player with a `StringTable` and a non-default language, transition to a second scene, call `Reset`, and assert localized text still resolves in the selected language.
3. Run focused `rot-player` transition and localization tests plus `python3 scripts/check.py --base main`.

**Sample.** Reuse an existing multi-scene player test fixture in [player.rs](../../crates/rot-player/src/player.rs).
