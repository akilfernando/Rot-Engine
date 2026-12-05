# P5B-AI-PLAY-INPUT — Verify a game action through MCP

**Outcome.** An approved app can test a newly authored button mechanic in
Play and report the committed result without taking over the creator's input.

**Observed on `e526b36f`.** Given a plain Space-step request, docked
Codex made a Visual Script, attached it, bound the action and saved
the scene in two fresh Basic 3D trials. The editor and a relocated
Development Build moved the cube by 2 for each press. In the traced
trial Codex reset Play and inspected it, but tried Button `value`,
`held` alone and two raw key shapes. Seven input-bearing requests
returned the same generic argument refusal. A neutral Step succeeded.
An approved stdio probe sent the named action through the existing
guarded Step and read X 2, 2, 2 and 4 after press, hold, release and
a second press. Raw key states alone did not fire the named action.

**Do, in order.**

1. Point the advertised Step description to the existing editor-context
   topic. Explain how to discover action IDs, inspect the paused run,
   supply all input pins, and express Button edges. Show press, hold and
   release. Clarify how raw key input differs from a named Button entry.
   Verify that the advertised tools still fit the existing cap.
2. Use the adapter's argument-refusal path to explain the missing input
   pins or the expected Button and raw key shapes. Keep the operation
   and its validation, transport, permissions and tick admission the
   same. Cover the observed refusals with focused tests. Keep ordinary
   neutral Step and the existing axis forms usable.
3. In a fresh docked Codex trial use the same Basic 3D request and ask it
   to verify the press, hold, release and press again in Play. Confirm
   from committed input and transforms that it reaches X 2, 2, 2 and 4.
   Exercise the same unprompted test on the previous build. Record the
   ordinary creator workflow from the editor or a saved Play Check and keep the
   graph editable. Use ordinary MCP smoke and check that refusal neither
   queues a step nor changes the saved project.

**Done when.** A plain client request gets from the saved mechanic to
committed input and transform evidence, and a refused input call gives
the client enough information to correct it.

**Not now.** Control rebinding, changes to accepted input or play authority,
OS input, action remapping in Steps, and any new motion or script features.

**Sample.** A disposable Basic 3D project using one Space-bound Visual
Script. Repeat the action checks without relying on a particular asset
filename or action ID.
