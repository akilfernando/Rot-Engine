# P5B-AI-OBJECT-HANDOFF — Show the exact edited object in Hierarchy

**Outcome.** After editing a scene object, an approved app can offer
**Show in Hierarchy**. The creator chooses when to select the object
and inspect it, including when several objects have the same name.

**Facts on `805510e4`.** The Graphics Settings trial changed the Low
button's script while the Inspector still showed Camera. `scene_inspect`
reports stable object IDs and the current selection. MCP has no current
scene selection command. The existing asset handoff in
`component_asset_handoff.rs` validates the approved peer and current document
identity, presents an offer in Agent and AI Connection, and changes
selection after a creator click. The existing `select_and_reveal_hierarchy`
path opens the target's ancestors and scrolls to its row.

**Do, in order.**

1. Run the plain request on the current adapter in a disposable
   Graphics Settings project. Add an unrelated root object also named
   Low to the fixture, select it and collapse Menu before the turn.
   Record the authored diff and the selection after the reply.
2. Add `scene_object_reveal_request` behind `rot_tools`. Accept one
   object ID from `scene_inspect` and the current scene guards. Reuse
   the existing creator handoff state and approval lifecycle where
   possible. Report the target and an awaiting-creator result. Show
   the object's hierarchy path when needed to distinguish names.
   Keep the 34-tool advertised response below its cap.
3. Present **Show in Hierarchy** and **Dismiss** in Agent and AI
   Connection. Enable the action when ordinary Hierarchy selection
   can proceed. Use the existing reveal path for the exact object.
   Preserve the creator's scene, assets and live view while the offer
   waits. Withdraw an offer when its scene, revision or authority
   changes. Keep the existing Show in Assets behavior.
4. Repeat the same plain request through a fresh docked turn. Verify
   the selected decoy remains until the click, the click opens Menu and
   selects the actual Low button, and the script value is inspectable.
   Verify Dismiss, deletion or scene switch, old-peer refusal, an
   approved external app's offer, keyboard use and ordinary Undo.
   Run the gate and update the Agent guide.

**Sample.** In [Graphics Settings](../../examples/content/graphics-settings/README.md),
ask the app to make the Low button apply Medium through its existing
script setting and let the creator inspect the exact button in Rot.
Keep the label, other buttons and unrelated assets intact. Save the
change before asking for the handoff so one offer tests one revision.

**Done when.** One creator action selects the edited button in the
normal Hierarchy and Inspector. The same-name decoy stays unchanged,
and the scene's edit still uses the ordinary Undo history.
