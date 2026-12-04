# P5B-AGENT-REPLY — Format inline text in Agent replies

**Outcome.** A creator can scan emphasized values and recognize tool or
property names in a completed docked Agent reply, even in a narrow dock.

**Why.** The Two Rooms and Basalt Pass trials showed literal backticks
and emphasis markers in useful replies. The same issue was visible when
reading the Play Check and Build results.

**Facts checked at `775a820f`.**

- On Linux, `scene_editor/agent_panel.rs` draws each reply as one egui
  label. It bounds reply text at 6,000 characters. It sends the original
  text of recent completed turns as context.
- The Agent transcript already provides ordinary text selection and
  wrapping for the dock. egui can draw mixed typography in one label.
- Reply text comes from a provider process and may contain project data.
  Treat it as display text, including URLs and HTML.

**Do, in order.**

1. Check a real completed reply from a Basalt Pass or Two Rooms trial.
   Use the same dock width for the after screenshot.
2. Format emphasis, strong emphasis and inline code in completed replies.
   Use source offsets from a CommonMark parser to leave all other text in
   place, including fenced code, line breaks, links and markup outside the
   supported styles. Use the existing egui style and one wrapping label.
   Prepare the display once per completed reply. Keep the raw reply for
   later turns.
3. Add focused tests with nested styles, Unicode and literal or incomplete
   markup. Check that URLs and HTML stay plain display text and that a
   later turn still gets the original reply.
4. Try a signed-in docked Codex reply with a tool or property name and an
   emphasized value. At narrow width verify wrapping, selection and Stop
   and Send reachability. Capture the display and verify the ordinary
   approval and tool path when the prompt reads the scene.

**Done when.** The example reply shows recognizable emphasis and code
with no raw inline delimiters, wraps under the provider name and leaves
the composer reachable. Parsing and context tests pass. Provider output
can only change reply typography.

**Not now.** Interactive links, images, full Markdown layouts, composer
formatting, provider or permission changes.

**Sample.** Basalt Pass, or a disposable Basic 3D copy.
