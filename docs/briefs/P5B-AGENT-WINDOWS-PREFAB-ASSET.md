# P5B-AGENT-WINDOWS-PREFAB-ASSET — Attach a registered prefab to Agent

## Outcome

Windows creators can attach a ready registered prefab or prefab variant
from Assets and ask Agent about that exact design.

## Why

Creators reuse prefabs across rooms and want Agent to read a chosen base
or variant while an object or another asset stays selected. Windows
Agent already works inside Prefab Mode. Linux Assets can hand a saved
prefab to Agent directly.

## Facts

- `component_assets.rs` offers the shared Asset action and already marks
  accepted prefabs Ready. `component_prefabs.rs::adopt_prefabs` rejects
  unreadable prefab data before replacing the open editor catalog.
- `agent_panel.rs` resolves and formats the existing Linux prefab
  attachment. `component_mcp.rs::inspect_asset_entry` reads the prefab
  source hash and direct base by exact ID. Send the ID without a kind
  argument for this existing MCP command.
- `rot-assets/src/project_prefabs.rs` loads bounded prefab files and a
  single stable sidecar ID. It rejects duplicate IDs in the catalog.
  Windows Agent already pins and hashes material or imported sources
  through provider startup in `agent_panel/asset_source.rs`.
- The Windows attachment smokes set editor state inside runner scratch
  and display a saved-conversation permission warning. The dedicated
  save and reopen smoke puts state under its owner-private profile.

## Do

1. Offer the existing Assets and palette action on Windows for a ready,
   unambiguous prefab. Resolve the exact source and current catalog entry
   and reuse the existing removable attachment and prompt.
2. Extend the Windows source and sidecar preflight to the accepted prefab.
   Reuse the prefab sidecar validation and the existing worker and spawn
   path. Compare live identity, source and digest before authorizing launch.
3. Use the isolated Windows smoke profile for default editor state.
   Preserve explicit test state overrides. Prove that the attachment and
   the saved chat controls open without the scratch permission warning.
4. Attach a variant in a native scratch project while another prefab
   stays selected. Remove, reattach, Send and grant Allow Once. The stock
   adapter must report the attached registered ID, source, digest and
   direct base. A changed source must keep the draft and block another
   provider launch.

## Done when

The Windows catalog and source checks reject ambiguous or removed entries
and changed source or sidecar before launch. Local checks, the existing
Linux prefab path, and hosted Windows native smokes pass. The attachment
readback leaves authored files unchanged. The creator guide names the
new platform coverage.

## Not now

Place or create prefabs through existing operations.

Sample: Attach Blue Stall in Nested Prefabs and ask which base it uses
while Market Stall remains selected in Inspector.
