# Rot patch to egui-winit 0.37.0

The published crate is unchanged outside `src/lib.rs` and the new
`src/rot_input.rs`. Source and licenses are from the egui 0.37.0 release.

Rot's editor and player need left and right Shift, Ctrl and Alt transitions.
Winit reports the physical side, but egui's modifier state merges both sides
and egui does not emit ordinary key events for those six keys. Publish the
transitions alongside each viewport's next RawInput batch so Rot can keep its
existing content focus, ownership and event ordering. Synthetic presses and
repeats are ignored. Standard egui events go through the existing path.

Also retain raw motion while a focused game owns an OS grab and true lock
stops absolute cursor events, and let the host retain OS cursor visibility
while a game hides it. The host applies grabs directly on the winit window
and removes this policy when control returns to the editor or player UI.

The editor can opt its viewport in to receiving platform C/X/V clipboard
chords as ordinary key events before native clipboard handling. Focused
text edits and dedicated clipboard keys retain the standard translation.
The default policy stays enabled for native clipboard handling.
