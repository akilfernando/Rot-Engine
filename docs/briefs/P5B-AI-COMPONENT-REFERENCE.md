# P5B-AI-COMPONENT-REFERENCE — Look up one component's fields

## Facts

- The detailed command trial measured 147,907 wire bytes for the full
  `topic:components` result. Clients requested it while creating a
  single Light or Collider.
- The shared catalog in `rot-scene/src/component_catalog.rs` is keyed by
  component wire type. It carries defaults, bounds and nested field
  guidance. `rot_tools describe` currently returns the entire map and
  the object-level Tags and Layer fields.
- A Box Collider uses the `collider` type, the `sensor` role for a trigger,
  and `shape.type: box` with half extents. The earlier Sonnet trigger
  trial needed two retries to construct a valid Add request.

## Steps

1. Accept an optional `arguments.type` for `topic:components` and return
   the matching entry under `components`. Use the already generated
   fields. Keep the unfiltered response and the compact catalog.
2. Point the server instructions and the AI guide to the single-type
   lookup. Explain how to recover from an unknown wire type.
3. Repeat a plain Box Collider trigger request in fresh disposable
   projects. Ask the real agent to look up the accepted fields first.
   Compare reference bytes, retries and the saved result.

## Checks

- With no editor connected, compare the full reference result and compare
  the single entries for Collider, Light and Camera with the same entries
  in the full response. Refuse malformed selectors and identify an
  unknown type without a large reply. Ping after the lookups.
- Preserve the correct trigger dimensions, position and sensor role in
  the native scene with no unrelated changes. Report the provider and
  any remaining retries.
- Run the repository gate and measure the compact tool list against its
  15,000-byte cap.
