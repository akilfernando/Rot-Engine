# P5A-R3 · Paste self-contained hierarchies across sibling scenes

Lane Repair · Size S · Depends on P5A-R2

**Outcome.** Copy a self-contained hierarchy, open another scene in the same
project, and paste from Edit or the configured shortcut. Retain the copied
hierarchy and values, allocate fresh identities, and select the new roots.

**Why.** Reusing a set of objects across scenes is common level authoring.

**Facts.** The clipboard currently belongs to ComponentWorkspace. The
existing open_in_project handoff checks the live project directory identity.
ObjectClip stores nodes and roots. Its copy transaction remaps internal
parent, orbit, script, animator and skin references. Its current path does
not remap Joint.connected_body.

**Do.**

1. Move the private object clip through the existing verified same-project
   handoff only. Mark every inherited clip as cross-document even when a
   file or scene ID matches. Fresh Copy or Cut returns to the live-document
   behavior. Keep the clip on a failed or cancelled action.
2. For inherited clips, preflight the whole selection before applying any
   pending edit or changing selection. Keep the check exhaustive over
   Component variants. Accept built-in geometry and LODs without materials,
   lights, collider and controller data, rigid bodies, plain UI, listeners,
   empty default-bus audio sources, untextured particles, automatic or
   Viewport cameras, and joint, orbit or skin references within the copied
   hierarchy. Remap internal joint connections through the copy transaction.
   Refuse standalone references outside the selection, named render
   textures, scripts, animators and asset- or material-dependent components.
   Use an actionable error identifying the first unsupported object and
   dependency. Never resolve an inherited reference just by equal ID.
3. Reuse the destination paste transaction, placement, selection, menu and
   bindings. Test sibling acceptance, an ID collision and internal remap,
   repeated paste, one Undo per operation, save/reopen, and atomic refusal
   of a mixed selection. Test that project replacement does not receive a
   clip. Verify a real sibling switch and paste in the private editor.
   Update the creator guide.

**Done when.** A self-contained hierarchy can be pasted after switching
between sibling scenes. It survives save/reopen and Undo. An unsupported
selection never partially changes the destination. Existing in-scene
clipboard behavior remains available.

**Sample.** Use two disposable scenes with a primitive parent and child.

**Not now.** Cross-project paste, linked prefabs, dependency importing,
clipboard format changes, OS clipboard integration or MCP clipboard APIs.
