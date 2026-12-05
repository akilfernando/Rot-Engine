# P5B-AGENT-GAME-REPLY — Show the captured Game frame in Agent

**Outcome.** After an approved docked turn takes a Game screenshot, the
creator can see Rot's actual image with that turn's reply and open it
for a closer look.

**Observed on `1a08e71f`.** Docked Codex saved the requested Sun fade
on the Lift and Door Timeline. The other tracks and the Sun's saved
intensity stayed unchanged. Codex reported that the Game screenshot at
one second was shown above its reply. The Agent pane contained only the
reply text. The normal MCP capture returns a bounded image with view,
scene and captured runtime metadata.

**Do, in order.**

1. Attach the successful Game image at the editor's authorized capture
   response. Use the capture's owner and the current docked turn and
   document. Reuse the existing image and metadata. An external peer,
   Scene screenshot, pending or stale readback, and another turn's
   image cannot attach. Preserve the existing MCP response.
2. Put a compact thumbnail and the recorded tick or Timeline time
   alongside the completed reply. The creator can open a larger view
   and dismiss it with Escape. Keep the most recent successful Game
   image per saved-scene conversation in memory. Keep compressed bytes
   bounded and only the displayed image's GPU texture. A stopped or
   failed turn cannot supply a completed attachment. Use the existing
   scene-conversation routing for isolation. Show the screenshot's
   recorded context when the editor has since changed.
3. Run the same plain docked Codex request on a disposable Timeline
   sample. Confirm the saved cue, unchanged title and Inspector
   value, and a real frame linked to the successful capture and tick.
   Check the compact dock, larger image, keyboard, one-time approval,
   another scene, and an external client's capture with no docked
   attachment. Run the ordinary MCP and Undo smoke. Update the Agent
   guide.

**Done when.** A creator can see the requested Game image alongside the
saved lighting cue, use it to judge the result, and open it without
switching their live editor view.

**Not now.** Persistent conversation files, arbitrary images from model
text, live video, capture history, or additional editor or runtime
authority.

**Sample.** A disposable [Lift and Door](../../examples/content/timeline/lift-and-door.scene.json)
scene. Ramp the Sun from 0.2 to 1.0 in two seconds, hold through the
sequence and capture the halfway result.
