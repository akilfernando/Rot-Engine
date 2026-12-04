# P5B-AI-FIRST-PLAYABLE — Make and tune a first traversal from a creative brief

**Outcome.** A creator describes a small third-person traversal in Rot,
gets a playable first draft, makes a speed or distance change in the
Inspector, and can have an app continue from the updated project.

**Why.** The first playable should demonstrate that a real app can use
Rot's authoring tools to make a distinct level and change how it plays.
This trial follows the handoff from an ordinary creative prompt into an
editable scene.

**Facts checked at `4b5c11d8`.**

- The [creative exercise](../DIRECTION.md#from-a-creative-brief-to-a-playable-foundation)
  calls for a provisional Norse/Icelandic traversal and leaves the plot,
  scenes and set pieces to the creator.
- The [Basic 3D walkthrough](../guide/walk-controller.md) uses named
  movement actions, a Character Controller, a Lua starter and a follow
  camera. An approved app can create and attach the starter using MCP.
- The [Lua review flow](../guide/ai.md#review-a-lua-change) applies a
  proposed diff to a Ready attached script. [`host.button`](../LUA-API.md)
  returns held, pressed and released state. The runtime tools can step
  named input and read a committed transform. They can capture Game
  without switching the editor away from Scene.

**Do, in order.**

1. Create a fresh disposable Basic 3D project. Give a real docked app the
   provisional creative brief and only Rot MCP for project work. Ask it
   to block out a grounded basalt pass with a low obstacle, a wider space
   and a distant landmark. Use provisional shapes and colors. Set up a
   playable third-person player using the existing Walk Controller.
2. Ask for one short directional dodge on a named Button press. Propose
   an edit of the attached runtime source for native review. Keep normal
   walking and collision, expose a numeric tuning control, and avoid
   repeating the dodge while the button is merely held. Review and apply
   the diff. Measure ordinary movement, one dodge and hold/release with
   repeatable committed inputs and use a blocked case to check collision.
3. Set the dodge distance in the Inspector. Ask a fresh app to read that
   edit and make one further adjustment from the value it finds. Verify
   the accepted source stays the same for an Inspector-only edit, then
   replay and capture Game. Confirm the real app works from supplied
   creator intent, with no file names or object IDs carried over.
4. Save and reopen the trial. With AI disconnected, use the ordinary
   editor and saved Play Checks to verify the visible level and tuned
   behavior. Record times to feedback, approvals, retries, and what the
   creator or app had to explain again. Report any first recurring gap.

**Done when.** A real app authors a distinct provisional traversal from
the fresh project. The saved level reopens with measurable walking,
single-press dodge, collision and a described Inspector handoff. The
creator can run the finished test with the AI panel closed. Preserve the
scene and check receipts and distinguish injected input from hardware play.

**Not now.** Narrative, encounters, final art or set pieces, arbitrary
new Lua modules, or access changes for external clients.

**Sample.** A disposable Basic 3D project with a basalt pass blockout.
