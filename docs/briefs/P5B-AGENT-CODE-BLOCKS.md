# P5B-AGENT-CODE-BLOCKS — Read code in the Agent dock

**Outcome.** A creator can read and select code and JSON snippets in
the Agent dock at narrow and wide widths.

**Why.** In the Two Rooms build-order trial, Codex returned a fenced JSON
snippet. The panel showed the fence lines alongside the snippet, and
it used the same text style as the surrounding explanation.

**Facts checked at `ae3a570b`.**

- The in-editor Agent caches `FormattedReply` on successful completion.
  Streaming, stopped and failed replies use their plain text.
- The inline formatter already uses the CommonMark parser's source
  offsets and can display code in the shared monospace style. The
  transcript has one vertical scroll area above the composer.
- Rot stores the original provider reply separately for the next turn.

**Do, in order.**

1. Recognize closed top-level CommonMark code fences in a completed
   reply. Give their content the existing code style. Preserve code
   whitespace and prose separation. Keep the reply selectable across
   prose and code, and wrap long lines within the dock.
2. Keep incomplete fences and unsupported markup readable as text.
   Links stay inert. Reuse the cached formatting pass and keep the
   original reply in conversation context.
3. Test closed backtick and tilde fences, Unicode, indentation, blank
   lines, inline formatting beside a block and unterminated fences.
   Verify that a block-only reply gets formatting.
4. Use a real docked client to report a JSON or Lua snippet beside prose.
   Inspect a narrow and a wider Linux editor window. Check wrapped code,
   visible composer, transcript scrolling and available text selection.
   Compare against the captured build-order reply.

**Done when.** Real provider code is legible in the dock, its copied or
selected text keeps the snippet content, and the bounded reply and raw
context tests pass. The renderer adds no permanent controls.

**Not now.** Syntax coloring, link actions, external Markdown, or
formatting while a reply streams.

**Sample.** A read-only Agent turn in the disposable Two Rooms project.
