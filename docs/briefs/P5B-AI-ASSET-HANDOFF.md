# P5B-AI-ASSET-HANDOFF — Show the creator the asset to edit

**Outcome.** An approved app can offer a registered asset as a handoff.
The creator can show it in Assets with one click from the Agent pane.
An external app can leave the same handoff in AI Connection.

**Observed on `13c740c1`.** In Step Practice, docked Codex found the
Visual Script on Cube and told the creator to find Step Right in Assets.
The project was left unchanged and there was no native handoff button.
The editor's existing Mesh Inspector reveal uses `AssetBrowser::reveal`
to select an exact row and scroll and focus it in its folder.

**Do, in order.**

1. Add `asset_reveal_request` to `rot_tools` on the local AI route.
   Take the exact registered asset ID, scene guards and catalog revision
   from `asset_entry_inspect`. Stage one pending selection request with
   the app and current document. Return where the creator can accept it.
   Never change a pane, selection, authored data or Play state on receipt.
2. Show the asset's name and an explicit **Show in Assets** action with
   **Dismiss**. Use the docked Agent pane and the existing AI Connection
   controls. Reuse Asset Browser reveal and Assets pane activation when
   the creator clicks. Recheck the document, accepted catalog and app
   before revealing. Reject stale targets and withdraw on an explicit
   disconnect, Stop or project change. A successfully finished docked
   turn may leave its handoff for the creator. Only the creator changes
   selection.
3. Repeat the plain docked Codex request. Start with one hierarchy object
   selected and another asset visible. Check that the request keeps the
   current selection until the creator clicks. Reveal Step Right by
   registered ID, show its folder and open the graph through the ordinary
   Inspector control. Confirm the same scene stays open and the source
   and scene bytes are unchanged. Try Dismiss, a stale catalog and the
   normal external MCP and Undo smoke. Update the guidance where agents
   look up and hand back assets.

**Done when.** The creator can get from a completed docked turn to the
editable registered asset in the existing editor, and abandoned or stale
requests cannot select another item. Verify this in the Linux editor.

**Not now.** Automatic source opening, arbitrary file paths, OS focus or
file manager actions, new trust settings, or asset edits.

**Sample.** A disposable Basic 3D Step Practice project with the Space-bound
Step Right Visual Script from the first-mechanic trial. Use an additional
asset with a similar name to distinguish exact project rows in the checks.
