# P5B-AI-COMPONENT-EDIT-GUIDE — Find the fields for a component edit

**Outcome.** A creator can ask an AI app to change a script's text
setting, and the app can find the exact fields for that edit. The
advertised tool list leaves more room for future editor operations.

**Facts on `c512b6f6`.** `scene_components_edit` advertises a single
shape made from all edit variants. The advertised `value` accepts a
number, Boolean, number array or null. The adapter also accepts strings
for `set_script_text` and `set_script_reference`, and string arrays for
`set_script_text_list`. Writes still use the editor's existing
validation and approval path. The full `rot_tools describe` reply has
the separate variants. The current wire response for `tools/list` is
14,997 bytes for 34 tools, with a 15,000-byte cap.

**Do, in order.**

1. Save the current advertised and full schemas. Check a valid script
   text and text list call against both. Compare a fresh real client
   on the plain sample request before and after the change. Retain the
   counts of useful reads, refused calls, edits and response bytes.
2. Keep a compact advertised component edit shape and all operation
   names. Describe common arguments with types that admit all valid
   existing calls. Reuse the full schema for detailed instructions
   instead of repeating the nested component fields in `tools/list`.
3. Let `rot_tools describe scene_components_edit` accept an optional
   `arguments.operation`. Return the exact shape for that operation
   with the existing scene and asset guard fields. Derive it from the
   full schema, including the shared add and replace branch. An
   unfiltered description keeps its full reply. Invalid selectors get
   an actionable refusal. The lookup works without project access.
4. Check all operation names, exact typing for text and text lists,
   tile edit fields, and the before-and-after advertised byte counts.
   Verify that guarded writes, validation failures, Save and Undo
   still use the ordinary paths. Document the describe option.

**Done when.** The advertised shape admits the valid sample edits, one
operation description names its exact fields, and the same creator
request produces the intended saved value through a real AI app. The
existing broad description and write path remain available.

**Sample.** In a disposable [Graphics Settings](../../examples/content/graphics-settings/README.md)
project, ask an app to make the **Low** button apply **Medium** quality
by changing its existing script setting. Keep the visible label and
other buttons as they are, then save. The expected change is the text
property `level` on `low-script`. Verify the original is restored by
Undo and check the result in Play using a private user-data directory.
