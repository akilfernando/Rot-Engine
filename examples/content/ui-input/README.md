# Input Field

Open [Name Entry](name-entry.scene.json) and press **Play**. The name box
has focus: type a name and the line above it greets you as you type. Press
Enter and it welcomes you. Each change and the Enter press are logged in
the **Console** as `typed` and `submitted` with the name.

To fix a letter in the middle, click just after it, or move the caret with
Left and Right, press Backspace and type the right one. Home and End go to
either end, and Ctrl+Left and Ctrl+Right move a word at a time. Hold Shift
with any of them, or drag across the text, to select; a double click
selects a word, and Ctrl+A selects everything. Typing replaces the
selection. Ctrl+C and Ctrl+X copy and cut it, and Ctrl+V pastes at the
caret as one line, cut to the 12 characters the box allows.

**greeting.lua** on the box reads its text in `on_value_changed` and
`on_submit` and sets the greeting.
