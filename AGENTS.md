# Rot Engine: instructions for agents

Rot Engine is an open Rust and Vulkan game engine with an editor. The goal is
feature and UX parity with Unity and Unreal, with performance as a core
requirement, for two workflows: using the editor by hand, and using it beside
an AI app that edits the open project through MCP.

The GitHub repository is [akilfernando/Rot-Engine](https://github.com/akilfernando/Rot-Engine).
Use `https://github.com/akilfernando/Rot-Engine.git` for HTTPS or
`git@github.com:akilfernando/Rot-Engine.git` for SSH.

## Start here for a package

For a bounded helper assignment, use the assigned revision, paths and checks
with the relevant sections of the playbook. Package selection and status
belong to the lead.

1. Read [session startup](docs/PLAYBOOK.md#1-start-of-a-session-10-minutes-no-more),
   [definition of done](docs/PLAYBOOK.md#3-definition-of-done) and the playbook
   sections that apply to the package.
2. [docs/STATUS.md](docs/STATUS.md): where things stand. One page.
3. [docs/BACKLOG.md](docs/BACKLOG.md): what to do next. Find the first open
   package in your lane, then read its brief in `docs/briefs/` and no other.
   The brief is your instruction. A package without a brief is not ready.
4. [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md): where code lives and the
   recipe for each common change. Read it before your first code change.
5. [docs/UX-STANDARDS.md](docs/UX-STANDARDS.md): read before any editor UI
   work.
6. [docs/PARITY-PLAN.md](docs/PARITY-PLAN.md): how far each area is from
   parity with Unity and Unreal, and the phases. Each job is a row in
   `docs/parity.csv`, each budget a row in `docs/budgets.csv`, and each
   leftover a row in `docs/follow-ups.csv`.

### Who owns which plan document

The user set this on 2026-12-04
([decision](docs/decisions/2026-12-04-plan-document-owners.md)). Add a link
into another owner's document if you need one; put your text in your own.

| Document | Owner | Holds |
| --- | --- | --- |
| `PARITY-PLAN.md`, `parity.csv`, `budgets.csv` | Parity session (Claude) | Parity with Unity and Unreal only |
| `DIRECTION.md` creator sections, `GUIDANCE-ROLLOUT.md` | Sol session | Where creators get stuck; the AI authoring rollout |
| `BACKLOG.md` | Shared | Edit only your own lane's section and rows |
| `follow-ups.csv` | Shared | Append rows; change the status only of your own packages' rows |
| `ARCHITECTURE.md`, `STATUS.md` | Shared | Small edits |

Do not read `docs/archive/` (it holds the old roadmap, its review and the
project history), `docs/evidence/`, `docs/workflow/` or old files in
`docs/plans/` unless something links you to a specific section. They are
history, they are large, and they describe ways of working that no longer
apply. Check the code before believing any document about what the code does.

## Codex engineering roles

GPT-6.2 Sol Medium at Standard speed is the project default. Use Sol High
or Extra High when the work needs deeper investigation, Terra for visual
verification and Luna for edits and checks with an explicit rule. Follow
[Models and helpers](docs/PLAYBOOK.md#11-models-and-helpers) for delegation,
independent review and Astra escalation. The lead owns final checks. The user
owns product direction and final decisions.

## What the user requires

These are confirmed by the user. Do not trade them away.

- Parity with Unity and Unreal in features and in everyday editor experience.
  A creator from either engine should feel at home at once. Small
  quality-of-life behavior and keyboard use (Enter submits, Escape cancels,
  Tab traverses, shortcuts are discoverable and remappable) are part of every
  feature, not polish.
- Performance and efficiency are core requirements. Lean code, measured.
- Rot should deliver recognizable visual quality across different art styles.
  Keep authored appearance stable across fidelity settings. Compare established,
  adapted and bespoke technology on measurable product value. The
  [rendering direction](docs/RENDERING.md) sets out the defaults and experiments.
- Both workflows are first class. The editor works fully without any AI.
  Treat connected agents as developers of the same project. A creator can
  switch between the editor and an agent in the middle of a change.
  Make connecting an AI app as hands-off as possible and keep each edit
  and handoff quick. Expose the project state
  an agent needs to act and see the result. Offer useful next steps as
  options, with room for other tools, workflows and creative choices.
  [Shared editing and agent visibility](docs/DIRECTION.md#shared-editing-and-agent-visibility)
- The editor UI follows industry standards and looks finished. Clean, simple,
  readable.
- The Rot brand is part of the appeal: visually appealing, the rot motif used
  subtly. It is visual only: wording is plain and the same in every style
  (2026-12-04). It is opt-out: a plain interface must be available.
- Spend effort on features and fixes that change the product. Do not build
  elaborate supporting process.
- Compatibility with previously created Rot projects is optional during
  current development (2026-12-10). Choose the clean design and update
  bundled examples and fixtures with any format change.
- Breadth first (2026-11-23, reaffirmed 2026-12-02). Bring a missing or
  prototype area to a sufficient state, then move to the next
  underdeveloped area. Do not chain refinements of an area that is already
  usable; add a row to [follow-ups.csv](docs/follow-ups.csv) for a later pass.
- Cost-efficient models must be able to implement the plan properly
  (2026-11-27). Every package therefore has a brief with verified facts,
  ordered steps and checks that can fail.
- Rust, Vulkan, an open project, creators own their own game logic, and
  lighting, shaders and textures are core, with LOD and ray tracing later.
- Be honest in every report: say what was verified and how, and never present
  an agent's choice as the user's decision.

[docs/DIRECTION.md](docs/DIRECTION.md) has the dated history of these.

## Testing on the user's desktop

The user works on Hyprland workspace 1. While they are using the computer,
editor test windows must open on workspace 2 without switching workspace or
taking focus. [`scripts/ui_drive.py`](scripts/ui_drive.py) does this; use it
instead of launching the editor yourself.

- Never send global keyboard or mouse input. Use only the app-scoped events
  the tool sends to the test window.
- Never read or change the clipboard, and never touch the user's own windows
  or projects.
- Rendering on a hidden workspace can be throttled. Do not report frame
  rates from it as performance evidence.
- When the user says they are away, a focused test window is allowed
  (`--foreground`). The tool closes its window when it finishes; confirm the
  user's original workspace and window are active again, and stop if the
  user becomes active.
- Injected events are not a human walkthrough. Do not call them one.

## Commands

```sh
python3 scripts/check.py --base main          # the gate: format, Clippy, tests, docs
python3 scripts/check.py --gpu                # offscreen Vulkan probes; needs the GPU
cargo test -p <crate> <test-name>             # one test while iterating
cargo build -p rot-editor --features inspection
python3 scripts/ui_drive.py --help            # drive and screenshot the editor
python3 scripts/tidy.py                       # list leftovers; removes nothing by default
```
