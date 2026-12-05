# P5B-AGENT-CONVERSATION-SAVE — Save a conversation for reopening

**Outcome.** A creator can choose **Save Conversation** in Agent, close
Rot, and reopen the exact saved scene with its recent conversation and
unsent prompt. A later Agent turn still requires fresh project approval.

**Facts on `48a6ae1c`.** `agent_panel/conversation.rs` retains bounded
conversation text by filename, scene ID and saved digest. The live
Project Scenes switch transfers that cache in `restore_scene_conversation`.
Reopening through the Hub or a new process creates a fresh panel. Provider
turns are ephemeral and reconstruct context from the panel's recent text.

**Do, in order.**

1. In disposable Rot Yard, complete a docked turn in Lift Dock, type a
   follow-up draft, close Rot and reopen the same saved scene. Record
   what the stock panel restores. Use fresh approval for real turns.
2. Add Save Conversation and Forget Saved Conversation in Agent. Save
   the current settled text, provider and draft only when the creator
   chooses it and the scene is saved. Give an actionable reason if
   an edit or turn needs to finish. Reuse the existing snapshot, restore
   and context rules. Store one bounded text snapshot per scene in
   private local editor state. Bind it to the verified project folder
   identity, exact filename, scene ID and saved digest. Publish atomically.
3. Restore only a matching snapshot when the scene reopens. Prefer the
   newer conversation already in memory on a sibling switch. Give the
   creator feedback on save, failure and removal. Keep provider processes,
   access grants and image captures out of the saved conversation.
4. Test the creator path by keyboard. Reopen from the Hub and from a new
   process, finish the draft, and verify the agent recalls the earlier
   brief and reads the current scene after a new approval. Verify a
   second scene, a copied project, a changed scene, refusal of invalid
   stored data, and Forget. Confirm the scene and assets are unchanged
   by conversation actions. Run the gate and update the Agent guide.

**Sample.** In [Rot Yard](../../examples/rot-yard/README.md), use Lift Dock
and Riverside. Give Codex a short naming preference and ask it to find
the Sliding Gate. Leave an unsent follow-up for the same object. The name in the
brief and the name in the live project should be independently checkable.

**Done when.** The exact reopened scene shows the creator's saved text
and draft. A follow-up can use the text after new approval. A different
scene or project cannot load it, and forgetting removes the local record.
