# Terrain shapes

Built in P5B-288: noise, stamps, erosion and paint by slope and height for terrain, as brushes, in the Shape Terrain window and in `terrain_sculpt`.

## One set of functions

The shapes are functions on a `Terrain` in `rot-assets`, without editor code. The brush, the window and the tool call the same ones, so a preview is the file that Apply writes.

They work in `f64` and use integers, `+ - * /`, square root, `floor` and `round`, one sample after another on one thread. IEEE 754 defines those results to the last bit, which the library's sine, cosine and powers do not have. A checksum in the tests pins four results; the Windows job compares the same numbers. Heights are rounded to 16 bits once, at the end, so ten passes lose no more than one.

Noise is layered gradient noise (Perlin 2002; the ridges after Musgrave). Water erosion follows single drops (Beyer 2015), and slides move ground steeper than its angle of rest to its lower neighbours (Musgrave, Kolb and Mace 1989). Drops lay down everything they carry before they end, so the total height stays the same but for rounding and for ground that stops at the terrain's lowest or highest height. The code is new and adds no dependency.

## Preview

The window works on a copy on its own thread and swaps the finished mesh into the Scene view, as a brush stroke does. The mesh is rebuilt once for each finished piece of work. Work that has run for a quarter of a second is stopped when a setting changes; shorter work finishes, so a dragged number shows the ground on the way.

Apply hands the finished bytes to the asset worker, which writes them only over the bytes the work began from. Everything else that ends the window leaves the file alone. A step in the Undo history holds the file before and after, as a stroke does.

## Stamps

Three pictures are part of the editor, so they work in every project and in a call from an AI app. A script in the repository draws them. Eight grey bits would leave steps on a wide stamp, so a picture is sampled through a smooth cubic curve.

Highest and Lowest measure from the ground under the stamp's middle. Measuring from the terrain's lowest ground would make a crater or a mountain depend on ground far away.

## Left out

Terrain above 257 by 257 samples, edits that can be changed after Apply, and 16-bit height images.
