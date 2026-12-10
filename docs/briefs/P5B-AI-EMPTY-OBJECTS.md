# P5B-AI-EMPTY-OBJECTS — Create lights and triggers without a mesh

## Facts

- Canopy's docked Codex turn left a Cube Mesh Renderer on a Point Light.
  The creator removed it in the Inspector. A 2D authoring trial recorded
  the same detour on a collider-only ledge.
- Both `scene_create` and `scene_group_create` are advertised.
  `component_mcp.rs` makes a Cube when `scene_create` omits `primitive`.
  The same route makes a component-free object with `scene_group_create`
  when `member_ids` is absent. These share the native object insertion
  and Undo path in `component_workspace.rs`.
- `scene_components_edit` can add a Point Light or a Collider to the empty
  object. The command inventory can advertise this path without adding
  another tool. Existing primitive creation must keep its cube default.

## Steps

1. In fresh disposable projects, ask real clients for a point light, a
   box trigger and one ordinary cube. Record the creation route, calls,
   refusals, corrective removals and final components. Use plain requests
   without tool names or the workaround.
2. Compare the exposed tool descriptions, command search and existing guide
   with the trial. Make the component-free route visible where clients
   choose a creation command. Reuse the empty object and component edits.
3. Repeat the same requests with the same clients and check the objects in
   the project. Document the usable creation route for creators and apps.

## Checks

- The light has a Light and the trigger has only its Collider. A cube
  still has a Cube Mesh Renderer. Inspect the properties and check native
  Undo for one case. No unrelated project objects should change.
- Compare real client results and record which providers and surfaces were
  tested. If an extra primitive persists, record the actual route and
  any repairs.
- Measure `tools/list` against the existing 15,000-byte limit. Run the
  affected MCP tests and repository gate.
