# P5B-AGENT-WINDOWS-CLIP — Attach an Animation Clip in Windows Agent

## Outcome

A creator can attach a file-backed Animation Clip from Windows Assets
and ask Agent about its exact keys, timing and events.

## Why

A scene can use several clips with similar names. The creator should
be able to hand one to Agent while keeping another scene object or
asset selected. The existing Linux route already does this.

## Facts

- `component_assets.rs` shows registered ready Animation Clip rows.
  The shared Attach to Agent action recognizes them on Linux.
  `component_animation_player.rs::adopt_animation_clips` validates and
  accepts the Windows clip catalog.
- `agent_panel.rs` formats a clip attachment and points Agent to
  `project_animation_clip_inspect` with the exact `clip_id`. Both
  platforms already support that scoped MCP read.
- `rot-assets/src/project_clips.rs` uses the same file representation
  for Animation Clips and Timelines. The clip's own extension and
  Assets category distinguish the scope. Its catalog records a
  stable sidecar ID and file digest.
- Windows Agent already checks source and registration files on the
  turn worker and keeps them pinned through provider launch.

## Do

1. Extend the existing Windows attachment action and catalog lookup
   to ready registered Animation Clip files. Resolve the exact ID,
   source and category and reuse the removable attachment and prompt.
2. Verify the clip source and sidecar through the existing Windows
   attachment admission. Reject changed source or registration and
   missing or colliding catalog entries.
3. Use the bundled Animation Clips project for the native smoke.
   Keep Spin selected in Inspector while attaching Open. Verify
   removal and reattachment, explicit Send, fresh Allow Once and
   stock MCP readback of the exact source, digest, duration, keys
   and Open's event. Change the source and verify a refused second
   Send with the draft intact.

## Done when

The focused catalog and pre-watcher checks, full local gate and hosted
native Windows smoke pass. The existing Linux path still works. The
approved read leaves all authored files unchanged. The creator guide
names the Windows coverage.

## Not now

Generated model clips and Timeline attachments have separate lookup paths.

Sample: Attach Open and ask when the door's opened event fires.
