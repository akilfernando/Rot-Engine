# P5B-AI-LUA-LIST-EDIT-GUIDANCE — Find the edit for a Lua list setting

**Outcome.** An AI app can find the right edit for an existing Script list
from component inspection. The creator can change the same list in the
Inspector and keep using ordinary Undo.

**Why.** A creator tuning a route should be able to ask for a stop order in
plain words. In the stock Waypoints turn, docked Codex made the correct
change but used 13 calls and received 193,189 response bytes. It fetched
two broad component edit schemas (44,296 bytes each), and its attempt to
describe component inspection was refused. The broad reads came before
its exact Script inspection.

**Facts on `4460d823`.** `scene_components_inspect` with only an object ID
lists component IDs. Passing the exact file-backed Script component ID
returns `script_properties` with declared type, effective value and
override state. It also returns general instructions for list settings.
`rot_tools` can describe one `scene_components_edit` operation using
`arguments.operation`. Component inspection is directly advertised, and
its describe call through `rot_tools` is currently refused.

**Do, in order.**

1. Keep the successful stock Waypoints turn as the baseline. Use the same
   plain request, complete disposable sample and fresh Allow Once for the
   candidate.
2. Point the advertised inspection and edit descriptions to the exact
   Script component for Lua property edits. Let `rot_tools describe` serve
   the existing read-only `scene_components_inspect` definition. Keep the
   direct call route and the advertised tool set.
3. In exact inspection, give each declared list setting its specific
   edit operation. Text lists use `set_script_text_list`, number lists
   use `set_script_number`, and reference lists use `set_script_reference`
   with their existing reference kind. Show how to describe the single
   operation. Fetch declarations only on the existing exact-detail path.
   Preserve defaults, overrides, revision checks and edits.
4. Run focused checks for text, number and each supported reference kind.
   Verify the inspect description works without project access, and
   check the advertised response still fits the byte cap. Repeat the same
   Waypoints request in docked Codex. Measure calls, response bytes, broad
   and focused descriptions, and refusals. Read the result in the
   Inspector. Check Undo and ordinary editing with the agent disconnected.

**Sample.** Use [Waypoints](../../examples/content/waypoints/README.md).
Ask for West, North, East and South in the Walker's existing stops, with
the Lua file and every other setting left alone.

**Done when.** The exact Script reports the matching edit for its
declared list. The app can confirm that edit with one focused description
or use the route directly. The matched native trial preserves the Lua
source and every unrelated setting while applying the requested stop
order. Record the observed cost and any remaining discovery issue.

**Later.** Repeat with other client models and unrelated component types.
