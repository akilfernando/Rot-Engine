# P5B-AI-WINDOWS-SCENE-OPEN — Continue in another saved Windows scene

## Outcome

An approved app asks to open a saved scene from the current project.
In Windows AI Connection the creator sees the exact filename and can
dismiss it or open it through the normal unsaved-scene choices. A new
one-time approval is needed to work in the new document.

## Facts

- `project_scene_list` already lists saved Windows scenes from
  `ProjectDirectory::scene_rows` with a listing ID and scene guards.
  The Linux open request refreshes that list and pins the exact row.
- `ScenePin` and the manual picker already check file and project
  identity on Windows. The Linux requested-open path reads the current
  format through the pinned handle and avoids legacy migration.
- `component_scene_request.rs` holds pending requests and the separate
  request to create a scene. The creator's click uses the existing
  consent and authority locks before it hands over to the native picker.
- The Windows AI session smoke already verifies isolated approvals,
  explicit disconnect, exact handoff and creator-reviewed graph changes.
  Button Counter has `counter.scene.json` and `tally.scene.json`.

## Do

1. Enable the saved-scene open action, polling and review in Windows
   AI Connection. Keep the proposed New Scene route Linux-only. Reuse
   the existing listing, requested picker, stale-file and document guards
   and the native unsaved-scene choices. Preserve existing MCP schemas.
2. Verify that origin disconnect or app revocation withdraws a pending
   request. The creator keeps control once the picker accepts the click.
   The document replacement must retire the old endpoint and old peer
   grants before the next scene is editable by an app.
3. Extend the private hosted Windows smoke with a disposable two-scene
   project. Check that staging and Dismiss keep the current scene.
   Verify Cancel on a dirty scene and refusal when the exact saved
   target changed after staging. Open the original resolved target,
   verify the old binding has no authority and that fresh Allow Once
   reads the new scene. Compare saved files for the tested actions.
4. Run the Linux scene-request regressions, the portable picker cases
   on Windows and both exact hosted gates. Get an independent review of
   the Windows file identity and consent lifecycle. Update the guide.

## Done when

- Hosted Windows preserves the current document until creator
  confirmation, opens only the exact listed target and can reconnect
  to it through the stock adapter.
- Dismiss, dirty-scene Cancel and a replaced target preserve the open
  document. The normal Linux behavior and existing Windows picker pass.

## Not now

Windows New Scene requests, file migration, automatic approval, or a
new project picker.

Sample is a disposable copy of Button Counter or the smallest existing
two-scene project used by the hosted smoke.
