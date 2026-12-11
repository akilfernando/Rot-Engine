# P5B-AGENT-WINDOWS-SCENE-CONTINUITY

**Outcome.** A Windows creator can switch between saved scenes in one
project and return to each scene's Agent draft, recent replies and latest
Game capture during the same editor session.

**Why.** Agent already edits and previews a scene on Windows. A creator
working on another room needs to resume the conversation they left behind
and see which room it belongs to.

**Facts.** `scene_editor.rs::prepare_document` restores an in-memory
conversation only on Linux. It uses a reviewed `ScenePin` from Project
Scenes or AI Connection. Project identity and direct sibling checks and
the clean saved revision pin already work on Windows. Linux
`agent_panel/conversation.rs` limits memory to 16 other scenes and keys it
by file, scene ID and saved-file digest. It retires an active turn on
departure. That file also contains separate Linux-only disk storage.

**Do.** Share the existing in-memory scene handoff with Windows. Keep the
same project and saved revision checks and use the existing provider and
approval lifecycle. Reuse the completed Game attachment in memory. Update
the scene-switch passage in the Agent guide. Extend the native Button
Counter smoke to check Counter and Tally under separate turns with the
stock adapter and private provider.

**Done when.**

- A creator sees the correct draft, completed reply and Game image on
  returning to a saved scene in the same project. Another scene starts
  without that material and retains its own draft. A changed saved
  revision cannot inherit the earlier transcript.
- Leaving ends access for the previous active turn. A stopped request
  can return without its incomplete output or capture. A fresh turn
  requires fresh approval. The two sample scene files and assets match.
- The focused scene and capture tests, local gate and hosted Linux and
  Windows checks pass. Inspect the native Windows session evidence.

**Not now.** Windows disk persistence, new provider support, other
projects, new assets and Prefab Mode.

**Sample.** Button Counter's Counter and Tally saved scenes.
