# P5B-AI-BUILD-SCENES — Read Scenes in Build from a connected app

**Outcome.** Before proposing a link to another level, an approved app
can check whether the saved target appears in Scenes in Build and tell
the creator which room to add or move.

**Why.** The Two Rooms trial needed the creator to configure the build
list before an agent could author a playable transition. The scene
inventory could tell the agent that Atrium existed. It could not tell
the agent whether Atrium was listed for runtime scene loading.

**Facts checked at `9c28edc0`.**

- `project_scene_list` returns the saved sibling filenames and the
  Open, Startup and Start destination markers. Its listing identity
  protects pagination and the existing scene-open request.
- Project Settings → Build → Scenes in Build reads the ordered saved
  list through `Observation::play_scene_list`. The same method controls
  runtime scene loading. It validates names, IDs and duplicate entries.
- The native scene picker still lists files when project settings are
  unreadable. Build can include a default scene and referenced additive
  parts under its existing rules.

**Do, in order.**

1. Reuse the saved build catalog rules. Extend each
   `project_scene_list` row with `build_position`, a one-based slot in
   Scenes in Build or null for a saved sibling outside that list.
   Omit the field when the settings or ordered list are unreadable or
   invalid. Keep existing filenames, markers and page size.
2. Include the reported position and its availability in the listing
   identity. Refuse stale continuations after an add, remove or reorder.
   Keep creator control and the existing Open request rules.
3. Test configured order, excluded siblings, old settings with only a
   Startup Scene, invalid settings and stable paging. Keep the native
   scene picker usable when the build information is unavailable.
4. Use a disposable Two Rooms copy with a third saved scene. Let a real
   docked agent identify a missing target from the current build order.
   Add it and change the order through native Project Settings. Have a
   fresh turn read the new positions. Compare them with the saved native
   list and the two or three scenes actually packaged by Build.

**Done when.** A real connected app distinguishes a saved but unlisted
target from a configured one. It reads the updated order after the
creator changes it. Old listing continuations refuse, and the result
follows the same saved settings as the editor.

**Not now.** Editing build membership from MCP, predicting the additive
asset closure, changing Build packaging or adding new permissions.

**Sample.** Two Rooms plus its saved third room, Landing.
