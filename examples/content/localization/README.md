# Localization

Open [menu.scene.json](menu.scene.json) and press **Play**. The menu starts in
the player's language when [strings.csv](strings.csv) has a column for it,
and otherwise in English. The Toggle switches between English and French, and
the choice is remembered for the next launch. The table also has a Japanese
column; add a font under **Game Fonts** to see it drawn.

Choose **fr** in the Game view's **Language** menu to see the stopped menu in
French; the next Play starts in it. **Test: Long Text** shows every English
string longer and accented, to find text that would not fit. **Project
Start** goes back.

Open **Edit → Project Settings…** and the **Localization** page to edit the
table, and its **Check** list for text that still needs a key or a
translation. `Assets/languages.lua` follows the Toggle and gives values to
the name and coin-count Texts; the count is written with each language's
digit grouping, such as `1,250` and `1 250`.

## The sign

Open [sign.scene.json](sign.scene.json) and press **Play**. Tick **French**:
the sign's picture changes from OPEN to OUVERT, and the date and the price
under it are written the French way. **Play the greeting** plays three notes
in English and four in French; a greeting already playing finishes.
[localized-assets.csv](localized-assets.csv) names the French picture and
sound. Edit it under **Pictures and Sounds** on the same Localization page.

`Sign.png`, `SignFrench.png`, `Greeting.wav` and `GreetingFrench.wav` were
drawn and computed for this sample and are part of this repository.

The guide page [Translate the game](../../../docs/guide/localization.md)
explains each step.
