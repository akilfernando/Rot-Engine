# P5B-AI-DIRECT-DESCRIBE — Look up the fields for any command

## Facts

- Plain docked Codex creation requests in P5B-AI-EMPTY-OBJECTS made three
  `rot_tools describe` calls for `scene_create` and two for
  `scene_group_create`. Each returned `unknown_additional_tool`.
- `tool_catalog.rs` finds both command definitions and then filters out
  advertised commands, with two component description exceptions. It
  already uses the same definitions as `tools/list` and applies the
  read-only operation selector for `scene_components_edit`.
- Direct invocation and `rot_tools call` have separate routes.
  `scene_save` requires all three persistence guards. The compact
  catalog and direct call keep them explicit.

## Steps

1. Let `rot_tools describe` return the existing detailed schema for
   every listed command, from the same definition and description.
   Keep direct invocation and the additional-command call route as they
   are. Preserve the component operation selector and explicit save guards.
2. Name that lookup in the tool description and AI guide. Keep the
   advertised catalog within the existing 15,000-byte cap.

## Checks

- Before connection, describe a primitive, an empty object, a hidden
  command and an exact component edit. Check that save still requires
  all three pins. Unknown command names and wrapper calls to direct
  commands still fail without contacting an editor.
- Exercise the real stdio server against all advertised schemas and
  check that the largest reply fits its frame. Verify compact catalog
  size and run the affected MCP tests and repository gate.
- In a disposable Linux project, use a real client to look up the
  fields for a creator request and use the returned route for a
  visible edit. Record any rejected lookup.
