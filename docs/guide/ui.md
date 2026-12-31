# Build game UI

Game UI is drawn over the game from a **Canvas**: text, images, buttons,
sliders, toggles and input fields, placed with **Rect Transform** and
**Layout Group**.

## Look at the Arrange HUD sample

1. Open `arrange-hud.scene.json` from the
   [Arrange HUD sample](../../examples/content/canvas-design/README.md).
2. Select **Status Card** in the **Hierarchy**. Its **Rect Transform**
   shows the **Anchor Preset** and its position and size, and its **Image**
   shows **Texture**, **Color**, **Fill** and **Fill Direction**.
3. Select **Action Group**. Its **Layout Group** places the items under it
   in a row: **Direction** is **Horizontal**, with **Spacing** between them
   and **Scroll** on.

## Put text and images on the screen

Choose **Object → UI → Canvas**, then add **Text** or **Image** under it.
Creating the first Text or Image also creates a Canvas. In **Rect
Transform**, choose an **Anchor Preset**. Fixed axes use position and size.
Stretched axes use edge insets. Positive X goes right, positive Y goes up,
and the Canvas scales offsets and fonts from its **Reference Height**.

Select a Base Color PNG in an Image's **Texture** field, or leave it empty
for a solid rectangle. Use **Fill** and **Fill Direction** for bars and
meters. Canvas objects draw in Hierarchy order. Later siblings appear
above earlier siblings, and the legacy Game HUD appears above the canvases.

## Arrange elements in the Game view

Open **Game** and select an aspect to preview the HUD. While stopped, turn on
**Edit Canvas** and click an element to select it in the Hierarchy and
Inspector. Drag inside its outline to move it, or drag an edge or corner
handle to resize it. The anchor settings stay in place, so a stretched
element still follows its parent as you switch aspects. With the canvas
focused, use the arrow keys to move by one reference unit, or hold Shift
to move by ten. A completed drag is one Undo step. Press Escape during a
drag to cancel, or press it again to leave **Edit Canvas**. Play also
leaves the tool and restores the game's normal controls.

Children placed by a **Layout Group** show a read-only outline. Select
the group to change their placement. Locked objects and linked prefab
parts can be inspected from the canvas. Use **Rect Transform** in the
Inspector for exact values, or the existing `ui_rect` component edit
through MCP. Try the fixed card, stretched action bar and layout-managed
inventory label in the
[Arrange HUD sample](../../examples/content/canvas-design/README.md).

## Change the HUD from a script

A Lua script can call `counter:set_text("Coins: 3 / 10")` on a `UiText` handle and
`health:set_fill(2 / 3)` on a `UiImage` handle. See the
[Lua API](../LUA-API.md#ui-text-and-image). Save the scene before Build.

## Add a button

Choose **Object → UI → Button** for a Rect Transform, Image, Button and
Text child. The Button's four tints multiply the colors on the Button and
its children. Turn off **Interactable** to keep the Button visible while
skipping it during focus navigation.

In Play, click a Button or navigate with Tab, the arrow keys, a D-pad or
the left stick. Enter, Space and the bottom gamepad face button activate
the focused Button. Attach a Script to the Button with an `on_click`
callback, or listen for `ui_click` from another object. Canopy Crossing's
title and pause menus show how to use the [menu Lua API](../LUA-API.md#canvas-buttons-and-menus).

## Add a slider

Choose **Object → UI → Slider** for a volume, sensitivity or brightness
control. Set **Min Value**, **Max Value** and **Value**; turn on **Whole
Numbers** for steps of 1. **Direction** chooses the way the value grows, and
**Fill Color** and **Handle Color** style it over the track Image. In Play,
drag the Slider, or focus it and use the arrow keys, a D-pad or the left
stick along its direction; the other arrows move focus. Attach a Script
with an `on_value_changed` callback and read
`host.self:component("UiSlider").value`, as the
[Lua API](../LUA-API.md#canvas-sliders) describes. Open the
[Slider sample](../../examples/content/ui-slider/slider.scene.json) as a
project to try one that sets the Music volume.

## Add a toggle

Choose **Object → UI → Toggle** for a checkbox, such as sound, subtitles
or fullscreen. It makes a box with a label beside it; the box's Image is
what the mark is drawn on. **Is On** sets how it starts and **Check
Color** the mark drawn while it is on. In Play, click it, or focus it and
press Enter, Space or the gamepad's South button. Attach a Script with an
`on_value_changed` callback and read
`host.self:component("UiToggle").is_on`, as the
[Lua API](../LUA-API.md#canvas-toggles) describes. Open the
[Toggle sample](../../examples/content/ui-toggle/options.scene.json) as a
project to try one that mutes all sound.

To offer one choice of several, such as a difficulty, give the Toggles the
same **Group** name. A player turning one on turns the others off, and the
one that is on stays on until another is picked. Start exactly one of
them with **Is On** ticked. Each Toggle that changes runs its own
`on_value_changed`. A script's `set_on` follows the same rule without
running those callbacks.

## Translate the text

To ship in several languages, give each Text a **Localization Key** such as
`menu.play` and fill in the translations in **Edit → Project Settings… →
Localization**. The table, the starting and fallback languages, switching
language from a script, plurals and fonts for other scripts are on the
[Translate the game](localization.md) page.

## Show the button to press

Type `{action:jump}` in a Text, with an Input Action's ID in place of
`jump`, to show what the player presses for it. `Press {action:jump} to
jump` reads `Press Space to jump`, and `Press South to jump` from the moment
the player picks up a gamepad. It changes back when they touch the keyboard
or mouse, and it follows a control the player rebinds. No script is needed.

- It works in a **Localization Key**'s string too, so each language puts the
  place where its grammar wants it, and in **Rich Text**:
  `<b>{action:jump}</b>`. A Text with **Fit Width** or **Fit Height**
  resizes with the name.
- An action with several controls on the device shows the first one. An axis
  shows its keys, such as `W/A/S/D`, or its stick.
- The place must be typed exactly so, with no spaces. One that names no
  Input Action shows as typed, and **Check** in **Edit → Project Settings… →
  Localization** lists it.
- To show the characters `{action:jump}` themselves, type
  `\{action:jump\}`.
- While stopped, the Game view shows the keyboard and mouse names.

**Gamepad Labels** in **Edit → Project Settings… → Input Actions** names
gamepad buttons the way one maker does. See
[Set up input](input.md#show-the-control-for-the-device-in-use) for the names,
translating them and the device in use.

## Let the player type

Choose **Object → UI → Input Field** for a name, a note or a password.
Set **Placeholder** for the hint shown while it is empty. Set **Max Length**
to limit the text, up to 4,096 Unicode code points. In Play, click the field
or move focus to it to start typing. Tab moves focus to the next control and
Shift+Tab moves back. The field's **Line Type** sets what Enter does in Play.

| Line Type | Enter | Shift+Enter |
| --- | --- | --- |
| Single Line | Submit | Submit |
| Multi Line Submit | Submit | Insert a line break |
| Multi Line Newline | Insert a line break | Insert a line break |

Multiline text starts at the top, wraps at words and scrolls to keep the
caret in view. Up and Down move the caret and remember its column across
short rows. Home and End move to the ends of the current row. Ctrl+Home
and Ctrl+End move to the ends of the text (Command on a Mac). At a wrap,
the caret stays by the character it touches. Typing at the wrap can leave
it at the end of the upper row. Clicking at the start of the next row
places it on that row. In a single-line field, Up and Down move focus and
Home and End move to the ends of the text.

Inside the field the caret works as in any text box. A click puts it at
the nearest gap, a drag selects, and a double click selects a word. Left
and Right move one character, and Ctrl+Left and Ctrl+Right move a word
(Alt on a Mac). Hold Shift while moving the caret to select. Ctrl+A
selects everything. Backspace and Delete remove the selection or the
character before or after the caret, and with Ctrl a word. Typing replaces
the selection. Paste fits the remaining room. Single-line fields drop
line breaks from pasted text. Multiline fields keep them and turn each
Windows line ending into one line break.
A held key repeats. The caret treats an accented letter or a joined emoji
as one character and blinks on the game's tick. It holds still while the
game is paused. For Arabic, Hebrew and lines of mixed text see
[right-to-left languages](localization.md#show-arabic-hebrew-and-other-right-to-left-languages).

Setting **Content Type** to **Password** switches the field to **Single
Line** and removes line breaks from **Text**. Undo restores the previous
mode and text together. In Play the field shows one dot per character and
reads left to right. Copy and cut are disabled. Word shortcuts move to
either end and a double click selects the whole value. Scripts and
`on_value_changed` receive the original text. Saved values and MCP reads
also use plain text.

On a gamepad, South submits in every mode. Up and Down move focus.
Attach a Script with `on_value_changed` and `on_submit` callbacks and read
`host.self:component("UiInputField").text`, as the
[Lua API](../LUA-API.md#canvas-input-fields) describes. Text composed with
an input method (IME), as for Chinese or Japanese, is not supported. Open
the [Input Field samples](../../examples/content/ui-input/README.md) to try
a name box, a multiline note and a password.

## Line items up

To line items up, select their parent, give it a Rect Transform and choose
**Add Component → Layout Group**. Its children stack from the top down, or
from the left when **Direction** is Horizontal, with **Spacing** between
them and **Padding Left**, **Padding Top**, **Padding Right** and
**Padding Bottom** around them. Each child keeps its own height in a
column, or width in a row; **Child Alignment** stretches it across the
group or keeps its size at the start, centre or end. The group places
child Rect Transforms through any intervening objects without Rect
Transforms. A disabled child leaves no gap. Set **Direction** to Grid for
an inventory or a keypad. Children fill equal cells of **Cell Width** by
**Cell Height**,
**Columns** across and then down, and each takes the cell's size. Tick
**Scroll** when the children do not fit: the group keeps its size, clips
them to its padded box and scrolls with the mouse wheel, or as focus moves
to a control that is out of view. A player can also drag the list itself:
a press that moves more than a few pixels along the list scrolls it instead
of clicking what was under it. A list of Text alone scrolls the same way.
The bar on the trailing edge appears when there is more to see; drag its
thumb, or press above or below it to move a whole page. Give the group 6 or
more Padding Right, or Padding Bottom for a row, to keep the bar clear of
the children; the Inspector warns when it is less. A script reads and sets the position as
`object:component("UiLayout").scroll`, from 0 at the top to 1 at the end,
and hears `ui_scrolled` when a player moves it, as the
[Lua API](../LUA-API.md#scrolling-layout-groups) describes. Open the
[scroll sample](../../examples/content/ui-scroll/save-list.scene.json) as a
project for a list of twelve saves in a box that shows five, with a **Top**
button that jumps back to the first. Open the
[layout sample](../../examples/content/ui-layout/menu.scene.json) for a
pause menu, a row of icons and a grid of slots built this way.

## Make a health bar

1. Choose **Object → UI → Image**. Set its **Rect Transform** to the bar's
   size and its **Color** to the bar's colour.
2. Set **Fill Direction** to **Right** so the bar empties toward the left.
   **Fill** is the share that shows, from 0 to 1.
3. From a script, set the fill as health changes. Canopy Crossing in
   `examples/rot-platformer` does this with its heart image:

   ```lua
   health = health - 1
   heart_image:set_fill(health / 3)
   ```

## Stretch a panel without blurring its corners

Set an Image's **Draw As** to **Sliced** and give its **Border Left**,
**Right**, **Top** and **Bottom** in texture pixels. The corners keep
their size in Canvas units, the edges stretch along one axis and the
middle along both. Untick **Fill Center** for a frame with a hollow middle. On a
rectangle smaller than its borders, the borders shrink in proportion.
Each pair of borders must fit within the texture; the Inspector and MCP
refuse a pair that does not. `scripts/make_ui_panel.py` writes a rounded
panel texture whose borders are 10 pixels.

## Cut contents off at a panel's edge

Tick **Clip Children** in a panel's **Rect Transform** to draw everything
under it only inside its rectangle: a window whose text runs on, a minimap
frame, or a progress bar whose fill slides in from outside. It works on any
element, without making it a scrolling list. Clicks follow what shows, and
a control cut away entirely takes no click and no keyboard or gamepad
focus. A panel inside a panel, or inside a scrolling list, is cut by both.
The cut is always the rectangle, not the shape of a picture or rounded
corners. From a script, call `rect:set_clip_children(true)` on a `UiRect`
handle.

Open `window.scene.json` in the
[layout sample](../../examples/content/ui-layout/) for a window that cuts a
long heading, a badge, a button and a sliding progress bar.

## Keep a bar or a name over a character

1. Add an Image or a Text directly under a **Canvas** and set its
   **Anchor Preset** to the middle, with **Pos X** and **Pos Y** at 0.
2. In its **Rect Transform**, choose the character in **Follow**.
3. Set **Follow Offset** in world units. A **Y** of 2 puts the bar two
   units above the character's position.

The element's anchor point then sits where that point appears on screen,
moving with the character and the camera in the same frame. Its size and
children do not change, so a bar keeps its size at any distance, and
**Pos X** and **Pos Y** still nudge it on screen. **Hide If Behind**
hides it, and its clicks, while the point is behind the camera; turned off,
the element waits at the place you gave it. It also hides while the
character is disabled and after it is destroyed. Walls do not hide it;
for that, put a canvas in the world (below).

**Follow** works only directly under a Canvas; children move with the
element. In **Edit Canvas** the element shows where you placed it, with a
note naming what it follows. A split **Game** view has one Canvas, over the
primary camera's view, and the element follows in that view.

A script can choose the object as the game runs, such as for an enemy it
has just spawned:

```lua
local rect = host.find("health-bar"):component("UiRect")
rect:set_follow(enemy, { 0, 2, 0 })
-- Later:
rect:clear_follow()
```

To use your own rule, such as fading a label with distance or keeping it at
the edge of the screen, ask the camera where a point appears and place the
Text yourself on every update:

```lua
local x, y, depth, visible = camera:world_to_screen({ px, py + 2, pz })
if x and visible then
    label:set_screen_position(x, y)
    label:set_color({ 1, 1, 1, math.max(0, 1 - depth / 40) })
else
    label:set_color({ 1, 1, 1, 0 })
end
```

The `examples/content/camera-tools` sample keeps a label over a moving cart
with **Follow**.

## Put a canvas in the world

Select a door, a sign or a character and choose **Object → UI → World
Canvas**. It makes a Canvas on that object whose **Space** is **World**: a
flat surface in the scene that moves and turns with the object, that walls
hide, and whose buttons the player can press. Add controls to it as to any
Canvas. While it or something on it is selected, **Edit Canvas** in the
**Game** view shows it flat and by itself.

| Property | What it does |
| --- | --- |
| **Width**, **Height** | Its size in metres, before the object's scale |
| **Reference Height** | How many units its height counts as, for the sizes of what is on it |
| **Pixels per Metre** | How sharp it is close up; the layout stays the same |
| **Face Camera** | **Upright** turns it to the camera around the up axis, **Full** in every direction |
| **Double Sided** | Shows the back too, mirrored; off, the back shows nothing |
| **Reach** | How far from the camera the pointer works on it; 0 turns the pointer off |
| **Blocked By** | Layers whose solid colliders in front keep the pointer off |

Open the [World Canvas sample](../../examples/content/world-canvas/) for a
health bar that a wall hides and a door panel with a button.

Choose **Follow** on a screen Canvas for a name or a bar
that must stay the same size and readable at any distance, or must show
through walls. Choose a World Canvas when it should get smaller with
distance, be hidden by walls, or belong to a surface, such as a door panel.

### How it looks

- It is drawn after solid objects, in order from far to near with glass,
  particles and sprites. **Sort Order** puts it before or after them first,
  as a sprite's Sorting Order does. Lights and shadows do not change it.
- Fog covers it with distance. Exposure, tone mapping, bloom and colour
  grading change it as they change an Unlit material, so white on it can
  look darker than white on a screen Canvas. See-through edges over the
  world blend a little differently from the screen's.
- It draws no depth, so screen space effects such as ambient occlusion and
  depth of field see what is behind it.
- Every camera that sees it draws it: each view of a split screen, a render
  texture camera, and the **Scene** view. A camera whose **Culling Layers**
  leave out the object's layer does not. Reflection probe bakes leave it out.
- **Face Camera** turns it to each of those cameras separately.

### Pointing at it

- The pointer works on the nearest World Canvas that draws something under
  it. A control of the screen's Canvas wins over it, and it wins over the
  game's own mouse actions.
- With the mouse locked, the middle of the player's view is the pointer, so
  a first-person game presses what it looks at.
- **Reach** is measured from the camera, also in third person.
- A press that begins on a canvas ends there. A slider keeps following the
  pointer past the canvas's edge.
- A gamepad and the keyboard do not move focus on a World Canvas, and an
  Input Field on one cannot be typed into. Bind an Input Action for them.
- Scripts use the same functions as on the screen's Canvas.
  `set_screen_position` counts pixels of the canvas's own picture, and
  **Follow** does nothing on it.

## Keep clear of a phone's notch

1. Select the **Canvas** and turn on **Safe Area**.
2. In the Game view's **Aspect Ratio or Resolution** menu choose **Phone,
   Notch**. Elements at the edges move inside the notch and the bar at the
   bottom.

The elements directly on the Canvas place their anchors in the safe area
instead of the whole screen, and their children move with them. Sizes, offsets
and the **Reference Height** stay as they are, so an element at the middle of a
stretched screen barely moves. **Edit Canvas** shows it, and dragging there
never saves anything of the phone in the scene. For a background that should
reach the edges of the glass, use a second Canvas with **Safe Area** off and a
lower **Sort Order**.

On a desktop, and in every built game today, the safe area is the whole window
and the switch changes nothing. A script reads the edges with
[`host.screen()`](../LUA-API.md#screen-and-safe-area). It is for a Canvas whose
**Space** is Screen.

## Put a stick or a button on the screen

1. Choose **Object → UI → On-Screen Stick** or **On-Screen Button**. The
   stick starts at the bottom left and the button at the bottom right.
2. Under **On-Screen Control** choose the **Input Action** it feeds: a Button
   action for a button, a 2D Axis or Axis action for a stick. A new stick
   takes the project's first 2D Axis.
3. Press **Play** and drag the stick with the mouse, or with a finger on a
   touch screen.

Scripts need nothing new: `host.axis2d("move")` and `host.button("jump")`
read the control beside the action's keys, mouse and gamepad. The control is
the largest circle that fits its **Rect Transform**. **Color** fills it and
**Active Color** draws a stick's knob, or a button while it is held; put an
**Image** or **Text** on the same object for more.

Each control keeps the finger that went down on it until it is lifted, also
when the finger slides off, so a thumb can steer while another jumps. The
mouse holds one at a time. Turn on **Touch Only** to show a control only while
the player uses touch: it appears with the first finger and goes when they
use the keyboard, the mouse or a gamepad. How controls add up with other
devices is in [Set up input](input.md#sticks-and-buttons-on-the-screen).

## Offer a list of choices

Choose **Object → UI → Dropdown**. It makes a box that shows the chosen
option and opens a list of all of them. Edit the options in the
Inspector; each can have a localization key. **Value** is the option
chosen when Play starts, counted from 0.

In Play, click the box, or focus it and press Enter, Space or the
gamepad's South button. The list opens below the box, or above it when it
does not fit below and there is more room above. It shows up to six
rows; scroll with the wheel, the arrow keys or the gamepad. Click a row
or press Enter to choose. Escape, the gamepad's East button or a click
outside closes it without a change.
Choosing a different option runs the Dropdown's `on_value_changed`; read
`host.self:component("UiDropdown").value`, counted from 1, as the
[Lua API](../LUA-API.md#canvas-dropdowns) describes.

## Move, resize and fade from a script

A Rect Transform's **Opacity** fades it and everything under it. At 0 it
draws nothing and takes no clicks or focus. From a script, a `UiRect`
handle reads and sets `position`, `size` and `opacity` in the Inspector's
units, and `move_to`, `resize_to` and `fade_to` change them over game
time with a linear, smooth or step ease. A newer call replaces a running
one from where it is. Changes pause with the game and follow its time
scale, so a replay gives the same values. See the
[Lua API](../LUA-API.md#canvas-position-size-and-opacity).

The [Toggle sample](../../examples/content/ui-toggle/options.scene.json)
slides a sliced panel in and fades it up as Play starts, and its
Subtitle size Dropdown sets the line below it.

## Choose a font for a text

List fonts under **Game Fonts** in **Edit → Project Settings →
Localization**. A Text's or Input Field's **Font** then offers
**Default** and each of them. The chosen font draws first; a character it
lacks comes from the rest of the list, then the built-in font. If a font
is later removed from the list, the Text draws with the default and the
game's log warns once, naming the Text and the font.

## Styles in one text

Tick a Text's **Rich Text** to style parts of it with tags:

| Tag | Draws |
| --- | --- |
| `<b>…</b>` | Bold, with the Text's **Bold Font** |
| `<i>…</i>` | Italic, with the Text's **Italic Font** |
| `<color=yellow>…</color>` | A named colour, or `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa` |
| `<size=150%>…</size>` | A share of the Text's size, from 1% to 1000% |

For example, `Press <color=yellow><b>E</b></color> to open` draws the key
name yellow and bold. Tags nest and must close in the reverse order they
opened. A tag that is unknown, unclosed or closed out of order shows the
whole text as typed, brackets and all, and the Console warns once, naming
the Text's component and where the mistake is. Write `&lt;` for a literal
`<`, and `&amp;` for a literal `&` before `lt;`, `gt;` or `amp;`.

**Bold Font** and **Italic Font** list the project's Game Fonts. Without
a Bold Font, bold text draws in the Text's own font; without an Italic
Font, italic text is the Text's font slanted. A Localization Key's string
reads the same tags. Values a script gives with `set_values`, such as a
player's name, are always drawn as typed and never read as tags. Text a
script builds itself is read as tags, so a script that puts a typed name
into `set_text` passes it through `host.locale.escape` first:
`host.locale.escape("<b>Ada</b> & Bo")` gives `&lt;b>Ada&lt;/b> &amp; Bo`,
which draws as typed. `host.locale.format` does not escape its values.
Rich Text is off by default, so a `<` in an older Text stays a character.

## Size a box to its text

Tick a Text's **Fit Width** to make its Rect Transform as wide as the text
on one line, or **Fit Height** to make it as tall as the text. With Wrap on
and only Fit Height, the width stays the Rect Transform's and the height
follows the wrapped lines. **Padding X** and **Padding Y** add room on each
side of a fitted axis. A fitted axis's size fields in the Inspector are
read only and say why; the Game view and **Edit Canvas** show the fitted
size. A Layout Group places fitted children by their fitted sizes, so a
row of labels does not overlap.

To make a button fit its label, put Fit Width on the Text of the button
itself, or on a child Text with **Size Parent** ticked: the parent then
takes the child's size, and the child fills it. Size Parent is used only
when the parent has no Layout Group. The size is measured as the text is
drawn, with the fonts and language of that frame, so switching language
resizes the box on the same frame. Open `prompt.scene.json` in the
[layout sample](../../examples/content/ui-layout/) and switch the Game
view's language to German to see its button grow with its longer label.

## Limits

- An **Input Field** has a fixed selection tint and caret colour. IME
  composition, number-only mode, Undo inside the field and caret movement
  from a gamepad are unavailable.
- A **Layout Group** has no wrapping, flexible sizes or per-child
  alignment, and a grid has no fixed row count.
- Rich Text has no images, links, underline or strikethrough. Fitting
  grows a box; it does not shrink the text to fit, and a parent fits one
  child Text, not several.
- Scrolling has no inertia or overscroll. Below 6 units of trailing
  padding the scroll bar covers the children; the Inspector warns.
- A script cannot turn every Toggle of a group off.
- `{action:jump}` is filled in a Text only, not in a Dropdown's options or an
  Input Field's placeholder, and shows a name, not a picture of the button.
- An On-Screen Control works on a Canvas whose **Space** is Screen, not in the
  world, and not while a script has the cursor locked.
- The phone sizes are three common shapes with rounded numbers, not exact
  models, and Rot does not build for phones. Nothing here was compared with a
  real phone.
- A camera with a fixed aspect ratio leaves bars that count towards the safe
  area; in split screen only the main view's Canvas is placed.
- An older editor or player refuses a scene with **Safe Area** on or an
  On-Screen Control. Without them a scene is saved as before.
- A Dropdown chooses one option; there is no multiple choice, search or
  images in the list.
- A Sliced Image does not tile its edges or middle, and has no pixels-per-
  unit setting: borders are always texture pixels times the Canvas scale.
- **Clip Children** cuts to a rectangle only. **Follow** does not scale with
  distance or hide behind walls; use a World Canvas for that.
- A World Canvas's picture has at most 2048 pixels on a side; a larger one is
  less sharp, and the Inspector shows the size. A view draws at most 512, the
  nearest ones, and all of them share 256 MB of graphics memory; past that,
  the farthest are not drawn. One nobody has seen for about two seconds gives
  its memory back. A canvas whose content changes is painted again on that
  frame; one that only moves is not.
- An older editor or player refuses a scene that has a World Canvas. Scenes
  with only screen Canvases are saved as before.
- Timed changes have three eases and no delay or sequence; at most 1024
  run at once.
