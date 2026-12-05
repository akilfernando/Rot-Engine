# P5B-AGENT-REPLY-TABLES — Read comparison tables in Agent

**Outcome.** A creator can read an agent's comparison table in the dock,
including long project paths. Table text stays selectable alongside the
reply's explanation and code.

**Facts on `02bddded`.** Completed replies use
`agent_panel/reply.rs`. Its CommonMark parser formats inline spans and
closed code fences into a selectable label. It leaves Markdown table
delimiters visible, as recorded in the asset lookup trial follow-up.
Running and stopped replies use their plain text path.

**Do, in order.**

1. Ask fresh docked Codex to compare the registered HUD texture and
   player Lua asset in disposable Canopy Crossing. Request a Markdown
   table with Asset, Kind and Project path, with inline code on the
   paths. Inspect the finished stock reply.
2. Reuse the existing reply parser and typography for recognized GFM
   tables in completed replies. Keep row and column order, inline code
   and surrounding text. Preserve literal pipes in prose, fenced code
   and incomplete table syntax. Fit ordinary tables in a compact dock.
   Give wider tables a usable overflow path and keep text selectable.
3. Repeat the real reply in the Linux editor and inspect compact and
   wider windows. Exercise Tab or keyboard scrolling as applicable.
   Check a header, several rows, long paths, and text before and after
   the table. Cover malformed or incomplete input and existing fenced
   code in focused checks. Update the Agent guide and run the gate.

**Sample.** Use [Canopy Crossing](../../examples/rot-platformer/README.md)
and the assets already referenced by its scene. Read through Rot's
connection and keep the scene and assets unchanged.

**Done when.** The same completed comparison reads as a table in Agent.
The creator can read each cell at a compact size and select the text.
The transcript retains its surrounding text and normal code formatting.
