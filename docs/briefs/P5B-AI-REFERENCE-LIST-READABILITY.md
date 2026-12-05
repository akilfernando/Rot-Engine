# P5B-AI-REFERENCE-LIST-READABILITY — Read Script list targets in the Inspector

**Outcome.** A creator can read the selected targets in the Inspector
while checking or taking over an AI app’s change to a Script list.

**Why.** After Codex reordered Waypoints, the Inspector showed all four
short post names with ellipses in a panel around 400 pixels wide. The
creator should be able to check the order at a glance.

**Facts on `4121979c`.** In `component_declared_properties.rs`,
reference lists share the text and number list row. Each row reserves the
ordinary Inspector label column, then Move Up, Move Down and Remove
Entry, then uses the remaining space for the name and picker. Whole
names are available in the existing tooltip and accessible name. The
[Waypoints edit trial](https://github.com/akilfernando/Rot-Engine/pull/138)
checked the authored list and native Undo.

**Do, in order.**

1. Use a disposable Waypoints copy with Walker selected. Inspect the
   four names in the stock Script section around the width used for the
   AI handoff and in a compact window.
2. Give list references more room for the visible selected target. Reuse
   the property row and its label association, with room based on the
   actual list label rather than the full ordinary label column. Keep
   row controls and their focus, reveal, drag and picker behavior. Keep
   the full name discoverable when the field is too narrow or the
   target itself is long.
3. Repeat the native read at the same sizes. At the normal handoff width
   all four short names should display in full. Check that compact rows
   stay inside the Inspector and the picker and move controls respond.
   Check representative long and missing targets and the native undo
   of a manual reorder. Add a focused layout check for actual text
   elision, and run the gate.

**Sample.** [Waypoints](../../examples/content/waypoints/README.md).
Use the Script section of Walker’s Inspector. Verify the sample’s files
stay unchanged while the disposable copy is inspected and edited.

**Done when.** The four post targets can be read at the normal handoff
width. The creator can still use the picker, reveal the target and
reorder the list with ordinary Undo. Compact layout and long labels
retain access to the full names.

**Later.** Inspector-wide layout changes or a redesign of list controls.
