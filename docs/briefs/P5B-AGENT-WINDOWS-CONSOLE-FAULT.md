# P5B-AGENT-WINDOWS-CONSOLE-FAULT

**Outcome.** A Windows creator can choose Draft in Agent on a project Lua
runtime error and ask about that exact fault from the dock.

**Why.** Windows Agent now supports the create, edit, preview and Build
flow. When a scene fails in Play, the creator needs to bring its exact
diagnostic into the conversation without transcribing the Console.

**Facts.** Linux captures Console fault provenance from the authored Play
run, scene and registered asset digest. It shows an editable request with
a removable fault reference. Source change and document retirement are
checked before sending. Windows already logs Lua diagnostics with project
source data, but the authored fault binding and Agent handoff are gated
to Linux. Windows supports runtime diagnostic readback. Reviewed Lua
source changes are a separate capability.

**Do.** Share the existing authored-run provenance and selected fault
handoff on Windows. Keep the Console action passive until the creator
sends. Use the same source and document checks before provider launch.
Give Windows a diagnostic reference suited to its available tools.
Keep live fault data out of saved or sibling conversations. Update the
Agent guide and extend native verification.

**Done when.**

- A Windows creator selects one Lua fault, opens its draft and can remove
  the fault without losing the draft. An explicit Send shares only that
  fault's bounded message, source identity and line and requires the
  ordinary one-time project approval for a tool call.
- A stale source or a different document cannot send the attachment.
  Original authored files match after the trial. Linux continues to
  handle the existing diagnostics and review handoff.
- Focused provenance tests, the local gate and hosted Linux and Windows
  checks pass. Inspect the native Windows evidence and record its provider.

**Not now.** Windows Lua source proposals, extra Console actions,
automatic sending or changing asset persistence.

**Sample.** A disposable Button Counter copy with a failing Marker Lua
callback. Use the stock fixture adapter and native Console selection.
