# P5A-UX-GRAPH · Reach every field and save a long Visual Script

Lane First desktop release · Size S

**Outcome.** A creator can edit Button Counter at a desk or on a small display. The script name, Save, Cancel, validation and discard decisions stay readable. Wide expressions remain reachable by mouse and by keyboard in either visual style.

**Why.** The first sample a creator opens should let them make a change and save it. In a running editor at 1280 × 800, Save extends 24 pixels off the right edge. At 1024 × 720 the entire button is absent and the first input starts 137 pixels to the left of the window. Both Rot dark and Plain light reproduce it. From lift, 101 Tab presses focus the Door open text box while it remains at Y=1884 on a 720-pixel screen.

**Facts.** At `b6801667`, `crates/rot-editor/src/scene_editor/component_visual_script.rs` sets an initial width up to 720 points. Its vertical scroll area can grow with nested expression controls. `ui_kit::visible_scrollbar` keeps a solid scrollbar when content overflows. `focus.rs::scroll_focus_into_view` rejects responses wholly outside a column horizontally. Check that a newly focused control is visible after the scroll settles. The actual sample has 67 completely invisible controls among those 102 focus stops in either style. A test that checks focus ID alone can miss the problem. Tests in `component_visual_script_tests.rs` already drive egui's real draft and save paths.

**Do.**

1. Load `examples/content/button-counter/Assets/Counter.vscript` in a regression test. Lay the dialog out for several frames. Assert the first field and the complete Save and Cancel hit areas fit inside 1280 × 800 and 1024 × 720. Show failure on the old layout. Cover 1920 × 1080, 960 × 1080, 1.5 UI scale, a long name, validation and a dirty discard prompt too.
2. Bound the modal to the usable editor. Keep the title and actions separate from the body. Use natural space on a wide display. Prefer wrapping where the controls remain aligned and scroll overflow on both axes when needed. Avoid unused blank space for short files. Keep stable widget IDs, sensible control widths, the existing primary action and a readable error or recovery option. No font reduction. Follow the dialog rules in UX-STANDARDS.
3. Keep pointer interaction, Tab and Shift+Tab across the draft, Enter in fields and on buttons, Escape and draft history working. Prove a field at the far side of a long action scrolls into view and focus can return, without dragging the view back when someone scrolls intentionally. Keep scrolling local to the script unless a shared fix is necessary. Confirm a dirty Save writes the intended value, and Cancel and Discard work without a file change.
4. Run the focused tests and the gate. In a private copy use Marker → Counter.vscript → Edit Visual Script. Inspect captures in both appearances at the three main sizes, plus 960 × 1080 and 1.5 scale, edit the sample, save and reopen, and exercise a moved two-room game. Use only scripts/ui_drive.py, silent on workspace 2. Keep the native desktop private. Record any focused or physical check still needed.

**Done when.** All four corners of each decision button fit inside the window in the normal and dirty states. The first field, wide controls, feedback and the final actions are reachable without resizing the window. Tests for editing, saved results, undo, keyboard traversal and the original sample still pass. `python3 scripts/check.py --base main` passes. Check the real UI against section 10 of the UX standards and run the graphics gate.

**Sample.** Button Counter and its Tally room.

**Not now.** Script format, new nodes, workspace layout or theme changes, and new shortcuts.
