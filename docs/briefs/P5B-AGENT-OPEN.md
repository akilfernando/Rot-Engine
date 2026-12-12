# P5B-AGENT-OPEN — Open a requested saved scene from Agent

## Outcome

A creator can see which saved scene a docked app requested and open it
from Agent. Rot uses the ordinary scene-open checks and asks about any
unsaved work.

## Facts

- `component_scene_request.rs` already puts docked New Scene requests
  in Agent. Saved-scene requests use the same approved origin, document
  epoch and revision and currently open from AI Connection.
- A saved-scene request pins the listed file. The Project Scenes picker
  loads the current pinned document and handles unsaved changes. It
  retires the old bridge when the creator opens another scene.
- The native `--scene-open` smoke exercises the external route, stale
  listing and file identity, dirty Cancel, and reconnect after opening.

## Do

1. Show a compact Agent action for a current docked saved-scene proposal.
   Include the exact filename in the visible action. Return Agent as
   the review location, and leave external requests in AI Connection.
2. Reuse the same guarded click, loader and unsaved-work prompt. Show a
   stale reason in Agent only while its originating document is current.
3. Exercise both routes in the existing native scene-open fixture on
   Linux and Windows. Open from the dock after the provider finishes.
   Cancel a dirty-source switch, then open the exact saved scene and
   require fresh approval. Compare the authored files before and after.
4. Update the guide and exercise the docked open with signed-in Linux
   Codex in a disposable project.

## Done when

A completed Agent turn offers the requested filename at 1024×560 and
the creator can reach it with the keyboard. Cancel preserves dirty work.
A fresh review opens the pinned saved scene, retires the original
connection, and leaves the saved files intact. The external route and
stale-file guard still pass. Linux and Windows checks pass.

Sample: Open Counter from Tally while keeping both files intact.
