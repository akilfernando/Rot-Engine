# P5A-R2 · Restore native object clipboard shortcuts

Lane Repair · Size S · Depends on U-02

**Outcome.** Copy, Cut and Paste work from the configured shortcuts in
Hierarchy and Scene, with the same behavior as Edit menu commands.

**Why.** Keyboard authoring is an everyday workflow.

**Facts.** Vendored egui-winit converts native C/X/V clipboard chords before
Rot's remappable bindings can see them. Its paste branch reads the OS
clipboard. The editor's binding filter also treats focused hierarchy rows as
ordinary focus owners.

**Do.**

1. Add a per-viewport editor opt-in to the existing egui-winit Rot input
   policy. In the native clipboard interception, let the ordinary platform
   C/X/V chords reach the standard Key branch for the active object-editing
   or shortcut-capture context, before any platform clipboard call. Retain
   native handling for text input, other contexts and dedicated clipboard
   keys. Keep the default egui-winit policy unchanged. Update ROT-PATCH.
2. Use the existing remappable command route. Permit actual Hierarchy row
   and Scene focus for these commands. Respect text and inline rename,
   popup/modal, game input and editing guards. Focus and ownership must
   clear when they stop applying. Dispatch one mutation per press.
3. Check native translation at its boundary and the real editor command
   journey through app-scoped inspection. Exercise Copy, Cut, Paste, Undo,
   a remapped shortcut, and synthetic TextEdit clipboard events with
   in-memory output. Preserve normal text focus and clipboard behavior.
   Run the gate and update the creator guide.

**Done when.** The normal platform chords reach Rot's Copy, Cut and Paste
commands in object context. Text editing retains native clipboard
handling. Each successful Cut or Paste uses one Undo step.

**Sample.** Use a disposable project with a small object hierarchy.

**Not now.** Paste across scenes or projects, new MCP clipboard tools, or
changes to clipboard storage.
