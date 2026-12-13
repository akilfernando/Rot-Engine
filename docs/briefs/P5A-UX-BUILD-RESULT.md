# P5A-UX-BUILD-RESULT · Keep controls clear after a build

Lane UX · Size S

**Outcome.** Build a game and carry on editing or send the next prompt. Inspect the result and open the built folder or reveal its archive when ready. Progress, warnings and the five largest files remain useful.

**Why.** A verified 1280 × 800 hosted Windows capture on `23fd710f` shows the Build finished card covering the right half of Send after an approved Agent build. On Linux at 1024 × 560 the same card obscures roughly five points on the right. A click from an accessibility tree can pass through a covered control. It cannot prove pointer access.

**Facts.** At `a83c99ac`, `crates/rot-editor/src/scene_editor/component_build/notice.rs::show_notice` draws a fixed foreground area 16 points from the right and 40 above the bottom. `component_workspace.rs::show_workspace` calls it after the dock. `component_chrome.rs` reserves a one-line status bar and already shows background progress, Cancel, a message and counts. The bar precedes the dock in layout and follows the dock for focus. `ai_indicator.rs` uses the card rectangle and `capture_commands.rs` knows its ID. `scripts/mcp_sessions_smoke.py` waits for Open Build Folder after a build. Read the adjacent status and result tests, UX standards and the guide's Play and Build section.

**Do.**

1. Demonstrate the collision using real egui frames, the dock fixture in component_dock.rs and the injected build status in component_build/notice.rs. Include the two sizes above, a moved or maximized Agent, a different dock arrangement and Maximize on Play. Show where a pointer click goes as well as visible bounds. Use a private fake client when a click could send a message.
2. Use the existing status bar for the running and final states. Give success a clear named, keyboard-accessible way to open the details. Keep the useful elapsed time, stage and Cancel while running. Preserve cancelled, failed, launch-failed and development outcomes, concurrent import, warning and error counts, prefab feedback and the Console. The default presentation must leave the dock clear, avoid changing its size or stealing focus, and survive until the result is dismissed or superseded. Respect the short cancellation timeout.
3. Keep the existing folder and archive actions. On demand, show the path, number and total size of files, five largest, warnings, log and development marker. Give long paths and many warnings a bounded, scrollable view. Check Tab, Enter, Escape and focus restoration. Do not accidentally direct a click to an underlying editor action when dismissing. Preserve capture and the AI activity indicator, including what happens while the details are open. Keep shared-file edits small.
4. Exercise a real build on a scratch Button Counter. In the hosted Windows and silent Linux Agent build smoke tests verify the final status, an unobstructed composer, opening and closing the report, and the exact moved game. Use an actual pointer at the Send bounds with the existing test fixture and inspect a known local response. Do not launch a real client or system file manager. Inspect Rot and Plain at compact, 1280 × 800 and 1920 × 1080 dimensions, including a scaled view. Check standalone Build, Build and Run and archive cases as applicable. Update the guide and existing tests that assume an always-open card.

**Done when.** The creator can read a build's result, reach all existing actions, then keep working with the keyboard or mouse. Usable feedback does not obscure another panel by default. Run named regressions, full gate, relevant graphics and native Windows checks. Record physical checks separately.

**Sample.** Button Counter.

**Not now.** Changing output formats, approval rules, the Agent protocol or the docking system.
