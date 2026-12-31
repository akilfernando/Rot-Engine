# Multiline Input Field caret

Implementation choice for P5B-309.

At a soft wrap, the caret stays with the character it touches. Typing places
it after the inserted character, so it can sit at the end of the upper row.
Clicking the start of the next row places it before that row's first
character. Both positions have the same byte offset in the field.
Home and End use the visible edges of their row. End at a soft wrap stays
on the upper row, even when the last character in reading order is drawn
away from that edge.

A selected line break gets a short highlight on the row it ends, including
when that row is empty.

Up and Down remember the horizontal position in layout points until the
player edits the text or places the caret another way. Home and End use
reading order on the current row. Command plus Left or Right on macOS
uses the visual edge of the row.

Left and Right cross one visible character at a time. At a row edge the
current row's reading direction determines which neighboring row comes
next. Crossing a soft wrap can change the caret's row while keeping its
byte offset. Word movement also follows the reading direction of the
current row.
