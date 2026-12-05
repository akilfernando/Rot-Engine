# P5B-GUIDANCE-INDEX — Find authoring guides in Rot and MCP

**Outcome.** A creator and an AI app can find the same starting points
for movement, camera framing and lighting by describing what they want
to do. Each result gives a choice they can try and a check for Play.

**Facts on `5f70f8c1`.** The editor's Help menu opens the general guide.
`rot_tools list` lists the existing `topic:walk_controller`,
`topic:camera_framing` and `topic:harbor_bell_lighting`. The first and
last serve the owning guides. Camera framing serves the same examples
used by the Inspector. The [initial trials](../GUIDANCE-ROLLOUT.md#decisions-after-the-first-two-packages)
proved these routes in practice. The transport smoke advertised 34 tools
and 14,957 bytes under the 15,000-byte cap. Both the editor and adapter
already depend on `rot-support`.

**Do, in order.**

1. Reuse the three existing topics and their owning references. Add a
   shared index in `rot-support` with a stable topic name, revision,
   title, search terms, applicability, choice, scope and short check.
   Keep the tested values in their existing guide or camera definition.
   Show all entries for an empty search and no entries when nothing
   matches. Use the same bounded search in both clients.
2. Add a small native **Help → Authoring Guides** view with search,
   short results and the owning guide link. Open into search focus,
   make results and links reachable by keyboard, and close on Escape.
   Show enough information to choose a route with AI disconnected.
   Follow the normal editor command and guide-link conventions.
3. Index the entries through the existing `rot_tools` listing and a
   read-only `topic:authoring_guides` description with optional query.
   Preserve all three detail topics and their result formats. Give a
   caller the matching short entries and exact detail topic names.
   Index reads require no project approval and grant no edit authority.
   Keep the top-level tool list under 15,000 bytes.
4. Test the same searches in a native editor and the adapter, including
   case, multiple terms, empty and unknown queries. Verify keyboard
   focus, compact layout, an editor with AI disabled and that queries
   leave the project untouched. Compare a fresh client's response to a
   plain movement-and-camera request before and after the index. Count
   calls, useful choices and any irrelevant matches. Keep both raw
   measurements when the old route already found the same answer.

**Done when.** The two surfaces find the same stable entries, a creator
can choose a guide and continue in the existing editor, and a real app
can discover its applicable detail without changing the project.

**Sample.** [Cart Course](../../examples/content/chase-camera/README.md),
with the [Walk Controller](../guide/walk-controller.md) and
[Harbor Bell](../guide/harbor-bell-lighting.md) as additional search cases.
Use ordinary editor actions if trying values. Keep gallery, application,
project overrides and additional guidance entries for later evidence.
