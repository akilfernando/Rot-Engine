# Compare two looks in Harbor Bell

Open a copy of the full [Harbor Bell project](../../examples/content/harbor-bell/README.md).
Try a cool overcast coast or a warm low sun. Both use the same Harbor Camera
and Warm Stone on the Bell Pedestal. Keep the **Game** view the same size
and leave **Surface HDR** exposure at 0 EV for the comparison. Leave the
stone's Roughness at 0.88 until you have both shots.

## Pick a sky and light

| Setting | Cool overcast coast | Warm low sun |
| --- | --- | --- |
| Procedural Sky preset | Studio | Sunset |
| Sky intensity | 1 | 1 |
| Sky zenith, horizon, ground (linear RGB) | `[0.55,0.58,0.62]`, `[0.76,0.76,0.75]`, `[0.22,0.21,0.20]` | `[0.08,0.14,0.36]`, `[0.88,0.42,0.18]`, `[0.10,0.07,0.06]` |
| Evening Sun color (sRGB, 8-bit picker) | `223, 236, 255` | `255, 215, 166` |
| Evening Sun color (linear RGB for MCP) | `[0.74,0.84,1]` | `[1,0.68,0.38]` |
| Evening Sun intensity | 0.65 | 3.2 |
| Evening Sun rotation X, Y | −50°, −40° | −20°, 35° |

The stronger sky relative to the sun softens the contrast between faces on
the coast. The low sun brings warmer highlights from a different side.
Compare the pedestal's top and sides, the bell's highlight and the horizon.
The stock sample has directional shadows off. Keep that choice in both
shots if you want to compare just the sky and sun. These are editable
starting values. Try a new sky intensity or sun angle and take another shot
from the same camera.

**In the editor**, use **Edit → Scene Display → Sky & IBL** and select the
preset under **Procedural Sky**. Leave **Show Sky Backdrop** on in this sample.
Choose **Done**. Select **Evening Sun** in the Hierarchy. Set **Color** and
**Intensity** in **Directional Light** and **Rotation X/Y** under
**Transform**. Keep the other Transform and light fields. Leave exposure,
fog, grading, post effects and anti-aliasing as authored.

**Through MCP**, open **Game** and use `rot_tools` to describe any additional
command below. Find the sample objects and light by inspecting the scene.

1. Call `material_inspect` to read the current Scene Display and stone.
   For the sky-only comparison, pass the current session and revision to
   `scene_display_set` with only the full `sky` block. Use the table's
   `zenith`, `horizon`, `ground` and `intensity`, and carry forward
   `show_backdrop`. Omit the other top-level groups to preserve the
   grade, effects, AA and exposure. Harbor Bell already uses Procedural Sky.
2. Read `scene_components_inspect` for `sun` / `sun-component`. Use
   `scene_components_edit` to replace that component with the inspected
   values plus the chosen color and intensity. Read the sun transform with
   `scene_inspect` and use `scene_transform` to change only rotation X/Y.
   MCP takes radians. The two X/Y pairs are approximately
   `[-0.872665,-0.698132]` and `[-0.349066,0.610865]`. Carry forward
   rotation Z, translation and scale. Use the current guards after each edit.
3. Read back the settings and call `viewport_screenshot` with
   `{"view":"game"}`. Compare the camera and source dimensions in each
   receipt. If the Game view is unavailable after an edit, let it redraw
   and capture again. Use the full native Game view to judge fine detail.

## Tune the stone after the comparison

In **Bell Pedestal → Mesh Renderer**, open the **Warm Stone** material
menu and choose **Edit Material**. Compare Roughness 0.88 with 0.50
under the same light. Lower roughness narrows highlights. The result is
easier to see when the light and camera can reflect across the face you are
judging. Use a linear roughness map if you need separate wet and dry
patches. Keep tint and metallic fixed for this test.

For MCP, check `stone` and its users in `material_inspect`.
`scene_material_set` edits the shared material. Pass its current writable
fields, including texture roles and material response, with only
`response.roughness` changed. Omit the optional `surface_shader` and
`material_graph` source fields to keep existing shader and graph sources.
Use the scene/session and asset revision guards from the fresh read.

The sky, light, transform and material edits have their own shared Undo
steps. If a creator edits the stone during a prepared sky change, a
`stale_revision` response means reread the current display and finish
before retrying the sky. Undo the sky change to check that the creator's
roughness stays. Save and reopen to compare the authored result again.
