# Input Field Inspector settings

Implementation choices for P5B-309.

Choosing Password sets Line Type to Single Line and disables that control
until Content Type returns to Standard. Changing to a single-line mode
removes line breaks from Text, using the same rule as a paste into a
single-line field. Undo restores the settings and the original text
together.

For a multiline Text edit in the Inspector, Enter commits and
Shift+Enter inserts a line break. Play uses the selected Line Type.
