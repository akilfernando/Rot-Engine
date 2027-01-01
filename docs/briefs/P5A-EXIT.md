# P5A-EXIT · Ship the platformer on Linux

Lane Ship · Size M · Depends on the user's own small game; not on P5A-04

**Outcome.** Canopy ships on Linux; a creator finds a slow script with the Profiler and the 50k editor benchmark holds 60 fps.

**Why.** Phase acceptance depends on users being able to complete the everyday workflows on real builds.

**Facts.**

- `examples/rot-platformer/README.md` documents the game; its saved first-course Play Check exercises the flag. `scripts/check.py --full` and --gpu run the workspace and Vulkan checks. The phase performance budgets and exit are in PARITY-PLAN.

**Do.**

1. From one clean revision, build the release editor, player and MCP adapter for Linux. Create a game through File → Build and Run, move it away from source and play the first course, continue, quit and restore progress. Record system, input, audio, cooked file types and boot/Play times.
2. Run the full gate, native GPU probes where supported, 50k focused benchmark, pinned script/physics benchmarks and the slow-script discovery task. Compare with package measurements, report any mismatch and keep the phase open on an unmet budget.
3. Set the package to review. A different strongest-model session repeats the shipping and performance checks, reviews the editor against the UX checklist, updates the 32-area scorecard and writes the next phase’s briefs. Record which tests involved a person and obtain the creator walkthrough for the M1 self-service workflow.

**Done when.**

- The relocated build renders the expected game and plays audio without the tools or source tree installed. Manual editing and approved MCP editing work. The independent reviewer can reproduce the 60 fps and slow-script outcomes.
- The scorecard names M1 everyday gaps against its level targets, and unresolved exit criteria remain open. Update STATUS and refresh the local installation only after acceptance.

**Sample.** Ship the Canopy project on Linux. Use the P5A-23 scene and the P5A-11 profiler fixture.

**Not now.** Windows: [Linux first](../decisions/2027-01-01-linux-first.md), user, 2027-01-01. Phase 5B implementation and macOS distribution.
