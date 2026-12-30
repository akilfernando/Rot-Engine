# Right to Left

Open `menu.scene.json` and press **Play**. Choose **العربية** (Arabic) or
**עברית** (Hebrew) in the list at the bottom of the panel: the words change,
the panel moves to the other side, and every row in it starts at the right.
Choose **English** to turn it back.

- [strings.csv](strings.csv) has the columns `en`, `ar` and `he`. The game
  knows from the tags `ar` and `he` that those languages read from right to
  left.
- The **Menu** Canvas has **Mirror for Right-to-Left** on. Its Texts have
  **Horizontal** set to **Language Start**.
- Type in the name box. A Latin name, an Arabic one and a number keep their
  own order in the welcome line.
- To see it without Play, choose a language in the Game view's **Language**
  menu.

**No reader of Arabic or Hebrew has checked these words.** They are short,
common menu words. Have a reader check your own before you ship them.

The fonts are Noto Sans Arabic and Noto Sans Hebrew, unchanged, under the SIL
Open Font License in `Assets/Fonts/OFL-Noto.txt`. `make_sample.py` writes the
scene, the table and the project file.
