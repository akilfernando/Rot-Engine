# Multiline Input Field caret

Implementation choice for P5B-309.

At a soft wrap, the caret stays with the character it touches. Typing places
it after the inserted character, so it can sit at the end of the upper row.
Clicking the start of the next row places it before that row's first
character. Both positions have the same byte offset in the field.

A selected line break gets a short highlight on the row it ends, including
when that row is empty.
