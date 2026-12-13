# P5A-RECOVERY-INPUT · Preserve a draft number in an inactive editor

Lane Repair · Size S

**Outcome.** Type a new value into the Inspector, leave it unfinished and switch away from the window. After an interrupted session the recovery window lists the typed text and its context separately from committed changes. Opening the recovered scene never applies the draft.

**Why.** A creator may be tuning a component beside a reference window or an AI app. They need to keep the number they were entering without changing their game or giving another editor a half-written value.

**Facts.** At `9f2ea0ca`, a hidden Linux inspection window displayed Marker’s draft `7.234` after committing `1.25`. A forced exit after a pause restored the edit as a new scene without showing the draft. The original file stayed unchanged. This is an automated reproduction. In `crates/rot-editor/src/scene_editor/component_field.rs`, `remember_input` uses response focus for number recovery and key ownership together. In egui 0.37 response focus requires OS window focus. Text drafts and `unfinished` instead use the active widget in egui’s memory. A number’s typed text comes from its paused undo state. Inspect `component_workspace.rs::recovery_status`, the two-second recovery timer and the scope guards before editing. Field drafts belong to one document, object and field. File recovery and other apps must see only committed scene values.

**Do.**

1. Run `cargo test -p rot-editor unfinished_typing_is_recorded_apart_and_never_applied`. Extend the rig in `component_inspector_commit_tests.rs` to model an inactive window, preserving the field’s internal focus. Prove a committed edit and a valid or invalid unsubmitted number can lose the recovery entry. Repeat with only typing. Run these tests on the parent and keep the failure details.
2. Repair the actual cause. Keep application-level keyboard ownership, Enter, Escape, blur, validation and Undo unchanged. Never capture text from another widget, a different scene or an unrelated app. Keep size bounds and scheduling. Avoid disk work or cloning a scene on the input path. Exercise refocusing, cancellation, switching field or selection, saved originals and prefab context. Confirm the checkpoint does not commit or expose the draft as the authored value.
3. Recheck a disposable Button Counter scene on silent workspace 2 through scripts/ui_drive.py. Wait for a checkpoint containing the exact draft before stopping only that test editor. On restart verify Typing in Progress, original value and target, restore to a new scene and compare both files. Use a private profile, compare Rot and Plain and keep unrelated editor windows out of the test. Document recovery limits in the guide if needed. Run the recovery and component Inspector tests and the full gate. Obtain independent review for recovery correctness.

**Done when.** Automated window and in-process checks show the draft in recovery without applying it, including after a focus change. Enter or Escape clears completed or cancelled text from the next checkpoint. The earlier scene, original files and committed undo state stay intact. A physical window switch remains a separate manual check.

**Sample.** Button Counter, Marker → Transform → Position Y.

**Not now.** Recovering every keystroke, changing file formats or simultaneous save policy, new tools, moving focus on the desktop or testing a user project.
