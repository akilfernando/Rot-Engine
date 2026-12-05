# P5B-AGENT-SCENE-CONTINUITY — Resume Agent in a saved scene

**Outcome.** In one Linux editor session, a creator can visit a sibling
scene through Project Scenes and return to the recent Agent conversation
and unsent prompt for the saved scene they left. Each active scene has
its own conversation.

**Observed on `d4c7ba41`.** An approved docked Codex in Rot Yard’s Lift
Dock repeated the creator’s tuning brief name. The creator opened
Riverside through Project Scenes. Riverside showed no Lift conversation.
Returning to Lift also showed no conversation. A fresh approved Codex
turn read the right scene but said the brief was unavailable. The three
project files checked were unchanged.

**Do, in order.**

1. Transfer only bounded in-memory conversation snapshots after a
   verified Project Scenes replacement in the same captured project.
   Key each entry by exact saved filename, scene ID and saved digest.
   Restore what belonged to that saved revision and retire older entries
   for a changed file. Keep other saved scenes, local provider choice
   and unsent draft separate. Bound the number of remembered scenes
   with least-recently-used eviction. Keep the current turn limits.
2. Preserve completed conversation and stopped creator requests. Stop an
   active turn on the old document, recording its request as stopped.
   Use the existing authority retirement and fresh provider approval.
   Keep live processes, approvals, attachments and any queued send off
   the archive. A failed switch leaves the current draft and history.
3. Reset the prompt widget’s text undo state for each new document, even
   when the dock’s layout stays the same. Keep the host conversation
   unavailable in Prefab Mode while preserving it for the finished
   scene. Apply the prefab guard to receiving a queued send as well.
4. Use the normal A → B → A Project Scenes route with real docked Codex.
   Check separate transcript and draft state, fresh approval, and recall
   of the original Lift Dock brief after returning. Include a widget
   Undo/Redo regression, changed saved file, different project, active
   turn retirement, cache eviction and failure or cancellation of a
   switch. Keep both source scenes unchanged. Update the existing guide.

**Done when.** A new approved turn can continue the original brief
in the saved scene when the creator returns. Visiting a different scene,
editing a prefab or loading a different saved revision keeps its own
context and current authority.

**Later.** This is session memory for Project Scenes navigation.
Returning through the Hub, app restart and persisted conversations are
separate. Drafts for discarded unsaved scene edits need a separate rule.

**Sample.** A disposable Rot Yard copy, Lift Dock and Riverside.
