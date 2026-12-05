# P5B-AI-ROOM-PLAY-CHECK — Check a saved room crossing

**Outcome.** A creator can save a Play Check that expects one listed
room to load. An approved app can run it and read where the replay ended.

**Observed on `3c67b0fe`.** The same Two Rooms copy entered Atrium on
forward frame 21 in native Play. Its saved check stopped at tick 20
with a Lua error listing no Scenes in Build. The runner left the
ordinary scene-load request unhandled.

**Do, in order.**

1. Add an optional destination file to the saved check and capture the
   routed scene ID, saved scene, input and accepted resource identity,
   plus the effective ordered Scenes in Build list. Use the same input
   map in both rooms. In this one-load slice, explain when an additive
   scene part or a second load requires another check. Keep old cases,
   limits and existing expectations.
2. Run the existing component Engine with the captured scene list. Install
   the declared destination on the actual Lua load using the existing
   session handoff and Reset. Keep saves private. Evaluate the destination
   and ordinary expectations at the end. Report the expected and actual
   rooms and the crossing frame. Reject an unexpected request or a failed
   destination Reset without presenting the destination as active.
3. Let the creator enter, capture and save the destination in Play Checks.
   Guard both saved sources and the route. Read added dependencies without
   writing source files or metadata. A destination edit makes the check
   out of date. A terminal run restricted to the starting scene includes
   the declared destination in scratch even when it has no check.
4. In disposable Two Rooms, run the forward crossing and a neutral-input
   variant by hand and with the same editor runner from the terminal. The
   forward route passes. The neutral case finishes in the starting room
   and reports the expected and actual rooms. Edit only the saved
   destination and check the stale diagnostic before refreshing. Have a
   real approved app run one saved case and report its outcome.

**Done when.** Native Run Saved Check, Run All, MCP receipts and the
terminal agree. Keep ordinary single-scene cases and standalone
packaging behavior. The new runtime path stays isolated from live Play.
