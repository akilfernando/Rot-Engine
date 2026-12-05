# P5B-AI-RECORD-PLAY-CHECK — Record a live playtest

**Outcome.** A creator can record a saved scene's Play input, review the
result, and use it as the frames of a Play Check. An approved app can
replay the check after the creator saves it.

**Why.** A creator can reproduce a problem in Play, but must reconstruct
the successful inputs a frame at a time or write JSON before another
developer can replay them.

**Observed on `395d30b2`.** In Rot Yard, ordinary Play on a private Linux
display committed a held `slide_gate` action and the Game's Space key.
The runtime exposed only the last committed input. Reopening Play Checks
still showed the original 120 frames and no recording control. The
scene and check files were unchanged.

**Do, in order.**

1. From **Edit Check**, let the creator arm a recording for the next fresh
   native Play run of the saved open scene. Close the dialog so normal
   Play controls work. Show what is armed or recording. Do not start a
   recorder on an existing run or through an MCP request.
2. Retain each successful fixed tick inside the worker, after input
   admission and before the latest-frame slot can lose a tick. Use the
   existing Play Check frame encoding, including the Game-owned key
   states it already supports. Preserve neutral ticks and sparse values
   that round-trip through the pinned input map. Retain at most the
   existing frame and case-size limits. Make the limit visible when
   reached. An unarmed run does no recording work or allocation.
3. Pause and resume the same recording. Finish on acknowledged native
   Stop and return the frames once. Report an interruption for a failed
   tick, replacement Reset, scene switch or known committed change that
   replay cannot reproduce. Hold the source scene, resources, input map
   and draft through handoff. Refuse a recording from a changed source.
4. Let **Use Recording** replace only the matching draft's frames.
   Preserve its name, assertions and saved baseline. Let the creator
   discard the recording and use the existing capture-and-save flow.
   The sidecar format stays the same. Keep the saved case until the
   creator explicitly saves.
5. In a Rot Yard copy, record a Space-driven gate move and pause, resume
   and stop it. Verify all successful ticks were retained even if the
   editor skips a redraw. Check the draft before saving and replay the
   case in the editor, terminal and an approved app. Verify cancel,
   failed tick, stale source, limit and neutral-frame behavior.

**Done when.** A fresh copy of the saved check reproduces the gate
result. Opening it on another machine needs only the existing scene and
sidecar. The regular editor can Stop without waiting for a recording
export. The recording route uses the already admitted Game input.

**Later.** Start with one scene and the current Play Check input
format. Keep device-specific commands, pointer events, network state
and scene transitions in separate work.

**Sample.** `examples/rot-yard/lift.scene.json` in a disposable copy.
