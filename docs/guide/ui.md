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

To ship in several languages, give each Text a **Localization Key** such
as `menu.play`. Open **Edit → Project Settings → Localization**. Use
**Add Language** and **Add Key**, then select the key and enter its translations.
Enter, Tab or clicking away commits an edit. Escape cancels the draft and
Shift+Enter inserts a line break in a translation. Edits write to
`strings.csv` at the project root and can be undone with the project's
shared Undo history. Use **Refresh Table** after editing the CSV elsewhere.

A game starts in the player's system language when the table has a
column for it, so name columns with language tags such as `en`, `fr` or
`pt-BR`. Otherwise it starts in the **Default Language** set at the top of
the page, or the first column when none is set. Set a
**Fallback Language** to show its string for a key the shown language
lacks. Choose another language with `host.locale.set("fr")`. The game remembers the choice for the next
launch; a built game that cannot save keeps it across Reset only. A Text with an empty or missing translation displays its authored
text, which is also what you see while editing the scene. Use **Clear**
beside a translation to restore that fallback. Read a string in Lua with
`host.locale.text("menu.play")`. The
[Lua API](../LUA-API.md#localization) has the details, and the
[localization sample](../../examples/content/localization/menu.scene.json)
switches a menu between English and French with a Toggle, fills a name and
a coin count, and has a Japanese column, with its
strings in [strings.csv](../../examples/content/localization/strings.csv).

A translation can carry values and plurals. Write a place such as
`{name}` in the cell and give its value from a script with
`set_values({ name = "Ada" })` on the Text. A cell such as
`{count, plural, =0 {No coins} one {# coin} other {# coins}}` picks the
form the shown language needs for the number. A place left without a
value shows as written, and the Console names the key once.

The built-in font has Latin, Greek and Cyrillic letters. For Japanese,
Chinese, Korean or other scripts, put a `.ttf`, `.otf` or `.ttc` font
file in Assets and choose it under
**Game Fonts** with **Add Font** on the same page. Game text uses the
listed fonts in order: a character the first font lacks comes from the
next, then from the built-in font. The Game view uses the list as soon as
it changes, and Build packs the files into the game. A file that is not a
usable font is named on the page and left out, and Build refuses it.
Check a font's license before you ship it. The editor's own text keeps
its fonts.

## Let the player type

Choose **Object → UI → Input Field** for a name, a seed or a search box.
Set **Placeholder** for the hint shown while it is empty and **Max
Length** for the most characters a player may type. In Play, click the
field or move focus to it, type, remove the last character with Backspace
and press Enter to submit; Up, Down and Tab move focus on. On a gamepad,
South submits and Up and Down move focus; no other button or stick
reaches the game while the field has focus. Attach a Script
with `on_value_changed` and `on_submit` callbacks and read
`host.self:component("UiInputField").text`, as the
[Lua API](../LUA-API.md#canvas-input-fields) describes. The caret stays at
the end of the text: there is no selection, copy, paste or IME yet. Open
the [Input Field sample](../../examples/content/ui-input/name-entry.scene.json)
as a project for a name box that greets whoever types.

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

## Limits

- An **Input Field** is one line with the caret at the end: no selection,
  copy, paste, IME or masking.
- A **Layout Group** has no wrapping, flexible sizes, fit to content or
  per-child alignment, and a grid has no fixed row count.
- Scrolling has no inertia or overscroll. Below 6 units of trailing
  padding the scroll bar covers the children; the Inspector warns.
- A script cannot turn every Toggle of a group off.
- A Dropdown chooses one option; there is no multiple choice, search or
  images in the list.
- A Sliced Image does not tile its edges or middle, and has no pixels-per-
  unit setting: borders are always texture pixels times the Canvas scale.
- Timed changes have three eases and no delay or sequence; at most 1024
  run at once.
