# P5A-GAME-ID · Keep each game's progress separate

Lane Repair · Size L

**Outcome.** A player can run two unrelated exports built from folders called Demo without either game reading the other's settings or progress. Rebuilding the same game after moving its source keeps its saves.

**Why.** I exported two games with different titles and scripts. Forest Sound saved 14. Bright Island read 14 and stored 55. Forest Sound then read 55. These were separate launches in an empty player profile. An update, an old project with real players and a copy for a new game need different choices.

**Facts.** At 3ef4b802 the editor and CLI take the source folder name in `component_build/project_request.rs`. `publish.rs` copies that name into all scene manifests. The player resolves it through `CreationManifest::save_game_name` for saves, logs and game discovery. Play keeps local saves, while `behavior_worker.rs` uses `ProjectDirectory::game_name` for discovery. `project_picker.rs` creates the first scene for both New Project routes. `project_startup.rs` owns the checked .rot-project.json snapshot, settings writes, startup reset and an empty-settings deletion. A Player profile edit replaces the entire Player section.

**Do.**

1. Start with `cargo test -p rot-editor command_line_build_matches_the_dialog_byte_for_byte` and the two-Demo reproduction. Preserve identical outputs for dialog and CLI given the same saved startup. Cover equal folder names, refusal of an unassigned ID, an old name, malformed settings, the existing project lock and other edits that may drop the ID. Verify the old behavior fails. Keep the settings lock and a single observed value for each operation.
2. Track a top-level `game_identity` object in .rot-project.json. Its single key is `id` with 32 lowercase hex digits from 16 OS random bytes or `legacy_name` with the exact old source basename. For the old name, preserve case, spaces, Unicode and the existing directory mapping. Reject empty, dot, dot-dot, NUL or any slash so it cannot alias the new raw key. Reject malformed, null, duplicate and conflicting choices. Use a raw key of `rot/<id>` or the exact prior name, resolved once through the existing directory mapper. The slash distinguishes a new key from a folder name. Do not use display name, current location or scene data as the key.
3. New Project creates and keeps an ID, including app-requested creation. Clean up a failed creation without removing other files. Preserve the ID across unrelated settings writes, Undo, Reset and defaults. Keep the ID on startup reset. Reject a reset that cannot preserve the identity or parse a damaged document. Check unchanged bytes on failure.
4. In Project Settings → Project, show the current identity. Allow a deliberate, confirmed fresh ID for an independent game or a copy. On an unassigned project offer to keep saves under the original folder name, with a collision warning. Explain what happens on update. Keep changes guarded like Startup Scene, refresh after publication, handle stale and canceled edits. Never delete, rename or copy a player's save data. Include how to retain a prior basename after a source rename. A client can request a build and the creator can see what to fix.
5. Carry the ID through dialog, reviewed and CLI build requests, logs and discovery. Refuse an unassigned export before publication, including read-only CLI use and app-reviewed builds. Give a concrete next step. Never assign one during build. Play uses its captured observation for discovery and keeps local saves. Without an assigned ID let Play run with default discovery disabled. No new per-frame work.
6. Assign distinct checked-in IDs to bundled game projects. Adjust fixtures and the Linux and Windows instructions for creating, copying, updating and building. Keep legacy saves accessible with the explicit choice. Re-run the moved-game scenario with the same player profile and compare authored files before and after a CLI build.

**Done when.** Two Demo projects start separately, keep 14 and 55 through later launches, and retain identity through rename, rebuild and relocation. A copied update shares its ID until a confirmed fork. Tests cover the legacy choice, refusal, input validation, stale edits and startup, transition and scene catalog agreement. Verify the UI on workspace 2 without focus. Run the full gate, hosted tests and independent review of the data invariant.

**Sample.** Button Counter with two different Marker.lua scripts and names. Check Continue from a pre-ID Canopy save with its exact prior name after a rename. Test a new-ID update separately.

**Not now.** Editing saves, automatic migration, account services, networking protocol changes, file conflicts between outside writers or publication.
