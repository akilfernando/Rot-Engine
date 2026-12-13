# P5A-UX-PICKER · Reach every Add Component choice

Lane UX · Size S

**Outcome.** Open Add Component on a laptop, browse the full list, pick Script and attach Walk.lua. A creator who does not know the name yet can reach every available choice. Filtering, Enter and Escape keep working.

**Why.** While building Fern Walk in Basic 3D at 1440 × 900, the Script button appeared below the bottom of the editor. The unfiltered list had no scrollbar. Typing Script into Search revealed the command. A native Windows runner on `b2675093` at 1024 × 768 also left a brand-new script below the visible rows of the second list. Its scroll area clipped the bottom rows when the popup sat just below Add Component. An access-tree click landed outside the window. The first walkthrough should support browsing as well as search.

**Facts.** At `849ad39b`, `crates/rot-editor/src/scene_editor/component_inspector.rs::ComponentPicker::show_with_label` paints the search field once, then lists the available components. It switches to a second page for a Script. That list already has a 240-point scroll area. The first list has none. The same code serves an Inspector menu button and a Component submenu. Some choices depend on existing components. The ragdoll action and Script are at the end. See the keyboard test below the implementation. Reuse visible scrollbars and focus handling from the common UI kit.

**Do.**

1. Reproduce an unreachable final choice with an ordinary mesh and the unfiltered menu. Include a case near the bottom of a 1440 × 900 window and an anchor near the top of a smaller window. Exercise the Inspector and the menu bar route. Include the second page of the 1024 × 768 script picker with at least four choices. Verify the final item scrolls into reach and a pointer click there attaches the right asset. Use real egui frames. A test that finds a label in the access tree without checking its bounds misses this defect.
2. Bound the popup to the available editor space. Keep Search visible, give overflow a clear scrollbar and retain the natural short height for a short list. Ensure the last row is fully reachable by wheel and keyboard and that the pointer actually activates it. Keep concise labels, names on focus, stable IDs and normal control sizes. Avoid a nested scrollbar when opening the script list. Align the first page after a filter changes or the menu reopens.
3. Check that focus moves into Search on opening, Enter on a filtered first match opens the Script list, immediate typing narrows it, Enter attaches exactly once and Escape closes without changes. Two files with the same name in different folders must stay distinguishable. Test long filenames, no matches, disabled and already-present components, and no ready script. Preserve all choices in their existing order. Avoid changing global menu behavior.
4. Use only the private silent workspace-2 route on a scratch Basic 3D project. In Rot and Plain, reach Script at 1280 × 800, 1920 × 1080 and compact/high-scale sizes. Attach an actual Walk Controller, Undo, Redo, save, reopen, and build a moved game with the two input axes. Verify displacement and check existing MCP attachment coverage. Update the creator guide as necessary.

**Done when.** A first-time user can discover the final choice without guessing a search term or resizing. Both input routes reach the intended attachment. Popups and keyboard focus stay within reach. The full gate and graphics tests pass. Check the applicable UX standards with screenshots. State which checks require a focused physical session.

**Sample.** Basic 3D with Walk Controller.

**Not now.** New component types, an asset browser redesign or changes to the gameplay script.
