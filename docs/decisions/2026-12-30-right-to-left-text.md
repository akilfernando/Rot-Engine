# Right-to-left text

Package P5B-301. What was built and why.

**What was wrong.** epaint 0.37 shapes one run of one font at a time and sets
the runs down from left to right in the order they are read. A single Arabic
word came out joined and right. In a line with a Latin name and a number the
words were in the wrong order, a colour change broke the joins, a paragraph
would wrap from its wrong end, and the caret was off: a right-to-left run holds
nearly two glyphs a letter, and nothing says which belongs to which.

**Laid out beside epaint, not in it.** `rot-app/src/bidi_text.rs` does the
paragraph itself and hands back an ordinary `Galley`:

- directions by the Unicode Bidirectional Algorithm, from the `unicode-bidi`
  crate (MIT or Apache-2.0, no dependencies);
- each word shaped by epaint in one piece, with its colours and slants put on
  afterwards, so letters stay joined across them. A change of size or font
  shapes the word in each and takes each letter from its own;
- lines broken in reading order, then each line's characters placed in the
  order they are seen;
- a map from every character to its place, for the caret, a press and the
  selection.

Glyphs are matched to letters by name, order and width (`shape.rs`), because
epaint does not keep the shaper's clusters. A patch to epaint could keep them,
and set a run's direction rather than let it be guessed. The ligature carets
and the matching would then be exact and a word would be shaped once. It was
not needed to get the right picture, so epaint stays as released.

**Text without right-to-left letters** is found by one pass over its bytes and
goes to epaint as before: the same `Arc<Galley>`.

**Mirroring** reflects each resolved rectangle inside its parent, after Layout
Groups have placed their children (`rot-scene/src/game_ui_mirror.rs`). One rule
then covers anchors, rows, columns, grids, fitted Texts and script positions.
Both plans are made with the scene, so a language change swaps a pointer.

**Alignment** has a new value, Language Start. Center stays the default, so no
scene changes and an old Text does not move in a right-to-left language.

**The caret** moves one character on screen for Left and Right, and by reading
order for Home, End, Backspace and Delete. It remembers which of its two
neighbours it touches, since those are two places where the direction changes.

**Values in strings** go between first-strong-isolate marks when the string has
right-to-left letters. Without them `-5` shows as `5-`.

**In the editor** the Localization page and the Inspector draw such a text on an
In Game row below its field, by the same layout, or say that no Game Font has
the letters. The field itself uses the project's fonts but egui's order: egui
finds the caret by counting glyphs, which a reordered line would break.

**Cost** of 1,000 different short texts on the CPU, debug build, load about 20,
the middle of 15 rounds: Latin 654 ms before and 668 ms after when new, 1.9 and
2.3 ms when shown again; Arabic 378 ms before and 1,069 ms after when new, 2.0
and 8.8 ms when shown again (`a_thousand_short_texts_cost`).

**Not done.** Vertical text and dictionary line breaking. No reader of Arabic or
Hebrew has checked the result.
