# P5B-AGENT-PREFAB-ATTACHMENT — Attach a prefab to Agent

## Outcome

A creator attaches the exact registered prefab from Assets and asks the
Linux Agent dock to work with it. A prefab ID and its displayed name can
reach the approved turn through the existing attachment controls.

## Why

The Assets attachment action currently accepts the four ordinary
AssetStore types. A creator making a variation of a reusable prefab still
has to describe it in text. A real Agent can already read prefab identity
by exact ID and create a linked variant from that ID.

## Facts

- `component_assets.rs` handles the clicked row and exposes the selected
  row for the Assets menu, palette and remappable action. `store_entry`
  identifies imported assets only. Accepted prefab rows and files are
  available through the Asset Browser and `prefab_files`.
- `agent_panel.rs` keeps attachment choice in the live conversation.
  Send snapshots the ID, kind and source, and `connection/panel.rs`
  checks that snapshot before provider launch. The prompt includes the
  basename and ID and does not expose the local source path.
- `asset_entry_inspect` returns the existing registered prefab and its
  direct base from accepted bytes. Existing project approval is required.

## Do

1. Reuse Attach to Agent for accepted prefab rows and the same global
   menu, palette and shortcut action. Preserve the clicked row's identity
   and the selected row behavior. Keep ordinary assets and prefab keys
   distinct, and refuse a selected ID if a duplicate row makes the prefab
   selection ambiguous. Follow the existing busy and edit guards.
2. Use one exact accepted lookup for display and pre-launch validation.
   Snapshot the existing source identity at Send. A transient imported
   asset with the same ID cannot stand in for a prefab. Put `kind:prefab`,
   the basename and exact ID in the existing attachment context. Keep
   ordinary approval, scene and Prefab Mode boundaries, and existing
   in-memory conversation behavior. Do not persist the attachment.
3. Update the existing Agent attachment guide to mention prefabs.

## Done when

- Test context and selected row routing, same-name IDs, cross-kind
  ambiguity, removed and replaced prefab at Send, and existing document
  fences. Existing imported attachment paths still work.
- In an isolated Linux Nested Prefabs copy, attach Lantern from Assets
  while another prefab with the same basename is available. Verify the
  label, keyboard route and removal. A real docked Codex or Claude turn
  uses the attached ID with ordinary Allow Once to make a linked variant.
  Read back the saved exact base, sidecar ID and unchanged original
  scene and prefab files. Check a compact supported view.
- Run the affected local and hosted checks and have an independent
  reviewer check identity capture and startup revalidation.

## Not now

Attaching models, materials or animation clips, manual asset reveal, and
changes to prefab creation, provider configuration or permission.

Sample: Lantern in Nested Prefabs with a same-basename disposable decoy.
