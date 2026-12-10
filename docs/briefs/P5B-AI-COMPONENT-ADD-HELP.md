# P5B-AI-COMPONENT-ADD-HELP — Show a direct Add in the component reference

## Outcome

An AI app that reads one component definition can form the ordinary
guarded Add using that response. A creator can make a mesh-free Collider
trigger without the app downloading every component edit.

## Why

In the previous focused Collider trial, Codex received a 3,052-byte
definition and still fetched the 46,748-byte unfiltered
`scene_components_edit` description before adding the trigger. The
reference already carries the required fields, defaults and valid values.

## Facts

- `crates/rot-mcp/src/tool_catalog.rs`, `describe_components`, returns
  one exact entry from the shared component catalog when
  `arguments.type` selects it. The unfiltered component reference is a
  separate response in the same function.
- `crates/rot-mcp/src/component_tools.rs`, `list` and `valid`, define
  the Add envelope and check the typed component. Add takes the target
  object ID, the new component ID, enabled flag and exact wire type.
  Applicable edits need the current scene and asset guards.
- The advertised instruction for `scene_components_edit` already names
  the operation selector. The route is a direct advertised tool.

## Do

1. Capture byte counts for the unfiltered catalog, Collider reference and
   unfiltered edit description. Try a plain request through the existing
   adapter with a fresh real client and a disposable project.
2. Include the direct Add tool and a labeled argument template in a
   successful focused component reference. Insert the chosen wire type.
   Point to the required component fields already in that reply and
   explain where to get the current scene and applicable asset guards.
   Keep the full component reference and both edit descriptions intact.
3. Point tool discovery toward the focused Add and retain the operation
   selector guidance for other edits. Keep the 34 advertised tools and
   the 15,000-byte cap. Update the creator guide's light and trigger case.

## Done when

- The focused reference is available before approval and its component
  definition matches the full one. Check invalid selectors, exact Add
  envelope, scene and asset guards, advertised tool count and bytes.
  The ordinary guarded Add route still uses the same validation.
- Compare fresh baseline and candidate turns on the same request with
  real Codex and Claude Code where available. Count description bytes,
  refusals and successful edits. Verify an exact saved mesh-free sensor
  with half extents [1, 1, 0.5] and offset [0, 1, 0] in the disposable
  scene, and exercise the native Inspector or Undo without an AI app.
- Run the affected local and hosted checks. Record any retained full
  schema fetch or extra tool call from the candidate.

## Not now

New mutating tools, provider-specific schema paths, changing project
approval, separate per-component edit validators or removing the full
references.

Sample: Basic 3D, an empty Gate Trigger object and a Box Collider sensor.
