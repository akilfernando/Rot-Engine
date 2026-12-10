# P5B-AI-PREFAB-VARIANT-REFERENCE — Describe prefab variant inputs

## Outcome

An AI app can get the exact arguments for making a Prefab Variant, then
call the existing direct command with that shape.

## Why

Both clients in the command search trial created a valid Lantern variant
after retrying invalid direct arguments. The flat prefab schema combines
fields from nine actions, even for this single reusable-content task.

## Facts

- The [command search trial](../DIRECTION.md#ai-authoring-rollout) verified
  each saved variant and its existing base. Its first direct arguments
  needed a retry in both real clients.
- `rot-mcp/src/main.rs` builds the broad `scene_prefab` definition and
  validates the `variant` action. The direct input requires `action` and
  `asset_id`. `name`, `expected_session_token` and `expected_revision` are
  optional for the client. The adapter fills missing scene guards as
  before. `asset_id` and `name` are bounded to 128 and 120 UTF-8 bytes.
- `rot-mcp/src/tool_catalog.rs::handle` provides local detailed help and
  already accepts a selector for component edits. `scene_prefab` already
  calls the same existing variant creation as the native asset menu.

## Do

1. Record the exact unfiltered schema, compact list size and a cold
   plain variant request in the current clients before comparing the
   candidate. Use a disposable copy of Canopy Crossing with Lantern.
2. Accept only `arguments.action` equal to `variant` with
   `rot_tools describe` for `scene_prefab`. Project the payload from its
   existing definition. Keep the direct-call flag, exact required and
   optional fields and bounds, and omit unrelated prefab fields. Explain
   where to read the base asset ID. Keep the no-selector reply intact and
   reject unsupported or malformed filters before any bridge call.
3. Put a short selector hint in the advertised `scene_prefab` description
   and the MCP guide. Keep the tool list under 15,000 bytes. Preserve the
   matching search result, direct mutation and normal approval flow.

## Done when

- Compare the old and new full description, the selected payload and
  listed size over stdio. Verify each accepted field and the refusal
  shapes. The description is readable before editor approval. The direct
  edit still fills its missing scene guards and the wrapper `call` route
  still refuses advertised mutations.
- Try the same cold plaintext Lantern variant request with the baseline
  and candidate in real local Codex and Claude Code against disposable
  copies. Count first valid direct calls, retries and reference bytes.
  Verify the variant's `base_asset_id`, native asset identity and valid
  sidecar. Verify original base, instances and scene bytes are intact.
  Report the observed behavior even if a client skips the selector.
- Pass the local affected-package gate and hosted Linux and Windows CI.

## Not now

Selectors for the other prefab actions, changes to variant creation or
native asset controls, and new MCP commands.

Sample: Canopy Crossing and the Lantern prefab.
