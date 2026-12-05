# P5B-AI-BUILD-READINESS — Check before requesting a build

**Outcome.** An approved Linux app can check whether Rot will accept a
Build request. It can tell the creator which prerequisite comes first,
then return to the request when the scene is ready.

**Why.** The stock Two Rooms trial read Build as idle before and after
an unsaved edit. Only a submitted request gave the actionable
“Save the open scene before requesting a build” refusal. The current
prerequisite belongs beside the current or previous Build result.

**Facts checked at `09732873`.**

- `creation_export_inspect` is read-only. It already reports Build state,
  startup context and any warnings from the last published build.
- `component_build_review.rs` checks the request slot, editor activity,
  saved scene, first asset import and project availability before staging.
  The creator's Review action uses the same editor prerequisites.
- The comprehensive build capture checks saved scenes and assets and can
  acquire a publication lock and repair prefab metadata. It belongs to
  the actual Build path. This check reports the request gate.

**Do, in order.**

1. Reuse the request slot and editor prerequisite checks to return a
   Linux `request_readiness` object from `creation_export_inspect`.
   Use `state: "available"` or `state: "blocked"` with a `reason` that
   carries the same code and message the request would return. Keep
   guard order, creator review and Windows inspection behavior.
2. Cover a saved scene, an unsaved scene, the first asset import and a
   pending review. Check that an inspection leaves files, the request
   slot and the current or previous build result untouched. Keep stale
   session, scene and asset guard checks in the actual submit path.
3. Update the hidden tool description and AI Build guide. Explain when
   to check this result, then use startup and scene listing to check
   what is selected. Read warning lines in the published receipt.
4. Ask a real docked or external app to check a disposable project with
   an unsaved edit. The app should identify Save from the read-only
   result. Save in the editor, open a fresh turn and verify availability.
   Submit one ordinary reviewed request, choose the destination as the
   creator, and verify a published build with one saved scene outside
   Scenes in Build. The app should read the warning from that receipt.

**Done when.** Build inspection reports the same prerequisites as a new
request. A real app can explain and verify the Save handoff. The creator
still reviews the request and chooses the destination. The finished
receipt still exposes the excluded scene warning.

**Sample.** Disposable Two Rooms with a saved Landing scene outside
Scenes in Build.
