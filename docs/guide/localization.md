# Translate the game

A game can show its text in several languages. The strings live in one table
in your project, a Text shows the string for its key in the current language,
and the player can pick a language while the game runs. The full list of
script functions is in the [Lua localization API](../LUA-API.md#localization);
this page shows how to use them.

## Look at the localization sample

Open `menu.scene.json` from the
[localization sample](../../examples/content/localization/menu.scene.json).
Its table is [strings.csv](../../examples/content/localization/strings.csv),
with English, French and Japanese columns. A Toggle switches the menu
between English and French with `host.locale.set` (see
`Assets/languages.lua`), and two Texts fill in a name and a coin count. The
count is a styled place, so English shows `1,250 coins` and French
`1 250 pièces`.

Then open `sign.scene.json` in the same folder and press **Play**. Tick
the French box: the sign's picture changes, and the button below it plays
another tune. The date and the price below the sign are written the French
way. [localized-assets.csv](../../examples/content/localization/localized-assets.csv)
names the French picture and sound; no script does.

## Give a Text a key

1. Select a **Text** under a Canvas.
2. Type a name in **Localization Key**, such as `menu.play`. A key is 1 to
   128 bytes and is case sensitive.
3. Add that key to the table (below) and give it a translation.

In Play and in a built game the Text shows the current language's string for
its key. A Text with an empty or missing translation shows its authored text,
which is also what you see while editing the scene unless you preview a
language in the Game view (below). A Text whose text a script set with
`set_text` keeps the script's text.

## Add languages and keys

1. Choose **Edit → Project Settings…** and the **Localization** page. Stop
   Play first; the table cannot be edited while the game runs.
2. Choose **Add Language**, type a **Language Name** and press Enter. Name
   languages with tags such as `en`, `fr` or `pt-BR` if you want the game to
   start in the player's own language (see below).
3. Choose **Add Key**, type a **Key** and press Enter. A language must exist
   before a key can be added.
4. Select a key in the list. Type its **Translation** for each language.
   Enter or clicking away saves an edit, Escape cancels it and Shift+Enter
   adds a line break. **Clear** beside a translation empties it, so that
   language falls back.
5. Use **Search Keys** to find a key in a long list.

Edits write to `strings.csv` at the project root and are steps in the
project's shared Undo history. A table holds at most 64 languages, 4,096 keys
and 4 MiB.

## Edit the CSV directly

`strings.csv` is a plain file: a `key` column and one column per language,
such as `key,en,fr`. An empty cell means no string for that language. A cell
may be quoted to hold commas, quotes and line breaks. Edit it in a
spreadsheet or text editor, or hand it to a translator, then choose
**Refresh Table** on the page. Play and a built game read the file with no
script. A malformed file is one Console warning in Play, and Build refuses it
with the line number.

## Change pictures and sounds with the language

A language can use another picture or sound in place of the one a scene
names. The scene keeps naming the original; only what is drawn and heard
changes.

1. Choose **Edit → Project Settings…**, the **Localization** page and
   **Pictures and Sounds**. Add the languages to the table first.
2. Under **Add Asset** choose the picture or sound the scenes use.
3. Beside each language choose the asset to use in it. Only assets of the
   same kind are listed: a sound for a sound, and a texture with the same
   **Texture Role** for a texture. **None** uses the Fallback Language's asset,
   or the original when that has none.
4. **Remove Asset** makes every language use the original again. It deletes
   no file.

Each change is one Undo step. **Pictures and Sounds** again shows the string
table.

What follows the language:

- Pictures: every texture a scene or a script names by its asset, which
  covers a UI **Image**, a **Sprite Renderer**, a **Tilemap**, a **Decal**, a
  **Particle System** and every texture of a material, **Base Color** first.
- Sounds: an **Audio Source** and its variations, `host.play_sound` and
  a one shot.
- Not fonts, render textures, baked lighting, meshes, prefabs or scenes. A
  Reflection Probe or a bake made in the editor holds the originals.

A change of language shows in the same tick. A sound already playing
finishes; the next one is in the new language. A looping sound keeps its
language until it is played again.

A replacement may have another size. A Sprite Renderer keeps its **Size** in
the scene, and its **Columns**, **Rows** and cut frames are shares of the
sheet, so draw the other language's sheet with the same layout; it can have
more pixels. A **Sliced** Image reads its borders in pixels of the picture
shown, so keep those the same. Texture settings such as the filter are each
file's own.

A replacement is used as it is: an entry of its own is not followed. A
picture or sound that is missing, or of another kind, is passed over, and the
**Check** list and the build name it.

Every language's assets are loaded with the scene, so a change reads nothing
from disk and they count toward the scene's memory. A build packs them for
the pictures and sounds its scenes use, in the folder `assets/languages`,
and its result says how many files and bytes they add. Those of an asset with
an [address](assets.md#give-an-asset-an-address) come and go with that asset,
and the build counts them to it.

`localized-assets.csv` beside `strings.csv` holds the table: an `asset`
column and one column per language, with asset IDs in the cells, and at most
64 languages, 4,096 assets and 4 MiB. IDs stay the same when a file is moved
or renamed. **Find Uses** and the question before a delete count its entries.
A project without the file is drawn, heard and built as before.

## Choose the starting language and a fallback

At launch a game starts in the first of the player's system languages that
has a matching column. If none matches, it starts in the **Default Language**
at the top of the page, or in the first column when **First Column** is
chosen. A language the player picked and the game saved wins over both.

A column matches a system language when its name is a language tag such as
`en`, `en-GB`, `pt_BR` or `zh-Hant`: the same tag first, then the same
language without a region, then another region. A column named `English` or
`Français` is not a tag, so it is never picked from the system, though it
can be the default.

Set a **Fallback Language** to show its string for a key the shown language
has none for. With **None**, the Text's authored text shows instead.

The game reads system languages once at startup. On Windows it uses the
player's preferred display languages in order. If Windows returns no usable
list, the game uses the same default as when no column matches. On Linux
it reads `LANGUAGE`, `LC_ALL`, `LC_MESSAGES` and `LANG`. A headless run, a
Play Check and the Build's check run use no system languages, so their
results never depend on the machine.

## Preview a language in the Game view

The **Language** menu in the Game view's toolbar lists the table's columns,
with **Project Start** first. It shows only when the project has a
`strings.csv` with at least one language.

- Choose a language and the stopped Game view shows each keyed Text in it,
  with the fallback language under it as at runtime. **Edit Canvas** and Game
  captures show the same. Edit a cell, choose **Refresh Table** or Undo, and
  the view follows.
- The next Play starts in that language, even when the play save holds
  another choice. A script's `host.locale.set` still switches language and
  still saves the choice.
- **Project Start** shows the authored text while stopped. Play uses the
  saved choice first, then a matching system language, then the game's
  default language.

The choice lasts until the editor closes. It writes nothing to the project,
`strings.csv` or the play save. Play Checks, Build and the built game ignore
it. If the chosen column is removed from the table, the menu returns to
**Project Start**.

While stopped no script has run, so a string with places or plural forms
shows as written, such as `Bienvenue, {name}`, as a Text with no values
shows it in Play. The Inspector still shows and edits the authored text.
`project_localization_inspect` reports the choice as `preview_language`.

### Find text that would not fit

**Test: Long Text** at the end of the Language menu shows every string of
the fallback language (else the starting language with no system language)
about 40% longer, accented and in brackets: `Play` becomes `[Pĺåý~~]`.
Brackets that are cut off, or a `~` hidden past an edge, show a Text too
small for a longer translation; a Text with no brackets has no key.

- Places, prompt places such as `{action:jump}`, plural forms, `#`, Rich Text tags and escapes stay as they are,
  and each plural form is lengthened, so Play fills values as usual:
  `[1,250 ćöîńš~~~]`. A string the formatter rejects shows as written.
- Play starts in the base language, and `host.locale.language()` returns
  it, such as `en`.
- Nothing is written: the table, the project, the play save and a build are
  unchanged. `project_localization_inspect` reports `preview_long_text`.
- The accented letters are ones the built-in font draws. A Game Font that
  lacks them shows boxes; the plain letters are kept for `b f m p q v x`.

## Check for untranslated text

The **Check** button on the Localization page lists what still needs work,
in place of the table:

- **No key**: a Text or Dropdown option with words and no Localization Key.
  Text with no letters, such as a score's `0`, is left out.
- **Missing key**: a key a Text uses that the table has no row for.
- **Unknown action**: a Text or a string with a [prompt place](ui.md#show-the-button-to-press)
  such as `{action:jump}` that names no Input Action. Choose the row to go to it.
- **Untranslated**: a key with an empty cell in a language.
- A picture or sound in **Pictures and Sounds** that is missing or not ready,
  one that is not the same kind as the original, and a column that is not a
  language of `strings.csv`. Choose the row to go to it.

The list covers the open scene as it is now, unsaved edits included. **Check
Scenes in Build** also reads every other scene in **Scenes in Build** from
disk, one at a time, with a count while it reads. It does not open the
scenes, change them or import anything. A scene that cannot be read is one
row saying so. A Text inside a placed prefab is listed once for each
placement, under the scene it is placed in; prefab files are not read.

Choose a row to select its object, or for **Untranslated** to show the key
in the table with that language's cell ready to type. A row in another scene
opens that scene and selects the object, through the usual question about
unsaved changes. Text that a script writes is not checked.

## Switch language from a script

```lua
host.locale.set("fr")
local play = host.locale.text("menu.play")
```

- `host.locale.set(language)` stages the language to show. It must be a
  column of the table or one added with `host.locale.add`. An empty string
  shows the authored text again.
- `host.locale.language()` returns the current language.
- `host.locale.system()` returns the system's languages, most preferred first.
- `host.locale.add(language, strings)` adds strings from a script, merged
  over the file.

The game saves the player's choice with its settings and shows it again at
the next launch. A built game that cannot save keeps it across Reset only.
A language that only `host.locale.add` created is not kept across Reset when
the game cannot save.

## Read a string in Lua

`host.locale.text(key)` returns the current language's string for a key,
else the fallback language's, or `nil` when neither has it.
`host.locale.format(key, values)` fills in the places of a string.

## Put values and plurals in a string

Write a place such as `{name}` in a cell and give its value from a script,
either `host.self:component("UiText"):set_values({ name = "Ada" })` on the
Text or `host.locale.format(key, { name = "Ada" })`. A cell such as
`{count, plural, =0 {No coins} one {# coin} other {# coins}}` picks the form
the shown language needs for the number. A place left without a value shows
as written, and the Console names the key once.

## Write numbers for the language

A place can name a style, and the number is written the way the shown
language writes it:

| Place | English | French | German |
| --- | --- | --- | --- |
| `{score, number}` with 1234.5 | `1,234.5` | `1 234,5` | `1.234,5` |
| `{share, percent}` with 0.25 | `25%` | `25 %` | `25 %` |
| `{left, duration}` with 65 | `1:05` | `1:05` | `1:05` |

A plain `{score}` and `#` are written as before, such as `1234.5`; inside a
plural form write `{count, number}` to group the count. A number shows up to
three decimals and a percent none. In a script,
`host.locale.number(value, { style = "percent", decimals = 1 })` writes the
same outside a string. The rules, rounding and the table of languages are in
the [Lua API](../LUA-API.md#numbers). Nothing is asked of the operating
system, so a number reads the same on every machine.

## Write dates and money

A place can also write a date, a time or an amount of money:

| Place | English | French | Japanese |
| --- | --- | --- | --- |
| `{when, date}` | `12/9/2026` | `09/12/2026` | `2026/12/9` |
| `{when, date, long}` | `December 9, 2026` | `9 décembre 2026` | `2026年12月9日` |
| `{when, date, time}` | `3:05 PM` | `15:05` | `15:05` |
| `{when, date, date and time}` | `12/9/2026, 3:05 PM` | `09/12/2026 15:05` | `2026/12/9 15:05` |
| `{price, currency, EUR}` with 4.5 | `€4.50` | `4,50 €` | `€4.50` |

Give a date as seconds since 1 January 1970, or as a table such as
`{ year = 2026, month = 12, day = 9, hour = 15 }`. Seconds are written in UTC.
For the player's own time, turn them into a table first:

```lua
local text = host.self:component("UiText")
text:set_values({ when = host.locale.date_parts(seconds, "local") })
```

Outside a string use `host.locale.date(seconds, "long", "local")` and
`host.locale.currency(4.5, "EUR")`. Nothing converts between currencies; the
code only chooses the symbol and the decimals. The rules, rounding and the
source of the tables are in the [Lua API](../LUA-API.md#dates-and-times).
Nobody who reads all 22 languages has checked them, so have a reader look at
the ones you ship.

To put a player's typed text into `set_text` on a Text with **Rich Text** on,
pass it through `host.locale.escape` first so a `<` in it stays a character.

## Show Japanese, Chinese, Korean and other scripts

The built-in font has Latin, Greek and Cyrillic letters. For Japanese,
Chinese, Korean or other scripts, put a `.ttf`, `.otf` or `.ttc` font file
in Assets and add it under **Game Fonts** with **Add Font**. Game text uses
the listed fonts in order: a character the first font lacks comes from the
next, then from the built-in font. The Game view uses the list as soon as it
changes, and Build packs the files into the game. A project lists at most 8
fonts. A file that is not a usable font is named on the page and left out,
and Build refuses it. Check a font's license before you ship it. No font is
bundled, so the sample's Japanese column shows boxes until you add one.

## Show Arabic, Hebrew and other right-to-left languages

Open the [right-to-left sample](../../examples/content/right-to-left/README.md)
for a menu in English, Arabic and Hebrew.

1. Add a column named with the language's tag, such as `ar`, `he`, `fa` or
   `ur`, and type or paste its translations.
2. Add a font with its letters under **Game Fonts**. The built-in font has
   none of them.
3. Select the **Canvas** and turn on **Mirror for Right-to-Left** to turn the
   whole menu round in such a language.

Letters join, words run from the right, and Latin names and numbers between
them run from the left, by the Unicode Bidirectional Algorithm. Long text
wraps in reading order. A word stays joined where a Rich Text colour, size or
slant changes inside it.

Which way a language reads comes from its tag. For a column whose name is
not a tag, such as `Arabic`, or to overrule it, open **Language Directions**
on the Localization page and choose **Left to Right** or **Right to Left**.
While no language is shown, each paragraph starts on the side of its first
letter.

A Text keeps its **Horizontal** alignment. Choose **Language Start** to
start its lines at the left, or at the right in a right-to-left language.

**Mirror for Right-to-Left** is off until you turn it on for a Canvas. While
the shown language reads from right to left:

- anchors, positions and each **Layout Group** change sides, so a row starts at
  the right and scrolls to the left, and a column's scroll bar is on the left;
- a Text's **Left** and **Right**, a Slider's direction and an Image's fill
  direction change sides;
- pictures, the check mark of a Toggle and the order of children stay as they
  are, and so does an object a script places with `set_screen_position`;
- a script reads and writes the authored positions, and the Canvas shows them
  mirrored. **Edit Canvas** shows the authored layout.

An Input Field and a Dropdown start at the right in a right-to-left
language, on any Canvas. In a line of mixed text:

- Left and Right move the caret one character that way on the screen.
- Home goes to where the line starts and End to where it ends, which for a
  right-to-left line are its right and its left.
- Backspace and Delete take the character before and after the caret in
  reading order. Ctrl+Left and Ctrl+Right move a word toward the line's start
  or end, whichever is on that side.
- A selection is a stretch of the text in reading order, so it can show as
  more than one box.

Values in a string, such as `{name}` or `{count, number}`, and prompts
such as `{action:jump}` keep their own order. For this the text from
`host.locale.format` holds two invisible characters around each value when
the string has right-to-left letters.

The table and the Inspector show such text as the game draws it on an
**In Game** row under its field, once it is entered. They say so when no Game
Font has the letters.

No reader of these languages has checked the result. Have one look at your
game before you ship it.

## Work with an AI app

An AI app can read and edit the table with two commands in `rot_tools`, in
the same Undo history as your own edits:

- `project_localization_inspect` reads the languages, the default and
  fallback language, the Game view's `preview_language` (`null` for
  Project Start), and the keys a page at a time. Give `key` for one
  key's translations, or `key` and `language` for one cell. It returns the
  guards the edit command needs. Give `check` (a row number, `0` first)
  with `limit` to read the Check list a page at a time; `next_check` is the
  next page's row, and `0` reads Scenes in Build again when a file changed.
  `scenes_read`, `scenes_total` and `complete` show progress.
- `project_localization_edit` adds a language, adds a key, sets a
  translation or clears one. Pass the session, revision and table identity
  that inspect returned, so an edit made in the editor meanwhile is not
  overwritten. An empty text clears the translation.

The default language, fallback language, font list and language directions are set through
`project_player_edit` in its `localization` object. See
[Work with an AI app](ai.md) for connecting an app.

## Limits

- The Scene view always shows a Text's authored text; only the Game view
  previews a language. The preview cannot be changed during Play or set
  through MCP, and it shows no values for places or plural forms.
- Test: Long Text lengthens strings from the table only; a Text with no key
  and text a script writes stay as they are.
- macOS reads the same variables as Linux and remains untested.
- Text is not written from top to bottom, and Thai, Lao, Khmer and Burmese,
  which need a dictionary to find where words end, wrap at a space or, when
  a line has none, inside a word.
- The field you type in on the Localization page or in the Inspector can show
  a mixed line in another order; its **In Game** row is right. The first
  letters typed into an empty Inspector field show as boxes until entered.
- Text drawn with the older HUD, debug text and names in the editor's own
  lists are not put in right-to-left order. The editor's lists show boxes for
  these letters.
- Numbers use Western digits and `-` in every language, and a duration uses
  `:`. Dates use the Gregorian calendar.
- A region has no rules of its own, except Portugal's: `en-GB` writes dates
  as `en` does, month first.
- On Windows, `"local"` uses the computer's offset from UTC now for every
  date, so one on the other side of a clock change is an hour off.
- The built-in font lacks some signs for money: ₩, ₪, ₫, ₱, ₽, ₺ and ฿.
  Arabic, Thai, Chinese, Japanese and Korean month and day words need a font
  under **Game Fonts**, as the rest of their text does.
- Fonts are one list for the whole game, not one per language. With Game
  Fonts listed, Latin text also draws in the first listed font.
- The table of pictures and sounds cannot be edited through MCP; an AI app
  can read its problems in the Check list.
- The whole-number plural rules for 22 languages were checked against
  [Unicode CLDR 49](https://www.unicode.org/cldr/charts/49/supplemental/language_plural_rules.html).
  Vietnamese uses `one` for 0 and 1. The Portuguese rule for 0 depends on
  the locale. A string taken from the fallback language uses the shown
  language's plural rules.
