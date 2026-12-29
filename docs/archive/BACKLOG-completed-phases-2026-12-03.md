# Completed packages through Phase 5A

Snapshot from the December 3 backlog.

- **Phase 1 — Shell**, 2026-11-17 to 19. The reopened UX lane passed its exit on 2026-11-29.
- **Phase 2 — Core**, closed 2026-11-26 (`62fe99c`).
- **Phase 3A and 3B — Look**, closed 2026-11-26 (`7283208`, `35ae05c`).
- **Phase 4:** `P4-01` `df7d23b`, `P4-02` `d3d1316`, `P4-03` `1c02b15`,
  `P4-04` `2fa2bbb`, `P4-05` `0688733`, `P4-06` `c67b7d3`, `P4-S1` `2b0c7ca6`,
  `P4-11`, `P4-12a`, `P4-12b`, `P4-08a`, `P4-08b`, `P4-09b`, `P4-09a`, `P4-09c`, `P4-10a`, `P4-07a`, `P4-07b`, `P4-10b`, `P4-10c`, `P4-13`, `P4-14`, `P4-EXIT`.
- **Phase 5A:** `P5A-01`, `P5A-02`, `P5A-03`, `P5A-05`, `P5A-06`, `P5A-07`, `P5A-08`, `P5A-09`, `P5A-10`, `P5A-11`, `P5A-12`, `P5A-13`, `P5A-14`, `P5A-15`, `P5A-16`, `P5A-17`, `P5A-18`, `P5A-19`, `P5A-20`, `P5A-21`, `P5A-22`, `P5A-23`, `P5A-R1`, `P5A-R2`, `P5A-R3`.
- **Repair lane:** R-01, R-02, R-03, R-04, R-05, R-06, R-07, R-08, R-09, R-10.
- **UX lane:** U-01, U-02, U-03, U-04, U-05, U-06, U-EXIT.
- **P5B-SEQUENCER.** [Signal Run](../../examples/content/signal-run/README.md) directs two cameras in the docked Timeline.
- **P5B-REFLECTION-PROBES.** [Beacon Workshop](../../examples/content/beacon-workshop/README.md) bakes local reflections.
- **P5B-NAV-LINKS.** [Bridge Delivery](../../examples/content/bridge-delivery/README.md) crosses gaps using a directed Navigation Link.
- **P5B-MATERIAL-GRAPH.** [Belt Crossing](../../examples/content/belt-crossing/README.md) uses one graph and opposite speed settings.
- **P5B-ANIMATOR-MASKS.** Layer an arm gesture over the stride. [Runner Wave](../../examples/content/runner-wave/README.md) supports native and MCP authoring and standalone playback.
- **P5B-CHASE-CAMERA.** An authored third-person camera follows a target, avoids walls and recovers its distance. [Cart course](../../examples/content/chase-camera/README.md)
- **P5B-MUSIC-COMPOSER.** Edit patterns and arrange a game cue in the editor or through MCP. [Harbor Bell](../../examples/content/harbor-bell/README.md) ships an editable score and its rendered Sound.
- SDR study. Gallery and Night Market measured on the RTX 4060 Laptop GPU, including [blind creator feedback](../DISPLAY-TRANSFORMS.md#matched-game-frames-on-the-rtx-4060-laptop-gpu).
- **RENDER-QUALITY, RENDER-DISPLAY-LAB.** Performance AA preserves the authored look. Quantitative SDR reference.
- **UX-EDITOR-FEEDBACK.** Orthographic orbit, Inspector cards, field alignment and AI activity.

## Moved from the backlog on 2026-12-29

- **Audit repairs.** R-REDO, R-RECORDS, R-LOCALE, R-DOCK, R-EXPORT, R-CAM-TIME, R-JOIN, R-BULK, R-SAMPLES ([inventory](../REFERENCE-PROJECTS.md)), R-RECOVER, R-MEM, R-MESH, R-CLIPS. All thirteen approved repairs are done.
- **Correctness repairs (2026-12-03).** Terrain picking (`Terrain::ray_hit`), HDR mip downsampling (`downsample_hdr`), MSAA selection (`HdrSampleCounts`), standalone collider offsets (`StaticColliderSlot`).
