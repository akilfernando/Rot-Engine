# Localization

Open [menu.scene.json](menu.scene.json) and press **Play**. The menu starts in
the player's language when [strings.csv](strings.csv) has a column for it,
and otherwise in English. The Toggle switches between English and French, and
the choice is remembered for the next launch. The table also has a Japanese
column; add a font under **Game Fonts** to see it drawn.

Open **Edit → Project Settings…** and the **Localization** page to edit the
table. `Assets/languages.lua` follows the Toggle and gives values to the name
and coin-count Texts.

The guide page [Translate the game](../../../docs/guide/localization.md)
explains each step.
