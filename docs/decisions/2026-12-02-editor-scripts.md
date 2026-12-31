# Editor scripts

2026-12-02. Agent design for P5B-68, from its brief. Not a change to how AI
apps are trusted.

**Context.** Unity's `[MenuItem]` scripts and Unreal's Editor Utilities let
a team add its own editor commands. Rot had no way to do this.

**Decision.**

- A project's `Editor/*.lua` files are project code. Each adds a command to
  the Tools menu and the palette. It runs only when the creator chooses it,
  on the editor's UI thread, never from a file watcher, Play or an AI app.
- A script has scene-editing authority and nothing else. Its environment is
  the gameplay sandbox (no `io`, `os`, `package`, `require`, `load`,
  `dofile` or `debug`) plus `print` and an `editor` table. `editor.call`
  reaches a closed list of 15 scene operations that AI apps also use; any
  other name is refused before dispatch. Nothing that writes a file, saves,
  imports, builds, plays or undoes is on the list.
- Limits: 10,000,000 instructions, 64 MiB, 1,024 calls per run. The
  instruction budget is the only stop for a loop.
- A run is one Undo step with origin Script, labelled with the script's
  name. A failed run is undone and leaves no history. Script edits are not
  AI edits and do not appear in AI Activity.
- `Editor/` is outside `Assets/`, so builds never include it.
- AI apps, the bridge, grants and `ai-apps.json` are unchanged. AI apps
  cannot list or run editor scripts.

**Amended (P5B-81, agent).** Files may declare `arguments` (a dialog, at
most 16, Script property types and limits) and `inspector` buttons (at
most 8). Both are data read once per file text; no Lua runs to draw them.
A changed file is reread, not run. Unjoinable runs are undone. Sandbox,
operations, budgets and the AI rule are unchanged.

**Amended 2026-12-08 (P5B-160, agent).** A `gizmos.draw` function runs
unchosen, in the Edit-mode Scene view only. Safe because it only draws: no
`editor` table, so no operation, selection or file; 1,000,000 instructions,
16 MiB and 16 lines per file per pass, 1,024 shapes in all; an error turns
it off until the file changes; View Presets → Script Gizmos turns it off.

**Amended 2026-12-29 (P5B-276, agent).** `rot-editor --run PROJECT
--script NAME` runs one named script on a saved scene with no window. The
rule stands: a script runs because a person chose it, here by typing its
name. Same loader, operations, limits and one-step result; only the named
file is read, and only `--save` keeps anything. Opening, building, testing,
importing and project settings cannot start it, and MCP has no tool, field
or message for it. An AI app that a person lets run shell commands could
type the command, as it could any program.

**Amended 2026-12-31 (P5B-312, agent, from its brief).** A file may also
declare `import` and `build`, which run without being chosen once a person
allows them for the project. See
[Import and build scripts](2026-12-31-import-and-build-scripts.md).

**Cost.** Opening a project from someone else and choosing one of its
Tools commands runs that project's code with the right to change the open
scene (which Undo and not saving reverse). It cannot touch files, processes
or the network. The guide tells creators to read scripts from projects they
did not write.
