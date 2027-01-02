# Password Input Field mask

Implementation choices for P5B-309.

An accented letter or a joined emoji uses one dot, matching the caret's
character boundaries. The painter prefers a bullet from the chosen font
and can use a fallback font or a period.

The direction of the dots determines horizontal movement. Word deletion
removes text between the caret and the corresponding end of the field.
