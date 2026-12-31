# The script debugger on a running build

Package P5B-313. The agent chose what follows, except that a stop freezes the
game's window, which the brief settled.

- **Link.** The debugger uses the Profiler's private link and its request and
  answer form; the hello says whether the game offers it. So it can attach
  only while the game's Profiler is on, and turning that off lets the game go.
- **Who offers it.** Only a build made as a Development Build. `--development`
  on a release build opens the Profiler's link but not the debugger.
- **A stop as text.** The stop is JSON with integers as text, so none loses
  digits, sent in parts of 11 KiB, at most 1 MiB. Watches are read from the
  editor's copy.
- **Breakpoints by path and hash.** The editor names a file by its project
  path and the SHA-256 of its Lua. The game finds it under each scene's own
  name, so breakpoints outlive scene loads. Another hash means no stop, and
  the pane says **Changed since this build**.
- **One editor at a time.** A second one is refused with a message.
- **Letting go.** The editor asks every 50 ms on a thread of its own. After
  1.8 seconds of silence, or a closed connection, the game takes its
  breakpoints off and goes on.
- **A paused game** draws no frames. The game's port asks its window for one
  when an attach or detach is due; otherwise the window rests.
- **Past the end of a callback** a step pauses the game between two ticks, as
  in Play. Only Continue goes on from there.
- **Apart from Play.** The game's stop never enters `RuntimeUi`: the dock, the
  Visual Script window and the MCP tools show the editor's own Play. Starting
  Play detaches; opening another scene of the project does not.
- **The Profiler** does not mark the frame a stop made long.
