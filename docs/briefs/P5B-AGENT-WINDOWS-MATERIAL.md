# P5B-AGENT-WINDOWS-MATERIAL — Attach a registered material to Agent

## Outcome

Windows creators can attach a registered project material to the Agent draft.

## Why

The Windows Assets browser can attach ready imported assets. A project
material can already be inspected through MCP, but Windows Assets omits
its Attach to Agent action. A creator should be able to select a
registered material and ask about that exact asset with the dock.

## Facts

- `component_assets.rs` limits Windows attachment rows to ready store
  entries. Linux already recognizes registered, ready material rows and
  excludes broken instances. Windows resolves imported rows again by ID
  and source, rejecting ambiguous IDs.
- `agent_panel.rs` already formats material context with an asset ID,
  a bounded display name and the material kind. `component_mcp.rs`
  supports exact `asset_entry_inspect` for registered resolved materials.
- `rot-assets/src/project_materials.rs` loads `.material.json` sources
  with a bounded read, one stable sidecar ID and a content hash. The
  editor retains the accepted source and a resolved material catalog.
- Windows Agent preflight pins the imported source and sidecar,
  verifies the source on the turn worker, and rechecks the live catalog
  before allowing provider launch. Reuse that admission path.

## Do

1. Offer the existing Assets and menu actions for eligible project
   materials. Resolve the exact row and live catalog entry, including
   kind and source. Display and remove the attachment in the usual way.
2. Bind the draft to the accepted material identity and verify the
   direct project source and sidecar before provider launch. Check for a
   replacement even before the file watcher catches up. Keep the import
   and Linux routes working.
3. Exercise native Windows Attach to Agent, remove and reattach,
   explicit Send and fresh Allow Once in a scratch project. Have the
   private provider use stock MCP to read the requested material by
   ID and kind while another similarly named material exists. Record
   the expected ID, source, material value and unchanged authored
   files. Exercise stale identity rejection and verify that no provider
   or approval is started for the refused attachment.

## Done when

Cover missing or changed source and sidecar, an unavailable or
ambiguous catalog entry, and an invalid or broken material. Use the
workspace gate, the existing imported attachment coverage, and hosted
Windows with native editor captures. Confirm the Linux material
attachment still passes its existing focused tests.

## Not now

Additional attachment kinds and changes to material authoring are outside
this package.

Sample: Select Painted Metal in Assets and ask Agent about the attached
material while another paint material appears in the same project.
