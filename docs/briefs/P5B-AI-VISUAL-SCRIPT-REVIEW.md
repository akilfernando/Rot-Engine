# P5B-AI-VISUAL-SCRIPT-REVIEW — Review a Visual Script change

**Outcome.** An approved AI app proposes a change to an existing Visual
Script. The creator can read the source diff in Rot and choose whether
to apply it. A saved graph still runs in the editor and a relocated
player build.

**Observed on `e3c8d7fd`.** Given a plain request to make Button Counter
open its door on the fourth press and wait for review, docked Codex
found the current three-press condition. It reported that the editor's
review command only accepted Lua. No review appeared in AI Connection,
and the source, sidecar and scene were unchanged. Rot already exposes
guarded Visual Script reads and direct replacement.

**Do, in order.**

1. Add `visual_script_source_propose` to the existing `rot_tools` index
   and Visual Script topic. Use the exact registered asset ID and
   source digest from Visual Script inspection, and the current scene
   and asset guards. Allow the same whole-file and UTF-8 range edits.
   Reject invalid graphs before offering a review. Keep the existing
   direct replace operation for clients using it.
2. Use the existing source review and asset worker. Identify the Visual
   Script and initiating app in the diff. Let the creator close, discard
   or apply the proposal. Check document, catalog, source and permission
   again through the existing review and publication paths. Keep the
   saved graph and its asset ID untouched until the creator applies.
   Preserve the Lua review behavior and the ordinary Visual Script editor.
3. Give a fresh real docked client the same Button Counter request.
   Verify the proposed one-value change, no write before Apply, Discard
   or stale-source refusal, and the accepted source with the same ID.
   A separate approved connection reads the accepted graph. Replay the
   same inputs in the editor and a relocated Linux Development Build.
   Confirm three presses leave the door shut and the fourth raises it
   to the original height. Check the previous Lua path, invalid graph,
   approval and a normal MCP smoke. Update the Visual Script and AI
   guidance where the operation is documented.

**Done when.** A creator can review and apply the counting change in
Rot, and the same accepted graph opens and runs in the built game.

**Sample.** A disposable [Button Counter](../../examples/content/button-counter)
project. The existing local source review is the Linux scope.
