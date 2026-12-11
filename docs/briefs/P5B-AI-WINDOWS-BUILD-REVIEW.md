# P5B-AI-WINDOWS-BUILD-REVIEW

**Outcome.** A Windows Agent turn can check Build readiness and ask the
creator to review a Windows standalone build. After the creator chooses
the destination and starts Build, an approved app can read its exact
request receipt.

**Why.** The Windows Agent workflow covers editing, Game readback and
adding rooms. A creator should be able to take the same approved work
through Build from the dock.

**Facts.** Windows already has native folder exports. The existing Linux
`component_build_review.rs` and `component_build/requested.rs` bind a
request to the approved origin, document, scene revision and asset catalog.
The creator admits it through the normal Build UI. The Build worker and
retirement hooks carry its exact terminal request ID. The Windows hosted
workflow already builds a static native `rot-player.exe` for replay checks.
The adapter commands are present.

**Do.** Share the existing requested Build lifecycle, readiness and
receipt with Windows. Keep the native presenter, output chooser, guards
and cancellation semantics. Keep Build output selection and start under
creator control. Exercise the native flow in a disposable Button Counter
project with the stock adapter. Use the existing native player beside
the test editor and run the relocated output headlessly. Update the guide.

**Done when.**

- Readiness is accurate, the proposal leaves Build unopened, and a stale
  or dismissed request cannot start a build. A creator opens the normal
  card, chooses a destination and confirms. Cancel and retirement follow
  the existing request lifecycle.
- A Windows folder build returns its exact ID, completed state and
  published path after creator confirmation. An unrelated ID is refused.
  The relocated executable runs the expected scene headlessly, and
  the sample scene and assets match their originals.
- Focused lifecycle tests, the local gate and hosted Linux and Windows
  checks pass. Inspect the native Windows evidence and record its provider.

**Not now.** Changing native packaging, new output types or approval
options, running the built game from the Agent request or physical input.

**Sample.** Button Counter. Build the saved Counter project, move the
resulting standalone folder, and check the original scene ID and ticks.
