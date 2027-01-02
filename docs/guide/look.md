# Set the look

Use the **Basic 3D** project so you have a cube, ground and a sun to light.

## Adjust lights and shadows

1. Select **Sun** in the **Hierarchy**. In its **Directional Light**
   component, use **Color** and **Intensity** to set the light.
2. The sun in a new project already casts **Shadows**; on another
   Directional Light, turn them on. Choose a **Quality**. The defaults suit
   flat ground and ordinary props. For an unusual scene, open **Advanced
   Shadows** and adjust **Depth Bias** and **Normal Offset** if the shadow
   has speckles or separates from its object.
3. For a local light, use **Object → Light → Point Light** or **Spot
   Light**. It appears at the center of the Scene view; position it with
   **Move**. For a window or a panel, see
   [Light from a window or a panel](#light-from-a-window-or-a-panel).

In [Rot Yard’s Gallery](../../examples/rot-yard/README.md), select **Hero
Spot Light** in the Hierarchy, then Ctrl-click **Alcove Spot Light** to
add it to the selection (Command-click on macOS). In the shared **Spot
Light** component, type `+=2` in **Range** and press Enter or Tab.
The ranges go from 14 and 12 to 16 and 14. Each fixture keeps its own color,
aim and cone angles. One **Edit → Undo** restores both ranges. You can also
edit shared properties on a selection of **Point Lights**.

## Light from a window or a panel

An **Area Light** shines from a whole rectangle or disc, so it lights
softly nearby and leaves a highlight of its own shape on a smooth floor.

1. Choose **Object → Light → Area Light**. It shines along its blue
   arrow, the way a Spot Light does: turn it with **Rotate**, or point it
   with **Aim at**.
2. Choose its **Shape**: **Rectangle** with a **Width** and a **Height**,
   or **Disc** with a **Radius**, in metres. In the Scene view, drag one of
   the four grips on its edge; both sides move, and one drag is one Undo
   step. The object's scale does not change the size.
3. **Range** counts from the nearest point of the shape. The light fades
   to nothing there.
4. **Two-Sided** lights from its back as well. Without it the back is dark.
   A light has no surface of its own: to see the panel, put a glowing
   material on a mesh beside it, a little behind the light.
   For a window, put the light a centimetre or two inside the wall.

**Intensity** is the light straight ahead from far away, the same as a Point
Light's of that Intensity. A larger shape with the same Intensity is not
brighter; it spreads the same light over more surface. A one-sided light
gives less toward its sides. Close to a small light the picture is brighter
than a Point Light's, which holds back within about a metre.

**Shadows are drawn from the middle of the shape**, not from all of it. The
edge is as soft as **Softness** makes it, and does not widen with distance
as a real window's would. Use one light for a panel up to about the size of
the things it lights, or **Shadows** off for a wide, soft fill. A one-sided
light's shadow covers 150 degrees ahead of it; past that, near its own
plane, nothing is shaded. It uses one shadow map as a Spot Light does; a
two-sided light uses six, as a Point Light does.

Each Area Light costs about three times a Point Light where it reaches, and
a Disc about twice a Rectangle. Keep **Range** short when you place many.

**Bake Lighting** samples the whole shape, so the bounce it stores is soft
where part of the light is hidden.

The light on a matte surface is exact. The highlight on a shiny one is an
approximation: right for a small or far light, and at worst about a seventh
off the brightest point, on a half-rough metal floor the light nearly
touches. The numbers are in
[the decision note](../decisions/2026-12-29-area-lights.md).

In **Legacy SDR** an Area Light draws as a Point Light, or as a half-turn
wide Spot Light when it is one-sided. A scene with an Area Light opens only
in an editor that has them; an older one reports the unknown kind and does
not open the scene.

In Lua, `light:set_width(3)`, `light:set_height(1)` and
`light:set_radius(0.5)` change the size during Play, and a Timeline can key
the same fields.

## Shine a light through a picture

A **Cookie** is a picture a Spot Light or the sun shines through: a paned
window, a lampshade, the shade under a tree. White lets the light pass,
black or a transparent part blocks it, and a colour tints it.

1. Import the picture with the **Base Color** role.
2. Select a **Spot Light** or a **Directional Light** and choose the picture
   as its **Cookie**, or drag it there from **Assets**.
3. A Spot Light fits the picture to its **Outer Half-Angle**, so the cone's
   round edge cuts its corners off. Turn the light about its own arrow to
   turn the picture; its top is the object's local +Y.
4. On a **Directional Light**, set **Cookie Size**: the picture repeats every
   so many metres, starting from the object's position. Use one whose edges
   meet. Move the object to slide the pattern over the ground.

A view draws the light of at most 16 different pictures, each at 512 by 512.
Lights that share a picture count once. Past 16, in the order of the
lights' component IDs, a light shines without its picture and the Inspector
says so; it does the same when the picture is missing or is not a Base Color
texture. The pages take 2.8 MB of graphics memory each.

**Bake Lighting** colours the bounce with the picture, read at 64 texels
across. Reflection Probes and Light Probes see it as they see the room.
Point and Area Lights take no Cookie, and a render texture cannot be one.
Fog shows the beam where [Light Shafts](#light-shafts-in-fog) are on; clear
air never does. **Legacy SDR** leaves Cookies out. A
scene with a Cookie opens only in an editor that has them.

The [light shapes sample](../../examples/content/light-shapes/README.md) has
a room with a window, a lamp and a round panel, and a yard under a tree.

## Shape shadows

1. To keep an object from casting a shadow, select it and, in its
   **Mesh Renderer**, set **Cast Shadows** to **Off**. **Shadows Only** does the
   reverse: the object casts its shadow but is not drawn, which suits a
   hidden blocker that shades a window. The Scene view draws a
   **Shadows Only** object while it is selected so you can find and move it; the
   Game view and a built game never draw it.
2. To soften a shadow's edge, raise the light's **Softness** from 0
   (sharp) to 1, which widens the edge over four shadow texels. It works
   for the sun and for Spot, Point and Area Lights.
3. To choose how far the sun's shadows reach, choose
   **Edit → Scene Display**, clear **Automatic** beside **Shadow Distance**,
   and type a distance in metres from 1 to 1000. Shadows fade out over the last tenth
   of that distance. A shorter distance gives sharper shadows near the
   camera. **Automatic** follows the scene's size, from 60 to 250 metres.

Scenes saved with these settings open only in an editor that has them;
an older editor reports the unknown field and does not open the scene.
**Legacy SDR** scenes keep one sun shadow map for the whole scene, so
they ignore **Shadow Distance** and draw **Softness** as a sharp edge.

## Light only some objects

A light can leave out whole layers, for example a rim light that touches
only the hero.

1. Name a layer under **Edit → Project Settings → Physics** and choose it
   in the object's **Layer** row.
2. Select the light. Under **Affects Layers**, untick every layer it
   should not light. Each tick is one Undo step.

An object on an unticked layer gets no light from this light and casts no
shadow from it. Ambient light, the sky and other lights still reach the
object, and other lights still draw its shadow. This works for Point, Spot,
Area and Directional Lights, in **Surface HDR** and **Legacy SDR**, in the
Scene view, Game and a built game.

**What ignores it.** Baked lighting, Light Probes, Light Probe Volumes and
Reflection Probes light every layer, so a bake can still add this light's
bounce to an object the light leaves out. Fog and the sun in the sky do not
read it either.

A tick changes only its own layer, so on a light you set here, a layer you
name later is lit until you untick it. Lua and AI apps set the whole list.
Deleting a layer ticks its slot again on the open scene's lights. Scenes saved with a layer
unticked open only in an editor that has Affects Layers.

In Lua, `light:set_affects_layers({"Hero"})` changes the layers during Play,
and `object:set_layer("Hero")` moves an object into the light from the next
frame. AI apps set `affects_layers` on the light with
`scene_components_edit`: bit `n` lights layer `n`, and a `replace` that
leaves it out keeps it.

In the [camera looks sample](../../examples/content/camera-looks/README.md),
**Rim Light** lights only the green block.

## Set the atmosphere and post-processing

1. Choose **Edit → Scene Display**. New scenes and projects use the
   **Surface HDR** **Profile** with a daylight sky. Scenes made before
   2026-12-01 keep **Legacy SDR** until you change it, and you can choose
   **Legacy SDR** here for a flat, unlit-sky look. Use **Exposure (EV)** to
   adjust overall brightness.
2. Under **Sky & IBL**, choose **Procedural Sky** and try **Sunset**.
   **Sky Intensity** changes the sky's lighting contribution. Turn on
   **Show Sky Backdrop** to see the sky behind the scene.
   To light the scene from a photograph or a painted panorama, import an
   equirectangular `.hdr` file into **Assets**, then choose **HDRI** and
   pick it under **Panorama**. **Rotation** turns it around the vertical
   axis. The image becomes the backdrop, the ambient light and the
   reflections; **Sky Intensity** and **Show Sky Backdrop** still apply.
   Open the [HDRI sky sample](../../examples/content/hdri-sky/sky.scene.json)
   as a project to try it. AI apps set the same thing as `sky_image`.
3. Under **Fog**, choose **Exponential**, then try the **Mist** preset.
   Change **Density** or **Fog Color** to tune the haze. Turn on
   [**Light Shafts**](#light-shafts-in-fog) to see the sun's beams in it.
4. Under **Post-Processing**, choose **Custom** and try **Cinematic**.
   **Cinematic** sets a complete look. **Performance AA** selects FXAA
   and keeps your current tonemapper, grading, bloom and SSAO. AI apps can
   read the full `post_process` in `material_inspect`, set `anti_aliasing`
   to `fxaa`, and send the complete value with the inspected scene guards
   through `scene_display_set`.
5. Turn on **Depth of Field** to blur what is nearer or farther than the
   subject. **Focus Distance** is the sharp distance from the camera in
   metres, **Focus Range** is how deep the sharp zone is around it, and
   **Blur** is the strongest blur (1 is a radius of 1.5% of the view
   height). Turn on **Auto Exposure** to let the view brighten in dark
   rooms and dim in sunlight, at **Adaptation Speed** EV per second.
   **Min Exposure (EV)** and **Max Exposure (EV)** limit how far it goes;
   **Exposure (EV)** is added on top. Both are off by default, apply to
   Surface HDR only, and are named `depth_of_field` and `auto_exposure`
   inside `post_process` for AI apps. The Scene view stays sharp and
   unadapted so you can edit; see both in the Game view, Camera Preview,
   Play and a built game. Open the
   [lens sample](../../examples/content/lens/lens.scene.json) to try them.
6. Use the scrollbar or press Tab through the later controls. **Done** stays
   below the form. Select **Done**, then choose **File → Save** to keep the
   display settings.

## Post-processing

The last fields under **Post-Processing** grade, grain and fringe the
finished image. They apply to Surface HDR scenes in the Lit view.

- **Lookup Table** grades the colour with an image: a strip of 16, 32 or 64
  squares (256x16, 1024x32 or 4096x64 pixels). Red runs across each
  square, green down it and blue from square to square. Choose a strip
  already imported as Linear Data. On Linux, select an image in **Assets**
  and choose **Import as Linear Data** to make it available here. **Lookup Strength** blends from the ungraded image (0) to the full
  grade (1). A strip of another size, an image with another role, or one
  that is missing or still importing leaves the image ungraded and is
  named in the Console. `scripts/make_lookup_tables.py` writes a neutral
  strip to edit in an image editor, and a warm one.
- **Film Grain** adds noise from 0 to 1, and **Grain Size** sets its size
  from 0.5 to 4. The grain moves in Play and a built game, holds still
  while the game is paused and in Edit mode, and moves in the Scene view
  while **Animate Materials** is on. The same moment of Play always
  draws the same grain, and grain is the same size at any render scale or
  window size.
- **Chromatic Aberration** draws red and blue apart towards the edges of
  the view, from 0 to 1. The centre is unchanged.

The image is finished in this order:
[screen reflections](#screen-reflections), before glass and particles are
drawn; the view
[under water](#see-under-water); [light shafts](#light-shafts-in-fog); [TAA](#anti-aliasing) when it is
chosen; depth of field, then
[motion blur](#motion-blur); [lens flares](#lens-flares); chromatic
aberration as the scene image is read; ambient occlusion, bloom and exposure; **Temperature**,
**Tint**, **Contrast** and **Saturation**; the tonemapper; **Vignette**;
FXAA; the lookup table; the Screen Color Shader; film grain. A scene drawn
at a lower **Render Scale** is scaled up as it is read, so every effect
works at the full window size. Game UI, the HUD and Stats are drawn
afterwards and are never graded, grained or fringed. Render textures and
the Scene view's debug views are drawn without these three effects.

With every field at its default nothing extra is drawn and the scene file
does not change. A scene that sets one of these fields needs this version
of the editor: an older editor refuses to open it and names the field.
On Linux, AI apps can import a strip with `asset_import` and `texture_role`
`data_linear`. On either desktop, an app can use an existing strip and
set the same values in `post_process` through
`scene_display_set` as `color_lookup` (`texture`, `strength`),
`film_grain` (`strength`, `size`) and `chromatic_aberration`
(`strength`). A script can change any post-processing value while the
game runs with `host.post.set`; see
[Post-processing](../LUA-API.md#post-processing).

Open the [graded look sample](../../examples/content/graded-look/graded.scene.json)
as a project and enter Play. The hall is drawn with a warm lookup table,
grain and a light fringe, and a script fades the colour out over three
seconds; the HUD text keeps its colour.

## Screen reflections

With **Screen Reflections** a wet floor or polished metal mirrors what stands
on it, also while it moves. The engine looks each reflection up in the picture
it has just drawn. Where the picture does not show it, the surface keeps its
reflection of the sky or of a
[Reflection Probe](#reflect-a-room-with-a-reflection-probe).

1. Choose **Edit → Scene Display**, set **Post-Processing** to **Custom** and
   tick **Screen Reflections**. It is off until you do.
2. Give the floor's **Material** a low **Roughness**, such as 0.1. Only a
   surface smoother than the **Roughness Limit** mirrors.

| Setting | Values | |
| --- | --- | --- |
| **Mirror Intensity** | 0 to 1, 1 at first | How far the mirror replaces the baked reflection. |
| **Mirror Distance** | 0.5 to 500 metres, 20 at first | How far a mirrored thing may be from the surface. Things fade out over the last third. |
| **Roughness Limit** | 0.1 to 1, 0.5 at first | Rougher surfaces mirror nothing. Reflections soften and fade towards the limit. |
| **Thickness** | 0.01 to 10 metres, 0.3 at first | How deep things are taken to be. Lower it when a thin rail smears; raise it when mirrors have gaps. |
| **Mirror Quality** | **Low**, **Medium**, **High** | Low and Medium follow one ray for four pixels, High one for each. Each follows it more closely than the last. |

**What a mirror cannot show.** It holds only what is in the picture: nothing
beyond its edges, behind the camera, hidden behind something else, or on the
far side of a thing. Towards the edges a mirror fades into the baked
reflection, so a **Reflection Probe** in the room hides the change. Glass,
water, particles, sprites that blend and world UI are not seen in a mirror and
do not mirror; they are drawn over it.

- A **Normal** map can lean a reflection into the surface itself. There the
  surface keeps its baked reflection, more often far away and at a low angle.
- **Unlit** materials, **Lit** sprites and tilemaps mirror nothing, and are
  seen in mirrors.
- Every view has its own: split screen, render textures, the Scene view and
  orthographic cameras. **Legacy SDR**, the debug views, Reflection Probes and
  baked light have none.
- Each frame is worked out from that frame alone, so a cut to another camera
  shows the right mirror at once. [TAA](#anti-aliasing) smooths its edges.
- [Fog](#set-the-atmosphere-and-post-processing) covers a mirror as it covers its surface.
- A [Post Process Volume](#post-process-volumes) can fade the first four settings.
- A [quality level](play-and-build.md#package-the-game-on-linux-or-windows)
  can lower the **Mirror Quality** or turn mirrors off.

A view with Screen Reflections off, or with nothing in it that may be smooth
enough, costs nothing. A material with a **Material Graph** or its own WGSL
always counts, whatever its **Roughness**: only drawing it tells what it
returns. Read what a mirror costs as **Screen Reflections** in the Profiler's
[GPU Passes](play-and-build.md#gpu-passes).

A script changes the settings with `host.post.set({screen_reflections = {intensity = 0.5}})`;
AI apps set `screen_reflections` in `post_process` with `scene_display_set`. A
scene with one of these settings opens only in an editor that has them.

The [screen reflections sample](../../examples/content/screen-reflections/README.md)
is a room with a wet floor, a thing that moves over it and a Reflection Probe.

## Light shafts in fog

**Light Shafts** show light on its way through the fog: the sun comes through
a window as beams, broken where a pillar stands in the way, and a torch glows
in the mist around it.

1. Choose **Edit → Scene Display** and pick a **Fog**. The shafts are part of
   the fog: where it is thicker they are brighter, and clear air shows none.
   A dark **Fog Color** and a **Density** near 0.05 suit a room.
2. Tick **Light Shafts**. The **Directional Light** shows at once. Turn on its
   **Shadows**, or it shines through walls.
3. For a **Point Light** or a **Spot Light**, select it and tick its own
   **Light Shafts**. It is off on every light until you do.

| Under Fog | Values | |
| --- | --- | --- |
| **Shaft Strength** | 0 to 16, 1 at first | Multiplies the light the fog shows. |
| **Scattering** | 0 to 0.9, 0.3 at first | 0 glows the same from every side. Higher leans the glow towards someone who looks into the light, and dims it from the side. |
| **Shaft Quality** | **Low**, **Medium**, **High** | Low draws at a quarter of the view's size each way, the others at half. High takes twice the steps of Medium. |

**How much light.** The fog fades the picture by some share and adds its own
colour, as it does without shafts. The shafts add the light each metre of fog
turns towards the camera, in proportion to how much that metre fades, so fog
that fades nothing shows nothing and **Max Opacity** limits both. Sunlight that
nothing blocks brightens all of the fog, so an open view needs a lower **Shaft
Strength** than a room.

**Which lights.** A view shows the sun and up to 16 Point and Spot Lights: those
whose **Range** is in the view, ranked by colour, **Intensity** and how large
the range looks. Any past 16 do not glow, and still light the room. A light
without **Shadows**, or one past the sixteen shadow tiles, glows through walls.
**Cookies** colour the beam. Area Lights do not show in fog, and
**Affects Layers** does not change what the fog shows.

**Glass, particles, sprites, water and world UI** write no depth, so the shafts
of the whole way to the solid surface behind them are drawn over them. They are
not coloured by the glass. Cutout sprites and leaves count as solid.

- The sky has no distance. Shafts in front of it count in full for the first
  100 metres and by **Sky Affect** beyond, less and less above the horizon.
- The sun's beams are cut within its shadows' reach
  (**Shadow Distance**); beyond it the fog is lit as if nothing stood there.
- Every view has its own: split screen, render textures, the Scene view and
  orthographic cameras. **Legacy SDR**, the debug views, Reflection Probes and
  baked light have none.
- With [TAA](#anti-aliasing) the shafts settle over a few frames. Without it
  they hold still, a little softer at the edges.
- [Ambient occlusion](#post-processing) darkens them in corners as it does fog.
- A [quality level](play-and-build.md#package-the-game-on-linux-or-windows)
  can lower the **Shaft Quality** or turn the shafts off.

A scene with Light Shafts off, no fog, or no light to show costs nothing.
Turned on, they take GPU time that grows with the view's size; read it as
**Light Shafts** in the Profiler's
[GPU Passes](play-and-build.md#gpu-passes). On an Intel laptop GPU at 1920 by
1080 the sun alone took 1.2, 4.4 and 7.9 ms at Low, Medium and High, and the
sun with eight lights 2.1, 8.8 and 15.2 ms. MSAA 4× added 1 to 3 ms, as the
scene's depth must then be kept.

A script switches a lamp with `light:set_light_shafts(true)` and reads
`light.light_shafts`; a Timeline and a Visual Script can set it too. AI apps
set `light_shafts` on the light with `scene_components_edit`, and inside `fog`
with `scene_display_set`. A scene with either setting opens only in an editor
that has them.

The [light shafts sample](../../examples/content/light-shafts/README.md) is a
room with a window, a sliding door, a torch and a lamp.

## Lens flares

A **Lens Flare** is the glow, streaks and row of discs a bright light throws
across a camera's lens.

1. Select a light, or any object that should glint, and choose **Add
   Component → Lens Flare**. An object holds one.
2. Choose a **Preset**: **Sun**, **Lamp** or **Streak**. A preset replaces
   the elements, **Size** and **Source Radius** and keeps **Intensity** and
   **Color**.
3. Under **Elements**, change the shapes. Each is a **Disc**, **Ring**,
   **Streak** or **Texture**. **Position** places it on the line from the
   source through the middle of the view: 0 is at the source, 1 the middle
   and 2 as far again on the other side. **Size** is a share of the view's
   height.

The flare adds light to the picture, so a **Texture** on black needs no
transparent parts; import it with the **Base Color** role. Bloom and the
tonemapper act on the flare as on the scene.

Beside a light the flare takes the light's colour and goes out with it. The
flare of a **Directional Light** comes from where its light does, however
far; an orthographic camera has no such place in its picture and draws none.
Any other flare comes from the object's position.

The flare fades by how much of the source shows. The view checks 32 points of
a disc **Source Radius** wide against the depth of the scene, and eases over
about a quarter of a second of game time, so a paused game holds it. Each
view fades on its own. It starts again at the full value after a camera cut.
Near the edge of the view it fades out, and a source outside the view draws
none.

- Glass, water, particles, sprites and world UI write no depth, so they do
  not hide a source.
- A view draws at most 32 flares, the first in Hierarchy order, with up to
  16 elements each.
- Split screen views and render textures draw their own flares. **Legacy
  SDR** draws none. A Screen Color Shader sees them in the picture. Baked
  reflections and light probes leave them out.
- Ambient occlusion is applied after the flare, so a dark corner behind one
  dims it a little. Depth of field and motion blur leave it sharp.

In Lua, `host.self:component("LensFlare")` has `set_enabled` and
`set_intensity`; a Timeline can key both. See
[Lens Flare](../LUA-API.md#lens-flare). A scene with a Lens Flare opens only
in an editor that has them; an older one reports the unknown kind and does
not open the scene.

The [quarry sample](../../examples/content/particle-collision/README.md#quarry)
has a sun flare, and a lamp whose flare fades as it passes behind a wall.

## Motion blur

**Motion Blur** under **Post-Processing** blurs the Game view along the
camera's motion when it turns or moves fast, and along an object's own
motion when it moves.

- **Motion Blur** is the strength, from 0 to 1. At 1 each pixel is blurred
  over the distance it moved on screen in one 1/60 s tick of game time; at
  0.5 over half of that. At 0, the default, nothing is drawn and the scene
  file does not change. The longest blur is 5% of the view's height, at any
  window size or render scale.
- **Motion Blur Quality** is how many samples are taken along each pixel's
  blur: **Low** 4, **Medium** 8 (the default) or **High** 16. Scene
  Display shows it once **Motion Blur** is above 0.

It draws in Play in the Game view, in each split-screen view and in a built
game, for Surface HDR scenes in the Lit view. The Scene view, Camera
Preview, the material preview and render textures stay sharp, and so does
a game that is paused, by the editor or by its own Game UI, or stepped a
frame at a time.

An object that moved since the previous tick blurs along its own path on
screen, so a car passing a still camera blurs and a player character the
camera follows stays sharp. A skinned character also blurs by its bones,
so a swinging arm blurs while the body stands still. Everything else blurs
with the camera: each pixel is traced back through its depth to where the
camera saw it on the previous tick.

These blur only with the camera: transparent objects, particles, sprites,
water, Foliage swaying in the wind and materials whose shader moves
vertices. A moving object blurs within its own outline: its edges fade
into what is behind it, but the blur does not spread past them.

An object has nothing to blur against on the tick it appears: when it is
spawned, enabled again, or moved more than 10 m in one tick, as by a
teleport. It is sharp for that frame and blurs from the next. Moves of up
to 10 m a tick, 600 m a second, count as motion.

The blur follows game time, not the frame rate: the same tick always draws
the same blur, and a frame drawn two ticks after the last blurs by the
motion of one. The blur starts again, with one sharp frame, when:

- the view draws another camera;
- another scene is loaded;
- game time goes back, as on **Reset**;
- more than 0.1 s of game time passes between two frames;
- the camera's projection or the view's size changes;
- the view is new.

A jump of the same camera, such as a teleport, is not detected and blurs
across the jump for one frame.

Motion blur runs after depth of field and before exposure and bloom. The
Frame Debugger shows the objects that moved in a **Velocity** pass after
the scene: red for motion across the screen, green for motion up or down,
and black where the camera's motion is used. The pass is drawn only on a
frame where something moved. It is
set like any other post-processing value: in **Edit → Scene Display**, in a
Post Process Volume's or a camera's **Own** rows (a volume blends
**Motion Blur** by weight and switches **Motion Blur Quality** at half
weight), and from a script with
`host.post.set({ motion_blur = { strength = 0.5 } })`. AI apps set
`motion_blur` (`strength`, `quality`: `low`, `medium` or `high`) in
`post_process` through `scene_display_set`.

Open [Turn](../../examples/content/graded-look/turn.scene.json) in the
graded look sample and enter Play. The camera swings from side to side
across the hall; the pillars blur as it passes the middle and are sharp
again as it stops at each end. In
[Moving](../../examples/content/graded-look/moving.scene.json) the camera
holds still and a block slides across the hall: the block blurs as it
passes the middle, and the pillars stay sharp.

## Anti-aliasing

**Anti-Aliasing** under **Post-Processing** smooths the stepped edges of
slanted and thin shapes.

- **MSAA 4×**, the default, and **MSAA 2×** take 4 or 2 samples of each
  pixel's edges. A quality level's anti-aliasing samples limit them; see
  [quality levels](play-and-build.md#package-the-game-on-linux-or-windows).
- **FXAA** smooths edges in one pass over the finished image. It is the
  cheapest, and it softens fine detail.
- **TAA** takes one sample of each pixel, moves the camera by a different
  fraction of a pixel each frame and blends each frame with the ones
  before it.
- **Off** takes one sample with no smoothing.

When the camera and the scene hold still, as in Edit mode or a paused
game, TAA averages 8 frames, each moved within the pixel, and then holds
that image: the view stops redrawing, and a redraw shows the same pixels.
Still edges then come close to MSAA 4×. While the camera moves or game
time passes, each new frame makes up about a tenth of the blend. The frames before it are traced back
through each pixel's depth to where the camera saw them, and kept within
the colours around the pixel so they do not smear. On the first frame of
each tick, the pixels of an object that moved, and those just outside its
edge, are traced back along the object's own path instead, so it leaves
no trail behind it. This covers the same objects as motion blur does, and
an object that was spawned, enabled again or moved more than 10 m in one
tick is traced through depth for that frame.

TAA starts again, with one frame without anti-aliasing, when:

- the view draws another camera;
- another scene is loaded;
- game time goes back, as on **Reset**;
- more than 0.1 s of game time passes between two frames;
- the camera's projection or the view's size changes;
- the view is new.

TAA draws in the Game view, in each split-screen view and in a built game,
for Surface HDR scenes in the Lit view. The Scene view, Camera Preview, the
material preview, render textures and a `viewport_screenshot` of the Game
view drawn offscreen (`offscreen_game`) draw FXAA in its place, so they
look the same every time. A screenshot of the Game view on screen shows
the image it displays. The Frame Debugger names the pass **Temporal AA**;
it runs before depth of field.

What TAA does not do yet:

- Transparent objects, particles, sprites, water, Foliage swaying in the
  wind and materials whose shader moves vertices are traced through depth
  alone, so they can leave a faint trail or soften while they move.
- Details thinner than half a pixel can fade or flicker while the camera
  moves, and moving edges are a little softer than still ones.
- It is one choice for the whole scene: quality levels and cameras cannot
  choose it, and it cannot be combined with MSAA.

Set it like the other choices: in **Edit → Scene Display**, from a script
with `host.post.set({ anti_aliasing = "taa" })`, or from an AI app with
`anti_aliasing` `taa` in `post_process` through `scene_display_set`. Post
Process Volumes and a camera's **Own** rows do not change anti-aliasing.
The [graphics settings sample](../../examples/content/graphics-settings/README.md)
has an **Anti-Aliasing** button that steps through all five choices in
Play.

## Post Process Volumes

A **Post Process Volume** changes the look by area: a cold cellar, a hazy
courtyard and a bright roof in one scene. Add it from **Add Component →
Post Process Volume** on any object. The volume is a box centred on the
object that turns and scales with it; select the object to see the box in
the Scene view.

- **Global** applies the volume everywhere, with no box.
- **Size** is the box's width, height and depth.
- **Blend Distance** is how far outside the box the change fades out. A
  camera halfway through it gets half the change.
- **Weight** is how much of the change applies inside, from 0 to 1.
- **Priority** orders overlapping volumes: they apply lowest first, a
  Global volume before a local one at the same Priority, so the highest
  has the last word.
- Below these is one row for each post-processing value, with the Scene
  Display labels. Tick a row's **Override** checkbox to set that value
  inside the volume. Values left unticked keep the scene's own.
- **Screen Color Shader**, below the rows, gives the volume a shader of
  its own, written and applied as in Scene Display. While the camera is
  inside the box, or anywhere for a Global volume, it replaces the scene's
  shader. Inside several volumes with one, the highest **Priority** wins
  (a local volume over a Global one at the same Priority). The shader
  switches at the box's edge: it does not blend or fade with **Blend
  Distance** or **Weight**, though a Weight of 0 turns it off.

Numbers blend by distance and Weight. An effect a volume turns on, such as
**Bloom**, fades in from no strength; one it turns off fades out. The
**Tonemapper**, **Auto Exposure** and **Motion Blur Quality** switch at
half weight. **Anti-Aliasing**
and the **Lookup Table** image are set for the whole scene, and exposure
and fog do not change by area.

Each view resolves volumes for its own camera: the Game view, each camera
of a split screen, each render texture camera and the Scene view, whose
camera gets the volume's look while it is inside the box (without depth of
field and auto exposure, as always in the Scene view). Volumes apply over
the scene's settings and over values a script set with `host.post.set`.
AI apps add a volume with `scene_components_edit` as type
`post_process_volume`, with `overrides` shaped like `post_process`, for
example `{"grading": {"saturation": 0.2}}`; a name or value that is not
allowed is refused by name. `overrides` may also hold `screen_color`, the
volume's WGSL source, checked as `scene_display_set` checks the scene's.

Open the [post volumes sample](../../examples/content/post-volumes/courtyard.scene.json)
as a project and enter Play. The camera walks from a sunlit courtyard into
a hall whose volume desaturates the image and adds bloom and a vignette.

## A camera's own post-processing

A Camera's **Post-Processing** choice gives one camera a look of its own:
a black-and-white security feed on a monitor, a second player's view in
split screen, or a cutscene camera.

- **Scene** follows the scene's settings, a script's `host.post.set`
  values and Post Process Volumes, as every camera did before.
- **Off** draws with default values: no ambient occlusion, bloom, grading,
  vignette, grain or lens effects. **Anti-Aliasing** stays the scene's.
- **Own** shows the same rows as a Post Process Volume. Tick a row's
  **Override** checkbox to set that value for this camera. Unticked values
  still follow the scene and the volumes the camera stands in.
- Under **Own**, **Screen Color Shader** gives the camera a shader of its
  own in place of the scene's and any volume's. Without one, the camera
  draws the scene's shader, or that of the volume it is in. **Off** draws
  no shader.

Each view is finished in this order: the scene's settings, then values a
script set, then the volumes at the camera, then the camera's own ticked
values at full strength. **Anti-Aliasing** and the **Lookup Table** image
are set for the whole scene. A render texture camera does not draw
**Lookup Strength**, **Film Grain**, **Chromatic Aberration**,
**Motion Blur** or a Screen Color Shader; the
Inspector names any of these you set on such a camera.

The choice applies in the Game view, each split-screen view, each render
texture, Camera Preview (for the selected camera), Play and a built game.
The Scene view never takes a camera's look. When a camera blend starts,
the look changes at once to the new camera's; it does not blend. A value
the camera ticks also holds against `host.post.set` fades.

AI apps set `post_processing` on a `camera` through `scene_components_edit`:
`"off"`, or `{"own": {"grading": {"saturation": 0}}}` shaped like a
volume's `overrides`, with the camera's own shader in `own.screen_color`. An anti-aliasing or lookup texture value is refused
by name. A `replace` that leaves `post_processing` out keeps it; send
`"scene"` to go back.

Open the [camera looks sample](../../examples/content/camera-looks/split.scene.json)
as a project. The Game view is split in two: the left camera follows the
scene and the right camera's Own look removes the colour.

## Compare looks at fixed exposure

Try [two looks in Harbor Bell](harbor-bell-lighting.md) with the same stone
and Game camera. The guide includes both the editor and MCP steps.

## Author a Screen Color Shader

Open **Edit → Scene Display → Screen Color Shader**. The WGSL function
receives the tonemapped RGB color and screen UV coordinates. It returns
the RGB color for that pixel. The editor starts with an identity function
you can edit. Source is limited to 8 KiB and one straight-line
`screen_color` function with `let` statements and a `return`. Branches,
loops and helper functions are for material shaders only.

Add a third argument, `time: f32`, to read the seconds of game time. In
Edit, time holds still unless **Animate Materials** is ticked in the
Scene view. Call `scene_color(uv)` to read the tonemapped scene at another
point, for a blur or an outline. A point past the edge reads the edge
pixel. A shader may call `scene_color` at most 16 times.

Call `scene_depth(uv)` for the distance in metres from the camera to
what is drawn at a point, along the camera's view direction, and
`scene_position(uv)` for its world position. Use them for distance fog,
an outline where the distance jumps, or bands across the ground. The sky
reads the camera's far distance: **Far Clip**, or 100,000 m for a camera
with no far limit. Both work with anti-aliasing, at any render scale,
with an orthographic camera and on Legacy SDR. `scene_color`,
`scene_depth` and `scene_position` may be called 16 times in all; a
shader that reads depth and calls them more is refused at the
seventeenth call. Only a shader that reads depth makes the view keep its
depth for it, so other shaders cost what they did before.

A camera or a Post Process Volume can have a shader of its own: see
[Post Process Volumes](#post-process-volumes) and
[A camera's own post-processing](#a-cameras-own-post-processing). A
render texture draws no Screen Color Shader.

Choose **Compile and Apply** or press Ctrl+Enter in the source field.
Enter inserts a new line and Tab moves to the next control. A compiler
error keeps the last applied look. Press Escape to discard a pending
edit or choose **Clear** to remove the applied shader. Both applying and
clearing share **Edit → Undo**. Save the scene to include its shader in a
build.

Open the [screen color sample](../../examples/content/screen-color/tinted.scene.json)
as a project to see a cool and warm split across an empty backdrop. Use
**Next View** in the sample game to switch to the scene with the default
color. The gold HUD badge keeps its color in both. The WGSL
source also appears in [screen-color.wgsl](../../examples/content/screen-color.wgsl).
Open `outline.scene.json` in the same project for an outline: the shader
reads `scene_color` two pixels to each side, draws a line where the
brightness changes, and pulses it with `time`. Tick **Animate Materials**
to see it pulse in the Scene view; the Game view pulses in Play.

Open `depth.scene.json` in the same project for depth. The Game view is
split in two. The left camera draws the scene's shader, which fades the
far pillars into haze with `scene_depth`. The right camera, **Outline
Camera**, has a shader of its own under **Post-Processing → Own → Screen
Color Shader**. It darkens the scene, draws a cyan line where the
distance jumps and marks height bands with `scene_position`. The Scene
view in Edit draws the scene's shader only.

## Reflect a room with a Reflection Probe

1. Put an empty object inside the room and choose **Add Component →
   Reflection Probe**. Its position is the capture point.
2. Set **Radius** in world units. **Blend Distance** fades inward from
   the outer sphere to the full influence shown by the inner sphere.
3. In Edit mode, choose **Bake from Scene**. The bake captures the authored
   room, sky and direct lighting. **Cancel Bake** leaves the last panorama
   assigned. You can also choose an imported `.hdr` under **Custom HDR
   Panorama**, then adjust **Panorama Yaw** and **Intensity**.

Open [Beacon Workshop](../../examples/content/beacon-workshop/README.md) to
see the warm room meet the cool sky. If you move the probe, change the
room’s lighting or close its shutter, bake again. A bake is a still
panorama at the probe’s center. It adds local specular reflections in
Surface HDR, with two local probes contributing to a mesh at most. The
sky still supplies the backdrop and global diffuse light.

Each view can keep up to 32 distinct panoramas ready, or fewer on a
device with a smaller texture-layer limit. Probes can share a panorama.
If a panorama is unavailable, the Console reports it and surfaces use
the sky reflection where available.

The editor imports the baked HDR under `Assets/ReflectionProbes` and
assigns it in one Undo step. Keep that file in the project and save the
scene. Build includes the assigned panorama for the standalone game. Use
`rot_tools` to describe the guarded MCP operation
`scene_reflection_probe_bake`.

## Light a room with a Light Probe

Objects take their soft ambient light from the sky, even indoors. A Light
Probe replaces the sky’s diffuse light inside its radius with the light of
the room around it.

1. Put an empty object in the middle of the room and choose **Add
   Component → Light Probe**. Its position is where the room is sampled.
2. Set **Radius** and **Blend Distance** as for a Reflection Probe. Objects
   inside the inner sphere take all their ambient light from the probe;
   across the blend distance it fades back to the sky.
3. In Edit mode, choose **Bake from Scene**, or **Tools → Bake All Light
   Probes** to bake every enabled Light Probe in one Undo step. **Intensity**
   scales the baked light.

**Lighting** shows *Not baked* until the first bake; an unbaked probe
changes nothing. The bake stores nine colours in the scene, so a built game
shows the same light on every machine and never bakes. It captures the room
with its direct lights and the sky but without other Light Probes, so the
light has bounced once at most. Bake again after you move the probe or
change the room’s lights.

Every PBR object uses the probe, moving or not: the two strongest probes
at the centre of its bounds light it. Only diffuse light changes; specular
reflections come from the sky or a Reflection Probe. In [Beacon
Workshop](../../examples/content/beacon-workshop/README.md) the cart loses
the blue sky fill and picks up the kiln’s amber glow as it rolls through
the doorway. AI apps bake with `scene_light_probe_bake`.

## Fill a room with a Light Probe Volume

One Light Probe gives everything inside its radius the same light. A Light
Probe Volume stores light at a grid of probes in a box, so an object moving
through the room brightens near a glowing window and dims in a far corner.

1. Put an empty object over the room and choose **Add Component → Light
   Probe Volume**. Set **Size** to cover the room; the object's transform
   places, turns and scales the box.
2. Set **Probes** along X, Y and Z: 2 to 8 each, at most 256 in all. The
   probes sit on the box's corners and are evenly spaced between them.
3. **Blend Distance** is how far outside the box its light fades out.
   **Intensity** scales the baked light.
4. In Edit mode, choose **Bake from Scene**, or **Tools → Bake All Light
   Probes**. The bake shows its progress and **Cancel**, and is one Undo
   step.

An unbaked volume lights nothing, and **Lighting** says *Not baked*. The
bake writes one file under `Assets/BakedLighting`; keep it in the project.
Build includes it. If the file is missing or damaged, the Inspector says so
and the volume lights nothing until you bake again. A probe inside solid
Static scenery is skipped, not baked black; **Lighting** counts them, and
the probes around it light that part of the box. When the scenery, a light
or the box changes, the Scene view shows *Light probes: Out of date*.

Each object takes the blend of the 8 probes around the centre of its
bounds, by its distance from each along each axis. Outside the box it fades
to single Light Probes or the sky over the blend distance. Inside a single
Light Probe's radius that probe's light wins, so you can still mark a small
spot. A large object takes one blend for its whole surface. In Beacon
Workshop the cart warms by the furnace window and dims again as it reaches
the east wall.

## Bake lighting

Static scenery can store its soft light: how much sky reaches each part of
a surface and the light that bounces once off nearby surfaces. Corners and
undersides darken, a shelf casts a soft shadow on the wall under it, and a
wall lit red tints the floor beside it.

1. Tick **Static** on the Mesh Renderer of every wall, floor and fixture
   that never moves.
2. Open **Tools** and set **Texels per Metre** under **Bake Lighting**: how
   many lightmap texels cover each metre of scenery (8 unless you change
   it, from 1 to 64). The line under it shows the bake's size in texels.
   More texels give sharper shadow edges and take longer to bake.
3. In Edit mode, choose **Tools → Bake Lighting**. The Scene view shows the
   progress and **Cancel Bake**. The result is one Undo step; Undo keeps
   the baked file, and built games ship it.

**What is baked.** Sky light and one bounce of the scene's lights and
glowing surfaces on Static Mesh Renderers with metallic and roughness
materials. On those objects it replaces the sky's and the Light Probes'
soft light. **What stays real-time.** Direct light, shadows and
reflections on everything, and all of the light on moving objects, skinned
meshes, foliage, terrain and the farther levels of a mesh with levels of
detail. The scene's even **Ambient light** colour is not baked and still
adds to everything; a scene without a sky bakes only the bounce.

**Flat faces bake per texel; round ones per vertex.** Each flat face of a
mesh (a cube's sides, a wall, a floor, a stair tread) gets its own patch of
the lightmap, so its light changes across the face. A rounded surface
whose triangles share vertices, such as a sphere or a cylinder's side,
keeps the light at its vertices and blends it across each triangle. The
Console says how many renderers baked per vertex only. A single face
longer than 2,048 texels at the setting also bakes per vertex; lower
**Texels per Metre** or split the piece.

**Size limit.** One bake holds at most 4,194,304 lightmap texels. A larger
bake is refused with its size; lower **Texels per Metre**.

Screen-space ambient occlusion still darkens the image on top of the bake.

When a Static object, its mesh or material, a light, the sky or **Texels
per Metre** changes, the Scene view shows *Baked lighting: Out of date* and
keeps drawing the old bake until you bake again. An object whose mesh now
has a different number of vertices goes back to real-time light, and the
Console says so. A bake made before lightmaps draws per vertex until you
bake again.

Bake Light Probes after lighting. A probe captures the room as it draws, so
it sees the baked light on the scenery, and moving objects then match it.
AI apps bake with `scene_lighting_bake`; its result reports
`texels_per_metre`, `lightmap_texels` and `per_vertex_renderers`. The
setting is the scene file's `lightmap_texels_per_metre`.

## Make a moving stripe with a material graph

Open **Edit Material…**, expand **Surface Shader**, and choose **Edit Graph…**.
A new graph connects **Base Color** to **Output**. Use **Add Node…** to search
for nodes. Drag a wire from a node’s output to a matching input. To connect
with the keyboard, Tab to the **Node** picker, select the receiving node and
choose a source in its input picker. Use **Disconnect** in that picker to
remove a wire. Drag a card or edit **Canvas X** and **Canvas Y** to move it.
Middle-drag pans, scrolling zooms, and **Fit Graph** frames the nodes.

To build moving stripes, use **Multiply** to scale **UV U** by 4 and **Time**
by a **Float** with value 1 and **Parameter Name** set to `speed`. Add those
results and pass the sum through **Fract**. Connect that value to **Step**
with an edge of 0.5. Connect Step to the **Weight** of **Mix**, and connect
charcoal and amber **Color** nodes to Mix’s **A** and **B**. Connect Mix
to **Output**. **Apply Graph** updates the material in one Undo step.

A **Color** node also has a **Parameter Name**. With a name, the colour
shows under **Shader Parameters** as a colour picker, and a Material
Instance can override it by that name. A graph exposes at most four Float
and Color parameters in all; each takes one slot, in the order of their
names. Clear the name to make the colour a constant again.
Escape cancels the graph draft. If Apply finds a missing or circular wire,
check the node and input named in the message.

Open [Belt Crossing](../../examples/content/belt-crossing/README.md) and run
the courier from Dispatch across the conveyors to the green receiving pad.
Under **Shader Parameters**, change the material’s `speed` from 1 to −1
to reverse the stripes. Materials can share the same graph with different
parameter values. Graphs render in Surface HDR.

### Pulse and fade

**Add Node…** groups nodes under **Sources**, **Maths**, **Noise**,
**Normals** and **Texture**.
For a glow that pulses once a second, connect **Time** to **Sine**. Sine
counts in turns, so 1 is a full cycle, and it runs from −1 to 1. Multiply
the result by a **Float** of 0.5 and add 0.5 to get 0 to 1, then use it
as the **Weight** of a **Mix** from black to a bright **Color** and
connect that to **Output** **Emission**. To fade the surface with height,
connect **World Y** (metres) to **Smoothstep** with **Edge 0** at the
height where it starts and **Edge 1** where it ends, and pass that through
**One Minus**. Swap the edges to reverse it. **Clamp** limits a value to
**Min** and **Max**, **Power** shapes a curve by its **Exponent**, and
**Divide** gives 0 where it would divide by 0. Add, Subtract, Multiply,
Divide, One Minus and Clamp work on two Floats or two Colors; their
inputs read **Float or Color** until one is connected.

For a rim light, add **Fresnel** from **Sources**. It is 0 where the
surface faces the camera and 1 where it turns edge-on. Its **Power**
input narrows the rim as it rises; left unconnected it uses the node's
**Default Power**, 5. Multiply it by a bright **Color** and connect that
to **Output** **Emission**. For a dissolve, set **Alpha Mode** to
**Mask**, connect a **Sample Texture** of a noise map's **R** to a
**Step** whose **Edge** rises with **Time**, and connect that to
**Opacity**. The **Add Node…** list scrolls when it is taller than the
window.

For a pattern without a texture, add **Gradient Noise** or **Voronoi**
from **Noise**. Gradient Noise is smooth hills and hollows from 0 to 1.
Voronoi is the distance to the nearest of points scattered one to each
cell, 0 at a point and at most 1, so it draws rounded cells. Their **U**
and **V** inputs read **Mesh UV** until connected, and **Scale** sets how
many features fit across one unit of U or V: 8 fits about eight across the
mesh. To scroll the pattern, **Add** **Time** to **UV U** and connect the
sum to **U**. Both run in **Vertex Offset**, and Node Preview shows the
values the shader draws.

To scroll a texture, add **Sample Texture**. In its settings, **Slot**
chooses the material's **Texture A** or **Texture B**. **Channel**
chooses **RGB** for a Color, or **R**, **G**, **B** or **A** for one Float.
Its **U** and **V** inputs take Float values; an input left on **Mesh UV**
reads the mesh's own coordinate. The Eastbound belt in Belt Crossing
connects the scrolled **UV U** value to **U** and **UV V** to **V**. It
uses RGB for the arrow's colour and A as the **Weight** of a **Mix** over
charcoal. After **Apply Graph**, **Shader Textures** under the graph's
parameters shows a picker and a **Linear data** tick for each slot the
graph samples. An empty slot reads white. A material with terrain layers
cannot sample a texture, because the layers use the same slots.

**Output** has eight inputs. **Color** is the base colour and must be
connected. **Emission** takes a Color of light added on top of the lit
surface; **Roughness**, **Metallic** and **Opacity** take Floats. **Normal**
takes a Color read as a normal map texel is: red tilts toward +U, green
toward the top of a texture on the surface (where V is 0) and blue is
straight out, each 0 to 1 with 0.5 for no tilt, so (0.5, 0.5, 1) leaves
the surface as it is. It tilts the normal on top of
the material's **Normal** map, using the mesh's tangents; on a mesh without
them it has no effect. **Base Color** cannot feed it. An input
left on **Material value** keeps what the material's own settings give.
Opacity fades the surface when **Alpha Mode** is **Blend** and cuts holes
below **Alpha Cutoff** when it is **Mask**, in the surface and its shadow;
on an **Opaque** material its label reads **Blend or Mask only**. Each input gets only the nodes it uses, so a node
can feed several inputs. On the Emission path, **Base Color** reads the
material's own emission. The Eastbound belt in Belt Crossing connects a
**Mix** of black and the arrow by its alpha to **Emission**, so its arrows
glow over the lit belt. Emission, Roughness and Metallic have no effect on
an **Unlit** material. **Vertex Offset** takes a Color read as X, Y and Z:
the metres each vertex moves in world space, each held within 1 m, with
its shadow. Its nodes run for each vertex, so **Base Color**, **Sample
Texture**, **Fresnel** and **Normal From Height** cannot feed it; **Apply
Graph** names the node. **Coat** takes a Float, the strength of a
[clear coat](#add-a-clear-coat) from 0 to 1; its roughness is the
material's **Coat Roughness**.

### Ripples and bumps

**Normal From Height**, under **Normals**, lights a flat surface as if it
had ripples, dents or bumps, without changing its shape, outline or
shadow. Connect a Float to its **Height** and the node to **Output**
**Normal**. It reads Height again a small step along +U and along +V and
tilts the normal by how quickly Height rises, away from the rise.
**Strength** scales the tilt; while it is unconnected the node uses
**Default Strength**, 1. A negative Strength turns bumps into dents. A
Height that reads **UV U**, **UV V** or a node on **Mesh UV** rises per
unit of UV, and one that reads **World X**, **Y** or **Z** rises per
metre along the surface. **Time**, **Fresnel** and fixed values are read
once, so they move the height without tilting it.

For ripples on water, **Multiply** **Time** by a slow speed, **Add**
**World X**, and connect the sum to the **U** of a **Gradient Noise** with
**World Z** on its **V**. Use the noise as the Height with **Scale** 7
and a Strength of about 0.08. For cobbles, pass a **Voronoi** through
**Smoothstep** and **One Minus** so that each cell is a raised stone, and
use the same Smoothstep as the **Weight** of a **Mix** from a stone colour
to a mortar colour. A high Strength on a steep slope tilts the normal away
from the light and shows dark spots; lower the Strength or the Scale. The
puddle and the cobbled patch in Belt Crossing are built this way.

Normal From Height cannot be used in **Vertex Offset**, and its Height
cannot use another Normal From Height; **Apply Graph** names the node.
The mesh needs tangents, as for **Output** **Normal**.

### Use shared values and switches

**Shared Value**, under **Sources**, reads a
[Shader Value](#values-every-material-can-read) of the project. Pick it in
**Shader Value**: a Number gives a Float, a Color or Vector 3 a Color. The
graph does not read a Vector 2 or Vector 4.

**Switch**, under **Maths**, gives its **On** or its **Off** input. Both
take two Floats or two Colors. **Switch Name** is the tick each material
shows under **Shader Switches** and **On by Default** is what a material
that does not set it uses. Nodes with the same name are one switch, and a
graph has up to four. What only one side reads is left out of the compiled
shader when the switch is on the other side; see
[Turn parts of a shader on and off per material](#turn-parts-of-a-shader-on-and-off-per-material).
Both nodes work in **Vertex Offset** and inside a Material Function.

### See a node's output

Select a node and **Node Preview**, under the material preview, shows its
value as a 64-pixel square with its **Min** and **Max** under it. It works
while the rest of the graph is unfinished: only the selected node and the
nodes feeding it must be connected. The square stands for UV 0 to 1, with
V 0 at the top so a texture reads upright as it does on the surface, and
for a 1 metre square of world position facing +Z, with X from −0.5 to 0.5
left to right and Y from 0.5 to −0.5 top to bottom. **Fresnel** sees a
sphere filling the square. **Base Color** reads the material's **Tint**,
and an exposed Float reads its **Shader Parameters** value. A Float shows
in grey and a Color in RGB. Values below 0 or above 1 clip in the image;
**Min** and **Max** give the real numbers, one per channel for a Color.
Time is 0 unless **Animate Materials** is on, and then a node that uses
**Time** moves with it. If a node feeding it is missing an input, Node
Preview names that node and input. **Output** has no value of its own, an
empty texture slot reads white, and a texture still loading reads white
until it arrives. Each change is computed once, off the editor's main
thread.

**Clear Graph** removes the shader effect. To switch to hand-written source,
use **Replace with WGSL** and **Compile and Apply**. Applying a graph to a
material with WGSL replaces that source. Scene Undo restores the previous
mode.

For MCP, discover `scene_material_set` with `rot_tools` **describe** and
read authored graphs with `material_inspect`. Large graphs use
`graph_material_id` with `offset` and `limit` to page nodes. Add
`graph_node_id` to get that node's `node_range`: its type, `min` and `max`
per channel over the Node Preview square at time 0, whether it uses time,
and any texture slot notes, or an `error` naming the node and input that
stop it. Compare the scene session and revision across pages before making
a guarded edit.

### Reuse nodes with a function

A Material Function file holds a group of nodes with named inputs and one
output, so several materials can use the same chain. In **Assets**, choose
**Create → Material Function…**, or right-click a folder and choose
**Material Function…**. Name it; the file is `<name>.matfn.json`.

In a material graph, **Add Node…** lists the project's functions under
**Functions**. The card takes the file's name and has one input per named
input; connect them like any other input. Select the card and choose
**Edit Function…** to open the file in the same canvas. Under **Inputs**,
add, rename and remove inputs and set each to Float or Color. **Add
Node…** offers a **Function Input** node for each one; it reads what the
material connects. Set **Output Type**, and **Output Source** to the node
the function returns. Node Preview reads each input as 0 here. A function
cannot hold **Output** or a Float or Color with a **Parameter Name**.

A function can place another function file, up to three levels deep
counting the one a material places. A file cannot reach itself; the
message names each file on the way round. The 128-node and 8 KiB limits
count every level, and a refusal names the function that adds the most.
Editing an inner function updates the materials that reach it through
other functions.

**Apply Function** writes the file and updates every material in the
scene that uses it, in one Undo step. **Cancel** returns to the material
without writing. Apply stops when the file changed on disk after it was
opened, when a material connects an input you renamed or removed (the
message names the material), or when a material would no longer compile.
Undo restores the file and the materials.

In Belt Crossing, the crates' **Stripe Mask** function places **Belt
Scroll** and steps its phase into bands. Their graph, `Crate Paint`, names
its **Color** `paint`; the `Red Crate` and `Teal Crate` instances set it.

Each Function node keeps a copy of the file, so the material renders,
plays and builds without the project. When a scene opens, a copy that
differs from the file takes the file's version. If the file is missing,
the material keeps its copy and the Console shows one warning that names
the materials. An error inside a function names the Function node and its
input, and the 128-node limit counts the function's nodes.

In Belt Crossing, both belts use `Assets/Belt Scroll.matfn.json`: the
scrolling phase, with a **Speed** input that each belt connects to its own
`speed` parameter. Select the **Belt Scroll** card in either belt's graph,
choose **Edit Function…**, and change the **Float** of 4 to 6. After
**Apply Function**, the westbound belt shows six stripes and the eastbound
belt six arrows. **Find Uses** on the file lists the scene.

For MCP, discover `project_material_function_inspect`,
`project_material_function_create` and `project_material_function_edit`
with `rot_tools`. Edit takes `expected_digest` from inspect and is one
Undo step. In `scene_material_set`, a `function` node names the file's ID
and maps each input name to a node; the editor fills in its copy.

## Give a material its own shader

A material can carry a small WGSL function that computes its base color:
stripes, checks, gradients or a grid in world space.

1. Select the object, choose **Edit Material…** and open **Surface
   Shader**. The source starts as a function that changes nothing.
2. Edit the function. It receives `base`, the texture color times the
   tint; `uv`; and `world`, the position in the scene. It returns the new
   base color, which is then lit like any other material.
3. Choose **Compile and Apply** or press Ctrl+Enter in the source field.
   A compiler error is shown under the field and the material keeps its
   last applied function. **Clear** removes it.
4. To make the surface glow, add a second function named `emission` with
   the same arguments. Its `base` is the material's own emission and its
   result is the light given off; values above 1 bloom. A source may have
   `surface`, `emission` or both. Unlit materials ignore emission.
5. To vary how rough or how metallic the surface is, add functions named
   `roughness` and `metallic`. Each takes `base: f32`, the material's own
   value, with `uv` and `world`, and returns a number. They apply to the
   PBR surface; Unlit and Legacy Diffuse materials ignore them.
6. To change which way the surface seems to face, add a function named
   `normal` with the arguments of `surface`. Its `base` is the shading
   normal in world space, after the normal map; return the normal to light
   with, of any length. It makes ripples, grooves and bumps without a
   texture, and Unlit materials ignore it. `tangent_to_world(base, v)`
   turns `v`, a tangent-space vector such as a decoded normal map texel
   (x toward +U, y toward the top of the texture, z out), into world
   space around `base` with the
   mesh's tangent, as the Normal map is applied; on a mesh without
   tangents it returns `base`. `surface_point(world, offset)` returns the
   point `offset` metres along the surface from `world`, x toward +U and
   y toward +V, to read a height there and compare; without tangents, and
   in shadows, it returns `world`. The
   [ripples sample](../../examples/content/material-shader/ripples.wgsl)
   is ready to paste.
7. To move or bend the material's picture, call `base_texture(uv)` with
   a UV of your own. It returns the Base Color texture there as a
   `vec4<f32>`, before the tint; a material without a texture reads
   white. The [flow sample](../../examples/content/material-shader/flow.wgsl)
   makes a texture flow like water. The other maps read the same way:
   `roughness_texture`, `metallic_texture`, `emissive_texture` and
   `occlusion_texture` return a `vec4<f32>` (single-channel maps in `.r`),
   white when the slot is empty. `normal_texture(uv)` returns the decoded
   tangent-space normal as a `vec3<f32>`, before **Normal Scale**, and
   `vec3(0, 0, 1)` without a map.
8. To make the surface move, add a fourth argument, `time: f32`. It is the
   seconds of Play, the same clock scripts read with `host.time()`: it
   pauses with **Pause** and is 0 while you edit. To see the motion without
   pressing **Play**, tick **Animate Materials** in the Scene view's
   **View Presets** menu. It is off again the next time you open the
   editor.
9. To reuse one shader with different values, add arguments after
   `world` (and `time`): `fn surface(base: vec3<f32>, uv: vec2<f32>,
   world: vec3<f32>, stripe: vec3<f32>, bands: f32)`. Each is a named
   parameter of type `f32`, `vec2<f32>`, `vec3<f32>` or `vec4<f32>`, up to
   four per shader; a name used in two functions has one type. After
   **Compile and Apply**, **Shader Parameters** under the source shows a
   row for each: a colour picker for `vec3<f32>`, numbers for the others.
   Changing a value does not recompile. A parameter without a value is 0,
   and a value the shader no longer declares is kept.
10. To read a texture of the shader's own, such as a noise map, a mask or
    a flow map, call `texture_a(uv)` or `texture_b(uv)`. Each returns a
    `vec4<f32>`. After **Compile and Apply**, **Shader Textures** shows a
    **Texture A** or **Texture B** row for each one the shader calls,
    with a texture picker and a **Linear data** tick. Tick it for data:
    the picker then lists textures imported as Linear Data, which are read
    as stored, without the sRGB curve. On Linux, select an image in
    **Assets** and choose **Import as Linear Data**. Leave the
    tick off for colour images. An empty slot reads white. A material with
    **Terrain Layers** cannot also have shader textures; they share the
    same slots.
11. To fade a see-through material, add a function named `alpha`. It takes
    `base: f32`, the material's Opacity times the Base Color texture's
    alpha, with `uv` and `world`, and returns the coverage, 0 to 1. With
    **Alpha Mode** **Blend** it fades the surface. With **Mask** it cuts
    holes: where it returns less than **Alpha Cutoff** nothing is drawn,
    and the hole casts no shadow. **Opaque** ignores it.
12. To shade by what lies behind the surface, call `scene_depth(world)`.
    It returns the metres from that point to the opaque surface behind it
    along the view ray, and 1,000 where there is none, such as over the
    sky. Only Blend materials see the scene; others read 1,000. Water uses
    it to darken with depth and to fade its edge at the shore.
13. To light another point than the one drawn, add a function named
    `position` with the arguments of `surface`. It returns the world point
    to light; the other functions receive it as `world`. A Blend material
    with one draws its mesh's back faces with no depth test, so each pixel
    inside the mesh's outline shades once. `scene_position(world, offset)`
    returns the opaque surface seen through the pixel `offset` whole pixels
    from `world` (+x right, +y down), `object_position(world)` turns a
    world point into the mesh's own space, and `texture_a_grad(uv, dx, dy)`
    reads `texture_a` with the UV's change per pixel given;
    `texture_b_grad(uv, dx, dy)` does the same for `texture_b`. Decals are
    built this way.
14. To shade by the angle you see a surface from, call
    `view_direction(world)`. It returns the unit vector from that point
    to the camera. With an orthographic camera every point gets the same
    one, the view's backward axis. `fresnel(world, power)` returns 0 where
    the surface faces the camera and rises to 1 where it turns edge-on.
    It uses the shading normal after the Normal map and your `normal`
    function. A higher `power` makes the rim thinner; a power of 0 or
    below counts as 0.001, which lights almost the whole surface. Both
    work in every function and in the Scene view, Game view, every camera
    and render textures. In `normal`, `fresnel` uses the normal before
    that function, and in `position` the mesh's own normal.
15. For a rim light, add the rim to the emission: `return base + rim *
    fresnel(world, 3.0);` with a `rim: vec3<f32>` parameter. The
    [rim sample](../../examples/content/material-shader/rim.wgsl) is ready
    to paste.
16. To move the vertices of what the material is drawn on, for a flag
    that sways, a plant that bends or a surface that swells, add a function
    named `vertex_offset` with the arguments of `surface`. Its `base` is the
    vertex in the mesh's own space and `world` is its place in the scene
    before it moves; it returns how far to move it, in metres in world
    space. Each axis is held within 1 m either way. It may read `time` and
    the shader's parameters and call the noise below but no other engine
    function, because it runs for each vertex rather than each pixel. The
    moved shape casts the moved shadow. The selection outline, click picking and colliders keep the
    rest shape, and lighting uses the rest normal. The
    [sway sample](../../examples/content/material-shader/sway.wgsl) is
    ready to paste.
17. For noise without a texture, call `gradient_noise(p)` or
    `cell_noise(p)` with a `vec2<f32>` point, such as `uv * 8.0` or
    `world.xz`. Each returns an `f32` from 0 to 1 with features about one
    unit across, so multiply the point to make them smaller.
    `gradient_noise` is smooth hills and hollows, 0.5 at every whole-number
    point. `cell_noise` is the distance to the nearest of points scattered
    one to each unit square, at most 1: dark spots in rounded cells, like
    cobbles or cells. Both give the same value for the same point every
    frame, and hold a point more than a million units out at that
    distance. Every function may call them, `vertex_offset` too.
18. To put a [clear coat](#add-a-clear-coat) on part of a surface, add a
    function named `clear_coat`. It takes `base: f32`, the material's
    **Coat** times its Coat Map, with `uv` and `world`, and returns the
    coat's strength there, 0 to 1. Declaring it gives the material a coat
    even where **Coat** is 0.

### Turn parts of a shader on and off per material

One shader can serve mossy and clean rock, and clean rock does not pay for
the moss. Declare a **switch** at the top of the source and test it:

```wgsl
override moss: bool = true;

fn surface(base: vec3<f32>, uv: vec2<f32>, world: vec3<f32>) -> vec3<f32> {
    if moss {
        return mix(base, vec3<f32>(0.1, 0.3, 0.05), texture_a(uv).r);
    }
    return base;
}
```

After **Compile and Apply**, **Shader Switches** shows a tick for each
one. A material stores only the ticks that differ from the shader's
defaults. A shader declares up to four switches; a name follows the same
rules as a Shader Value's. Test one in an `if`, with `!`, `&&` and `||`, or
in `select`. The side that is off is left out of the compiled shader, with
the textures and helpers only it uses.

Materials with the same shader and the same ticks share their compiled
shader, and only the combinations in use are compiled, in the editor and in
a build. After a tick changes, the shader compiles in the background;
until it is ready the object keeps the look it had. A Material Instance
overrides a switch like any other row. A switch cannot change during Play:
a script that wants the other look calls `set_material` with a material
that has it. If an edited shader loses a switch, the materials that set it
keep the setting, say so under **Shader Switches**, and draw without it.

For MCP, `shader_switches` in `scene_material_set` holds the settings and
`material_inspect` lists `shader_switches_declared`. An older editor
refuses a material file that has `shader_switches`.

In a shadow the light takes the camera's place: `view_direction` points
to the light and `fresnel` uses the mesh's normal. A Mask `alpha` that
uses neither cuts the same holes in the shadow as on screen. One that
uses them cuts its shadow as the light sees it, so those holes can
differ from the ones the camera sees.

A function is ordinary WGSL within these rules:

- `let`, and a `var` of `f32`, `bool` or one of their vectors that is
  assigned again, with `=`, `+=` and the other compound assignments, or
  one component at a time (`c.x = 0.5;`).
- `if`, `else if` and `else`. A `return` may come early, but every path
  must return a value.
- A `for` loop that counts an integer it declares, from a constant to a
  constant by a constant step: `for (var i = 0; i < 8; i++)`. It runs at
  most 64 turns, loops nest at most two deep, and `break` and `continue`
  work. Only the loop's own step may change the count; use `f32(i)` to
  compute with it. `while`, `loop` and `switch` are refused.
- Up to eight helper functions of your own beside the hooks, such as
  `fn band(x: f32, width: f32) -> f32`. They take and return `f32`,
  `bool` or vectors of them, may call each other and the functions above,
  and must be called from a hook. A helper cannot call itself, directly
  or through another helper, and cannot take a hook's name.
- One budget covers the whole source: each operation counts once for
  every loop turn around it, through helper calls, up to 4,096 for a
  pixel. A source past it is refused with its figure and the limit. A
  loop of 64 turns around a few lines of arithmetic fits; two nested
  loops of 64 turns do not.
- Source is limited to 8 KiB and 1,024 expressions a function. Functions
  call the functions above and their helpers, and nothing else;
  `vertex_offset`, and any helper it calls, call only the noise.

The editor shows a refusal under the source field with its line and
column. The material shader shows with the **Surface HDR** display; Legacy SDR draws
the plain material. A new function compiles in the background: for a
moment the material shows without it, then switches.

Open the [material shader sample](../../examples/content/material-shader/crates.scene.json)
for a crate whose stripes scroll and glow in Play beside a plain one. Its source is also in
[stripes.wgsl](../../examples/content/material-shader/stripes.wgsl).
Behind them, two crates share
[painted-stripes.wgsl](../../examples/content/material-shader/painted-stripes.wgsl)
with red and blue stripe colours and different band counts. The crate in
front burns through by a noise texture with
[dissolve.wgsl](../../examples/content/material-shader/dissolve.wgsl).
Its Alpha Mode is Mask and its `alpha` function returns 0 where the
noise is below the burn level, so those parts are holes, in the crate
and in its shadow on the floor. Stopped, `amount` sets how far it has
burnt; in Play it burns and heals over time. The dark ball on the left
glows blue at its edges with
[rim.wgsl](../../examples/content/material-shader/rim.wgsl): raise its
`sharpness` for a thinner rim. The flag on its pole at the back sways
in Play with [sway.wgsl](../../examples/content/material-shader/sway.wgsl),
and its shadow on the floor sways with it. The crate on the right shows
rust through worn paint with
[worn-paint.wgsl](../../examples/content/material-shader/worn-paint.wgsl):
a helper sums four layers of noise in a `for` loop, and an `if` picks
rust or paint by the result. Raise its `wear` for more rust.

The two rocks in front share
[rock.wgsl](../../examples/content/material-shader/rock.wgsl). **Clean
Rock Paint** has the `moss` tick off under **Shader Switches**, so its
shader has no moss in it. Both read `shared.wetness`: press **Play** and
the **Rain** object's script sets it once a tick, and both rocks darken and
shine together. Its default is in **Edit › Project Settings… › Shader
Values**.

## Values every material can read

A **Shader Value** is a named value of the whole project that any material
shader reads. Set `wetness` once and every ground, wall and crate that reads
it darkens together.

1. Choose **Edit › Project Settings… › Shader Values** and press **Add
   Shader Value**. Give it a name, a type (Number, Vector 2 to 4, or Color)
   and a default. A project has up to eight. A name has letters, digits and
   `_`, does not start with a digit, and is not a word WGSL or the engine
   uses, such as `var` or `uv`.
2. In a material's **Surface WGSL Source**, read it as `shared.` and its
   name: `return base * (1.0 - 0.6 * shared.wetness);`. A Number is an
   `f32`, a Vector a `vec2<f32>` to `vec4<f32>` and a Color a `vec3<f32>`
   of linear red, green and blue. Every function and helper may read one,
   `vertex_offset` too; none may assign to it. A name the project does not
   have is refused with its line and column.
3. In a script, call `host.shader.set("wetness", 0.8)`. Every material that
   reads it changes in the next frame, on screen, in shadows and in every
   camera and render texture. See
   [Shader Values](../LUA-API.md#shader-values).

While you edit, every view shows the defaults, and baked probes keep them.
In Play a value holds until a script sets it again, through scene loads
too. It is back at its default when Play starts or stops. Saves do not
store it, and in a network session each game has its own. A Timeline
cannot key one yet.

Renaming or removing a value does not change your materials. One that still
reads the old name draws without its shader until you correct it, and a
build stops and names it. The values are in `.rot-project.json` only when
there are some; an editor from before them refuses to open those settings.

## Add water

**Object → 3D Object → Water** adds a 20 by 20 water surface whose waves
rise and fall, lit by the sun, reflecting the sky and see-through.

1. Move the object to the water level, for example into a hollow in your
   terrain. The surface lies in the object's XZ plane; ground above it
   hides it, so the shore is wherever the ground rises through it.
2. In the **Water** component, **Size X** and **Size Z** set the extent.
   **Color** is the colour of shallow water and **Deep Color** the colour
   where the ground is far below. **Clarity** is how many metres deep the
   water must be to reach Deep Color; troughs lean toward it. **Shore
   Fade** is how many metres of depth the edge takes to fade in where it
   meets the ground; 0 gives a hard edge. **Opacity** sets how much of the
   ground below shows; **Smoothness** how sharp the sun's glint and the
   sky's reflection are.
3. **Wave Height**, **Wave Length**, **Wave Speed** and **Direction** shape
   three waves that cross at angles. The surface itself rises and falls
   with them, so the shoreline and anything standing in the water show
   the swell. Wave Height 0 is calm, flat water.
4. The waves move with the seconds of Play. To see them move in the Scene
   view, tick **Animate Materials** in the view's **View Presets** menu.
   They show with the **Surface HDR** display; Legacy SDR draws flat water.
5. **Foam** is how many metres of depth the pale foam line covers where
   the water meets the ground and around anything standing in it; its
   edge shimmers with the waves. **Whitecaps** foams the top of the
   tallest waves: 0 is none, 0.3 caps the highest crests, 1 the whole
   rise. Both take **Foam Color**. Water you add in the editor starts at
   Foam 0.15; 0 turns the line off.
6. **Buoyancy** floats Dynamic Rigid Bodies whose centre is over the
   surface, with no script: drop a crate in and it bobs on the waves. At
   1 any body floats half submerged, whatever its Mass; higher values
   float it higher, and below 0.5 it sinks slowly. A body floats on nine
   points spread over its colliders, so a raft or a plank tilts with the
   waves under it, and one that is tipped rights itself; one that lands
   upside down floats that way. **Drag** slows the speed and spin of
   bodies in the water so they settle. Water you add in the editor starts
   at Buoyancy 1; 0 turns floating off, and raising it during Play lifts
   bodies at once. The terrain sample's crate and raft float this way.
7. To move an object on the waves yourself, give it a script that sets
   its height from `Water:height_at(x, z)` each tick; it follows the same
   waves the surface draws. The
   [buoy](../../examples/content/terrain/Assets/buoy.lua) in the terrain
   sample's pond does this.

The surface is a grid with four cells across its shortest wave, at most
128 by 128 cells whatever its size, so on a very large surface the
shortest waves show only in its shading. Objects do not part it, and it
does not reflect other objects. Buoyancy treats each body as the box
around its colliders: a ball floats like a cube of its size.

### See under water

With **Underwater** on, a camera that goes below the waves sees the view
fade into the water with distance. A thin line crosses the view where the
waves cut it, and the surface shows from below. Coming up, the view is clear
at once. No script is needed. Water you add in the editor starts with it on;
water from before, and water an AI app adds without asking for it, has it
off.

1. **Depth**, under the sizes, is how many metres of water lie below the
   surface. A camera lower than that, or outside **Size X** and **Size Z**,
   is not under water. The object's scale stretches Depth as it does the
   sizes. Buoyancy does not read it.
2. **Fog Color** is what the view fades to. Like the scene's fog it is not
   lit, so pick a darker one for a night scene.
3. **Visibility** is how many metres of water leave 5% of the view.
4. **Distortion** is how much the view bends below the line and wavers. 0 is
   still.

A script asks the same question with `Water:contains(x, y, z)`, for example
to slow a swimmer, whether Underwater is on or not. The
[dive sample](../../examples/content/dive/README.md) moves a camera under and
back up.

- Each view decides by its own near plane, so in split screen one player can
  be under while the other is not. Render textures and the Scene view draw it
  too. Orthographic cameras, **Legacy SDR** and baked reflections and light
  probes do not. A camera that hides the water's layer sees none of it.
- Where several waters hold the camera, the one with the highest surface
  there counts. A view looks through at most three waters in a row, of the
  eight nearest.
- The scene's **Fog** stops where the water begins: the part of the view in
  water has only the water's fog, and no [light shafts](#light-shafts-in-fog).
- Glass, particles, sprites, world UI and the surface seen from below write
  no depth, so they fade by whatever is behind them. A near bubble in front of
  a far wall fades as much as the wall does.
- The surface from below is clear overhead and takes **Color** toward the
  horizon. Its foam shows from both sides.
- The line lies where the drawn surface ends. That surface is the grid's
  flat triangles, a little off the waves a script reads, and further off on a
  very large water.
- A scene with any of these settings, or a Depth other than 10, does not open
  in an editor from before them.

## Project a decal

**Object → 3D Object → Decal** adds a decal: a texture projected onto
whatever opaque surfaces lie inside its box, such as a painted arrow on
uneven ground or a scorch mark across a floor and the crate standing on
it. It needs no geometry of its own.

1. In the **Decal** component pick a **Texture**, a Base Color texture.
   Its transparent parts leave the surface as it was. The top of the
   texture faces the object's −Z.
2. **Size X**, **Size Y** and **Size Z** set the box, centred on the
   object. The texture is projected down the object's −Y onto its XZ
   plane: rotate the object to project another way. A selected decal
   shows its box and an arrow along the projection in the Scene view.
   Click where the decal shows on a surface to select it; where decals
   overlap, the click takes the one on top. A click where its texture is
   clear, or where its box shows nothing, selects what is under the
   pointer. Its icon in the Scene view selects it too, also over empty
   space.
3. **Color** tints the texture; its alpha fades the whole decal. **Fade**
   is the share of the box depth over which the decal fades out at its
   far side, and how gently it fades on surfaces turned away from the
   projection; a wall parallel to it shows nothing.
4. Where decals overlap, the higher **Sorting Order** draws on top.
5. **Normal Map** makes the surface under the decal look dented, such as
   a crack, a tyre track or a bullet hole. Pick a normal map imported as
   **Linear data**; the Inspector says so when the picked texture is
   another kind. It is projected as the Texture is, its top toward −Z.
   **Normal Strength** sets how far it bends the surface; 0 is flat. The
   bend fades with the decal's alpha.
6. **Roughness** sets how glossy the decal is lit: low for a wet patch
   that catches the light, high (0.9, the default) for matte paint or a
   scorch mark. **Metallic** lights it as metal.

A decal is lit and shadowed at the surface under it. A decal paints its
own colour over the surface: it cannot read the surface's colour,
roughness or normal map, so a puddle is a dark, glossy decal rather than
the floor made wet. Without a Texture it paints its **Color** alone, so
a normal-map-only dent shows in the Color you give it. It shows with the
**Surface HDR** display; Legacy SDR draws no decals. It does not show on
blended surfaces such as water. Open the
[decals sample](../../examples/content/decals/decals.scene.json) for
arrows up a ramp and a scorch mark across a crate, and its
[crack and puddle](../../examples/content/decals/crack-and-puddle.scene.json)
scene for a dented crack and a wet patch.

## Make variants of a material

A material instance takes everything from a parent material and changes
only what you choose, like an Unreal Material Instance or a Unity Material
Variant. Select a material in **Assets**, then choose **Assets → Create →
Material Instance…** and name it. The new file sits beside its parent.

Double-click the instance to edit it. **Parent** names the material it
comes from; **Open Parent** edits that one. Each row is either inherited,
dimmed and showing the parent's value, or overridden. Choose **Override**
to change a row and **Revert** to take the parent's value again. The
instance can override the tint, opacity, emission, metallic, roughness,
normal and occlusion strength, height, coat, tiling, offset, any of the
maps, and the shader's parameters. The shader or graph, the alpha mode and the shader's
texture slots always come from the parent.

When you edit the parent, every instance in the open scene follows in the
same Undo step and keeps the values it overrides. An instance may itself
be the parent of another, up to four levels. If its parent goes missing
or breaks, the instance stays in **Assets** marked broken with the reason,
and the scene keeps drawing its last copy. Open it with **Edit Material…**
to choose another parent from the **Parent** list, which keeps its
overrides, or delete it.

Open the
[material instances sample](../../examples/content/material-instances/instances.scene.json)
for one painted-metal parent in red, blue and worn variants.

## Preview a material

**Edit Material…** shows the material on a sphere at the top of the
editor, lit by a fixed sun. Choose **Sphere**, **Cube** or **Plane** under
it. The preview changes as you edit any field, and in the graph editor it
sits above the node settings. Shader and graph materials move in the
preview only while **Animate Materials** is ticked in the Scene view's
**View Presets** menu.

## Change a material from a script

A script can give one object another material, like Unity's
`Renderer.material` or Unreal's **Set Material**. Declare an `"asset"`
property, pick the material for it in the Inspector, and call
`set_material`. The scene keeps a copy of every material a script property
names, so the swap also works in a built game:

```lua
return {
    properties = { damaged = "asset" },
    on_update = function(_, props, _, host)
        if host.key_pressed("Space") then
            host.self:component("MeshRenderer"):set_material(props.damaged)
        end
    end,
}
```

`set_material_value` changes the colour, glow, metallic, roughness,
tiling, offset or a shader parameter of one object only, like a Unity
`MaterialPropertyBlock` or an Unreal Dynamic Material Instance: other
objects with the same material keep it. `reset_material_values()` goes
back to the material. The sample above has a crate that flashes this way
and one that swaps between two materials. Both return to the saved
material when Play ends. [Lua API](../LUA-API.md#meshrenderer)

## Make a surface glow

Open **Edit Material…** and pick an **Emission Color**. The surface adds
that color on top of its lighting. Raise **Emission Intensity** above 1 to
make it brighter than white. Enable Surface HDR and **Bloom** in **Scene
Display** to see the glow spread around a lamp, a screen or a sign. The
Legacy display stops at white. AI apps set the same value as
`emission_intensity`.

## Give a surface depth with a height map

A height map makes the mortar of a brick wall look sunk as you walk past.
The mesh stays flat; what its maps show moves with the view, as with
Unity's Height Map or an Unreal parallax occlusion material.

1. Import a grey picture of the height with **Import as Linear Data**.
   White is the surface and black is the deepest point. Only its red
   channel is read. A baked picture whose mortar is white has to be
   inverted first.
2. Open **Edit Material…** and pick it under **Height Map**. **Height** is
   how deep black is, in metres, whatever the object's scale and
   **Tiling**. New materials use 0.05; bricks look right between 0.01 and
   0.03.
3. Look along the wall in **Scene** or **Game**.

Every map of the material moves together, and so does what a shader or a
graph draws from the UV. Mirrored UVs, uneven scale, skinned meshes and
meshes without tangents work.

What a height map does not do:

- The outline of the mesh stays straight, and at an edge the picture
  carries on past the end of the texture: it repeats, or with **Wrap** on
  **Clamp** it smears. Keep Height small next to the size of the object.
- Shadows, depth, collisions and picking use the flat mesh. The bumps do
  not shade each other; add a **Normal Map** made from the same picture.
  In a **Mask** material the holes move with the view, and their shadow
  does not.
- Seen from less than about 12 degrees it flattens instead of smearing.
- It is worked out in up to 48 steps, more at a slant, and dropped where
  it would move less than half a pixel, so far surfaces cost little.
- A material with **Terrain Layers** cannot have one; they share the same
  texture slots, and the editor says so. Sprites, tilemaps, decals and
  Legacy SDR do not show it.
- A shader or graph that draws from the world position is not moved.

## Add a clear coat

Car paint, varnished wood and lacquer have a clear layer over their
colour, with a sharp shine of its own.

1. Open **Edit Material…**. With **Shading** on **PBR (Standard)**, raise
   **Coat** to 1. Metallic paint works too: raise **Metallic**.
2. **Coat Roughness** sets how soft the coat's shine is; it is drawn as at
   least 0.08. The material's own **Roughness** keeps shading what lies
   under it.
3. For wear, pick a **Coat Map** or a **Coat Rough Map**, both imported
   as Linear Data. Red multiplies Coat and green multiplies Coat
   Roughness, so one picture can hold both.

The coat shines under every light, the sky and Reflection Probes, and the
colour under it gets a little darker, by what the coat reflects. The coat
keeps the mesh's own smooth normal, so a **Normal Map** shows under it and
does not bend it. It has no colour of its own and does not tint or bend
what is below. **Unlit** and older Legacy materials have no coat, and
Legacy SDR does not show it. The coat's maps share the slots of **Shader
Textures**, and Coat shares those of **Terrain Layers**; use one or the
other. The editor says so in place of the rows.

An AI app sets `height_texture`, `height`, `coat`, `coat_roughness`,
`coat_texture` and `coat_roughness_texture` with `scene_material_set`, and
a script changes `height`, `coat` and `coat_roughness` with
`set_material_value`.

A material that uses neither is saved and drawn exactly as before. An
older Rot refuses to open a file that uses one of them, so update every
copy of the editor before you share such a material.

Open the [surface layers sample](../../examples/content/surface-layers/layers.scene.json)
for a brick wall with and without its height map, and a car body and a
table top with and without a coat.

## Keep a material independent of lighting

Open **Edit Material…** for a material on a **Mesh Renderer** and set
**Shading** to **Unlit**. The surface uses its base color map and tints
without lighting, received shadows or emission. Alpha still controls
masking or blending. With Surface HDR, the scene's fog and post-processing
still affect the result. This material setting carries into Game and builds.
The **Unlit** option in the Scene viewport is a separate diagnostic for
inspecting the whole view.

Open the [Unlit comparison sample](../../examples/content/unlit-materials/compare.scene.json)
as a project. In **Game**, compare the two cubes. Select **Sun** in the
Hierarchy and set its **Intensity** to zero. The left cube darkens and the
right cube keeps its color.

## Inspect the result

1. In **Scene**, open the shading dropdown, which reads **Lit** by
   default. Choose **Unlit** to inspect surfaces independent of the lights.
2. Use **Clusters** to inspect where local lights overlap in Surface HDR.
   Use **Cascades** to inspect the distance bands of directional shadows.
3. Choose **Lit** when you are ready to return to the rendered view.

A sky or light change is easier to judge when the scene contains both a
raised object and ground beneath it, so you can see the highlight and
shadow together.

## Choose distant meshes

Open **Level of Detail** in a **Mesh Renderer** and choose **Add LOD**.
Pick the alternate **Geometry** and set **Screen Height** as a percentage
of the view. An object that comes into view below that height draws the
alternate; one exactly at it keeps the more detailed mesh. While the
object stays in view the mesh changes only once it is a tenth past the
height, 18% or 22% for a height of 20%, so it does not flicker at the
edge. A camera cut, a jump and another quality level take the mesh for
the height at once. Give each additional level a lower percentage than
the one before it.
Scene, Game and builds choose a level for each view. The renderer uses a
nearby available level if an alternate is missing. Colliders keep using
the original geometry. Renderers with an enabled **Skin** also keep the
base geometry at every distance. A model can make its own lower-detail
meshes: see [Generate LODs for a model](assets.md#generate-lods-for-a-model).

### Fade between levels

Tick **Cross-Fade** in **Level of Detail** to fade from one mesh to the
next over 0.3 seconds of game time instead of changing at once. While it
fades the object draws both meshes, each with its own share of the
pixels in a fine dot pattern, so it stays solid and needs no sorting.
**TAA** smooths the pattern into an even mix; without it the dots are
visible up close for that third of a second.

- It fades in Play and in builds. The Scene view, a stopped Game view,
  previews and captures change at once.
- A paused game holds the fade where it is.
- An object that comes into view, a camera cut, a jump and another
  quality level show the right mesh at once.
- Materials with **Alpha Mode** set to **Transparent (Blend)** change at
  once, as do the shading views other than **Lit** and scenes with their
  own scene shader. Foliage has no levels to fade between.
- The object's shadow changes at once, to the shape of the new mesh.
- An object draws twice while it fades. Leave the setting off where the
  change is too small to notice.

## Compare occlusion culling

In the built-in **Lit** view, large opaque objects hide meshes behind
them. There is nothing to set up: a cube, or any other mesh of up to 256
triangles, such as an imported wall, floor or roof piece, can hide what
is behind it while it covers enough of the view. Each frame the eight
largest are used. A mesh with a cutout or blended material, a skinned
mesh and a material that moves vertices never hide anything, and only
the faces a mesh draws count: a one-sided wall seen from behind hides
nothing. A mesh with more than 256 triangles in the level of detail it
is drawn with does not hide things while that level is drawn.

The renderer checks the current view and keeps drawing geometry when
coverage is uncertain. Separate pieces hide less along the joins
between them than one mesh would. In dense views, meshes with more
geometry take priority in these tests. Picking and shadow casting still
use the scene geometry. To compare a view with culling disabled, launch
the editor or player with `ROT_DISABLE_OCCLUSION=1`.

Next, [write a script](scripting.md).
