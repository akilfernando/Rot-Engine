# P5B-AI-WINDOWS-SCENE-CREATE

**Outcome.** From a Windows Agent turn or approved external app, a creator
can review a proposed new room, choose its name and create it in the
current project through the native New Scene dialog.

**Why.** The Windows dock can edit an open scene, show the result and
return to a saved room. A growing project also needs to add a second room
with the same creator control as the manual editor.

**Facts.** The adapter already routes `project_scene_create_request`.
`nonvisual.rs` accepts this request on Linux and rejects it on Windows.
`component_scene_request.rs` already uses the same origin, document epoch,
revision and local admission checks for opening and creating scenes.
The native `component_new_scene.rs` pipeline validates names, creates the
authored empty scene through project publication and revokes old editing
access on document replacement. The manual Windows New Scene uses it.

**Do.** Enable the existing proposal, review and keyboard guard on
Windows. Reuse native New Scene publication and the existing response.
Extend the private native smoke to exercise the Windows dock path using
the stock adapter. Update the creator guide.

**Done when.**

- A Windows Agent turn requests a scene after Allow Once. The proposal
  and opening its review leave the project files untouched. Dismiss or
  Cancel leaves the existing scene open. A stale or withdrawn request
  cannot start creation.
- The creator can rename the proposal and confirm. The new exact sibling
  opens with the normal camera and sun, and another turn needs fresh
  approval. Existing authored files match. A conflicting destination is
  refused by the normal New Scene path.
- Focused editor tests, the local gate and hosted Linux and Windows checks
  pass. Inspect the Windows evidence and record the provider used.

**Not now.** Changing the on-disk format, new approval options, creating
a new project or changing conversation storage.

**Sample.** Button Counter. Propose a new room, rename it Landing in the
review and confirm it through New Scene.
