# Playbook: how to work on Rot Engine

Adopted 2026-11-17 at the user's request for a lean way of working that any
agent (Claude Code or Codex, strong model or mid-tier) can follow. Revised
2026-11-27, at the user's request, so that cost-efficient models can
implement packages on their own. If another document disagrees with this one
about *how to work*, this one wins.

The user's instruction in one line: **spend effort on features and fixes that
change the product, not on supporting process.**

## 1. Start of a session (10 minutes, no more)

1. `git status --short --branch`, `git log --oneline -5`. The **trunk** is
   named under "Where to work" in [STATUS](STATUS.md). Fetch before choosing
   a package so the backlog and its claims come from current trunk.
2. Read "Now" and "Known problems" in [STATUS](STATUS.md).
3. Open [BACKLOG](BACKLOG.md). Take the first `open` package in your lane,
   unless the user asked for something specific. With no lane given: the
   Repair lane until it is empty, then the UX lane.
4. Read that package's brief in `docs/briefs/`. Read no other brief.
5. Read [ARCHITECTURE](ARCHITECTURE.md) before your first code change. If the
   package touches the editor UI, read [UX-STANDARDS](UX-STANDARDS.md).
   Use sections 6 through 7 for authoring and verification, and section 11
   when choosing models or handing off an assignment.
6. Check the brief's **Facts** against the code. If one is wrong, correct
   the brief in its own commit, then go on. If the brief's design no longer
   fits the code, stop and follow [section 10](#10-briefs).
7. Claim the package: set its status to `in progress — <model>, <date>` and
   commit that one line on the trunk, so other agents see it.

Do not read `docs/archive/` (old plans, the old roadmap and the project
history) or `docs/evidence/` unless your brief links to a specific section. They are
history and cost tens of thousands of tokens.

A helper with an assigned revision and scope starts at the supplied paths
and uses the relevant playbook sections. The lead does the package startup
and owns its status.

## 2. The loop for one package

1. **Follow the brief.** Do its steps in order. It names the reference
   behavior, the files and the checks.
2. **Look at what exists.** Run the editor with
   [`scripts/ui_drive.py`](../scripts/ui_drive.py) and view the screenshots.
   Read the code the brief names.
3. **Build a thin end-to-end version first.** Data, runtime, editor control,
   MCP, save and reopen, built game, in that order, as far as the package
   reaches. Get one real example working through all of it before widening.
4. **Use it.** Add the feature to the sample project the brief names and run
   it in the editor and in the built player.
5. **Protect it.** Write the tests the brief lists. Run the gate.
6. **Finish.**
   - Go down the brief's **Done when** list. Every item is met, or the
     package is not done.
   - Delete the brief file. Remove the package's row from its lane and add
     its id to the phase's line under Done in BACKLOG.
   - Update STATUS if what a creator can do, or a known problem, changed.
   - Commit, merge, push. Report in a short paragraph: what a creator can
     now do, how you checked, what you did not check.

A package should fit in one working session. If it will not, do its steps in
order as far as you get, commit, set the status back to `open`, and say in
the commit which step is next.

## 3. Definition of done

A package is done when its brief's **Done when** list is met and all of
these that apply are true. Name what you skipped in the commit message. If
an item applies and cannot be met, the package stays open.

- A creator can do the thing in the editor, in the place and with the name a
  Unity or Unreal user would expect.
- It is reachable by keyboard, and Undo reverses it as one step.
- It survives Save, close, reopen. It works in a built game if it is a
  runtime feature.
- An AI client can do the same thing through MCP and can discover it, unless
  the package is purely visual.
- The active phase's sample project in `examples/` uses it.
- Nothing a creator could do before is gone. If the package removes or
  replaces a surface, the commit lists what was removed and where each
  capability went.
- It stays inside the [performance budgets](PARITY-PLAN.md#5-performance-budgets).
  If you touched a hot path, measure in a release build before and after.
- You looked at the screenshots and it passes the
  [UI review checklist](UX-STANDARDS.md#10-ui-review-checklist).
- The creator guide and `docs/LUA-API.md` say how to use it.
- `python3 scripts/check.py --base <trunk>` passes, and
  `python3 scripts/check.py --gpu` if you changed what is drawn.

## 4. Quality bars, with the mistakes this project has already made

| Bar | What it means | The mistake to avoid |
| --- | --- | --- |
| Match the reference | Unity and Unreal conventions are the spec for names, placement, shortcuts and defaults. | Inventing terms and flows. An Apply button on the Inspector. |
| Whole slices | A feature is engine, editor, MCP, save, build and guide. | Components an AI app cannot discover. Features no guide mentions. |
| General, not bounded | Build for real projects. Limits are large and soft. | 16 KiB scripts, 10-second sounds, 16 Animators, box and sphere colliders only. |
| Nothing lost | A rewrite keeps what worked. | The editor cutover that deleted docking, layouts and the Game tab while STATUS still said done. |
| Checks that can fail | A test proves something only if it fails when the feature breaks. | Pixel checks that pass by `u8` wraparound. A benchmark run with ten times the shipping limits. |
| Show, do not explain | The UI makes state obvious. Detail goes in tooltips and the Console. | Paragraphs of text under panels and in the status bar. |
| Fast | Interactions feel instant; idle costs nothing. | Each package adding per-tick work until the budget is gone. |
| Honest | Say what was verified and how. | Calling injected-input tests a human walkthrough. Marking a phase done on the implementer's word. |

## 5. Stop signs

If you catch yourself doing one of these, stop and do the thing on the right.

| You are about to… | Do this instead |
| --- | --- |
| Start a package that has no brief | Stop. See [section 10](#10-briefs). |
| Mark a package done with a Done-when item unmet | Leave it open and say which item is missing. |
| Write a paragraph in BACKLOG or STATUS | One status phrase. The detail goes in the commit message. |
| Commit code with an empty message body | Write what changed, the commands you ran and their results. |
| Write hash manifests, receipts, audit folders or "evidence" documents | Put the commands you ran and their result in the commit message. |
| Change a scene or catalog format | Choose the simplest shape for the current format and update the bundled examples and fixtures. See [A2](ARCHITECTURE.md#7-decisions). |
| Add a refusal for content you do not support yet | Import what you can, show one warning in the Console, keep going. |
| Add a fixed limit a normal project could hit | Use a generous safety limit. See [A12](PARITY-PLAN.md#4-architecture-decisions). |
| Add helper text to explain a control | Rename or redesign the control. Use a tooltip if detail is still needed. |
| Add a toolbar row, a top-level button or a new panel for one feature | Put it where the reference engines put it. |
| Grow a file that is already over 3,000 lines | Put the new system in its own module. |
| Build a framework or a harness "for later" | Write the direct code for today's feature. Extract on the third use. |
| Leave fixtures in `/tmp`, or a worktree, or a branch | Use `target/tmp/`, delete it when done, merge and delete the branch. |
| Start the next package's work inside this one | Finish and merge yours. Then claim the next. |
| Change how AI apps are trusted as a side effect | Only in a package that says so, with a decision note and a review by the strongest model. |
| Ask the user to choose an implementation detail | Choose what Unity does, note it in the commit, continue. |

## 6. Two workflows, one editor

Every authoring feature serves both of these:

- **By hand.** The creator uses the editor directly.
- **With an AI app.** A creator prompts an external client or, in the
  [planned panel](DIRECTION.md#work-with-an-agent-inside-the-editor), a supported
  local agent. Both routes use MCP to edit the open project. The creator can
  tweak the same scene by hand in between and use the same scene Undo history.

Rules that keep the second workflow good:

- New editor commands go through the shared command layer so the menu item,
  the shortcut and the MCP tool are the same code path.
- Prefer a few general MCP tools over one tool per feature. A new component
  type must not need a new tool, and must appear in the component catalog
  that `rot_tools` serves.
- Project data lives in readable files that an AI coding tool can also edit
  directly; the editor reloads them.
- For each creator-facing capability, try the job from a client that has
  only MCP. Can it discover the operation, supply the right project or
  revision, act, and tell from the result what to do next? That applies
  to imports, diagnostics, profiling and builds as well as scene edits.
  Return progress for long jobs and useful locations or IDs on failure.
  Reuse the ordinary editor path, its Undo semantics and its existing
  approval scope. Run the manual path with the agent disconnected. Record
  any step that still requires file access, a terminal or a human handoff.
- For shared authoring, interleave the two developers on the same object.
  Let the creator change it after the agent reads it. Show that a stale
  edit preserves the creator's work, the agent can reread and continue,
  and the creator can adjust the result with ordinary editor tools.
  Give each side the evidence needed for the next edit. Keep hints optional
  and distinguish a suggested technique from a validation requirement.
- Test the AI route with a real client once per package that adds authoring
  surface. Use a throwaway project with a project-level MCP config. Do not
  edit the user's own AI app configuration without asking.

## 7. What to verify, and with what

On the creator's shared laptop, Codex and Claude use the same local Cargo profile to keep the desktop responsive. When `~/.config/rot-engine/builds/cargo.toml` exists, a new independent Rot checkout can link its `.cargo/config.toml` to it. Nested checkouts inherit it. Preserve existing Cargo settings. Run independent full gates in hosted CI and reserve quiet local runs for native checks and GPU timings.

| Check | Command | When |
| --- | --- | --- |
| Gate: format, Clippy, affected tests, Markdown | `python3 scripts/check.py --base <trunk>` | Before every merge. Without `--base` it checks only uncommitted changes. |
| GPU probes | `python3 scripts/check.py --gpu` | When you change `rot-render`, a shader, or what goes into a draw frame. Needs the Vulkan GPU. |
| Gallery frame budget | `python3 scripts/check.py --gpu-timing` | When checking Gallery frame cost. Prebuild and run on a quiet reference GPU as described in [TESTING](TESTING.md#gallery-frame-budget). |
| One test while iterating | `cargo test -p <crate> <name>` | While the behavior is changing |
| See and drive the editor | `cargo build -p rot-editor --features inspection` then `python3 scripts/ui_drive.py --help` | Every UI change. View the PNGs. |
| Keyboard reach | `python3 scripts/ui_drive.py … tabwalk:200` on a small scene | Every new panel or dialog |
| Runtime speed | `cargo test --release -p rot-behavior --locked -- --ignored --nocapture bench_10k_script_updates_per_frame bench_1k_active_rigid_bodies` | When you change the tick, Lua, physics or animation |
| Render speed | The benchmark commands in `crates/rot-render/README.md` | When you change the renderer |
| AI route, end to end | `python3 scripts/mcp_smoke.py` | When you change the bridge, approval, an MCP operation, viewport capture, or where the viewport is drawn |
| Real AI client | Claude Code or Codex against a running editor, private config, throwaway project | Once per package that adds authoring surface |

Tests: write the ones the brief lists, and any other that protects behavior
a creator depends on. Prefer one test through the real command path over
many unit tests of internals. [TESTING](TESTING.md) has the detail.

The editor test window opens on Hyprland workspace 2 without taking focus;
`ui_drive.py` does this for you and opens a disposable copy of the scene.
Never send global keyboard or mouse input and never touch the user's
clipboard or their open windows. Timings from the hidden workspace are
throttled and are not performance evidence.

## 8. Documentation you maintain

| File | What you write | Limit |
| --- | --- | --- |
| [BACKLOG](BACKLOG.md) | Your package's status phrase; a finding that needs ordering or action as one line under Inbox | 14 KB, enforced by the gate |
| [follow-ups.csv](follow-ups.csv) | One row for each thing your package left out, did not verify, or got wrong: `area` (a scorecard row), `kind` (left out, not verified, flaw), `item`, `from` (package), `size` (small, package, hardware, user), `status` (open, planned, done, dropped). Search it by area; do not read it whole. Set `done` or `dropped` instead of deleting | 200 characters a row, columns checked by the gate |
| [STATUS](STATUS.md) | What works now, known problems, what is not verified | 6 KB, enforced by the gate |
| Creator guide and `docs/LUA-API.md` | How a creator uses the feature | When behavior changed |
| [ARCHITECTURE](ARCHITECTURE.md) | The map and recipes | When you add a crate, a system or a step to a recipe |
| `docs/decisions/` | A decision that changes architecture, a file format or the AI trust model | Under 40 lines |
| Commit message | Subject starting with the package id. Body: what changed, the commands you ran with their results, benchmark numbers, what you did not check | Required for every commit that touches `crates/` |

Nothing else. No per-package plan documents, evidence documents, delegation
logs or model-routing records. Write dates as `2026-11-17`. Mark who
decided: *user* or *agent*. Never state that the user approved something
they did not.

## 9. Who decides what

- **You decide** implementation details inside the brief, following the
  reference engines. Note anything a later agent would otherwise have to
  rediscover.
- **The brief decides** names, API shapes, fields, defaults and what is out
  of scope. Do not change those on your own.
- **Ask the user** before: anything destructive to their files or projects,
  installing system software, editing their own AI app configuration,
  changing brand assets, or reordering the phases of the plan. Git work
  needs no permission: the user asked on 2026-11-17 for fully autonomous
  pushing, pull requests, reviews, merging and branch hygiene.
- **Changing the plan.** Add a line under **Inbox** in BACKLOG with your
  reason. Do not reorder a lane yourself unless a package is blocked.

## 10. Briefs

A brief is the whole instruction for one package: Outcome, Why, Facts, Do,
Done when, Not now, and the Sample line. It is one file in `docs/briefs/`,
under 6 KB, and it is deleted when the package is done.

Use **Why** to say what the creator is trying to make and what slows them
down at that stage. In **Done when**, pick evidence that fits the job. A
first-session feature might end when the creator plays a mechanic of their
own. A reusable asset should carry an edit into a second scene. A gameplay
repair should pass the same inputs and expectations that exposed the bug.
For authoring, describe the manual path. Where work is shared, name the
state the next developer needs, where they can read it and one handoff
to try. If the package removes a repeated wait
or manual step, compare the same edit before and after.
[Shared editing and agent visibility](DIRECTION.md#shared-editing-and-agent-visibility)

- **Who writes them.** After the previous phase is reviewed, Fable in Claude
  Code or Sol in Codex writes briefs from the code. Choose the reasoning
  effort and any design review under [section 11](#11-models-and-helpers).
- **Make the first step runnable.** Name the owning path, symbol and an
  existing test or example to start from. Give the exact command and
  expected result when known. For behavior changes, name the old behavior
  to preserve and one result that would expose the regression. If a part
  fits a different model, give it an independent edit and check in **Do**.
- **An implementation worker may write a brief** only for a package whose whole
  shape is a recipe in [ARCHITECTURE](ARCHITECTURE.md): one new component,
  one new Lua function, one new command. Copy the structure of an existing
  brief. The lead owns briefs that add a system, change a file format,
  change AI trust or redesign a surface. AI trust changes also require the
  independent review in section 5.
- **When no ready brief is left in your lane,** take another lane. When none
  is left at all, stop and tell the user a planning pass is needed.
- **When a brief is wrong.** A wrong fact: fix it and continue. A wrong
  design: stop, set the status to `open`, add an Inbox line saying what does
  not fit, and take the next package.
- **Exit packages** end at `review`. A different session inspects the
  required evidence for the candidate revision, reruns the exit checks,
  and sets them done. Use the independent review and escalation rules in
  section 11. The implementer never closes a phase.

## 11. Models and helpers

**Codex.** The trusted project's [configuration](../.codex/config.toml)
starts at GPT-6.2 Sol Medium and Standard speed. Use a single agent for
routine packages. Raise reasoning effort when diagnosis or integration
needs it. Use Standard for development and reviews unless the user asks
for higher speed. Check the model and speed in an existing thread before
a long run. Speed and model selections can carry over from earlier work.
[Codex models](https://learn.chatgpt.com/docs/models) · [Speed and usage](https://learn.chatgpt.com/docs/agent-configuration/speed)

| Role | Typical work |
| --- | --- |
| Luna Low · `rot_mechanical` | Apply a specified rename or fixture edit, or check named inputs against explicit rules |
| Terra Medium · `rot_visual` | Inspect screenshots and replay named editor states using the desktop rules in AGENTS |
| Sol Medium · lead or `rot_support` | Routine packages, focused source research and regression tests that need judgment |
| Sol High · `rot_implementer` | Bounded implementation or debugging with several interacting parts |
| Sol Extra High · lead or `rot_reviewer` | Cross-system design and diagnosis, independent review of risky briefs, diffs and phase exits |
| Astra High · `rot_critical_review` | High-consequence review and unresolved escalations |

1. **Delegate an independent assignment when it saves time or context.**
   Keep coupled edits together. Give a fresh helper the candidate or base
   SHA, worktree, named files or captures, exact task, and checks with
   expected results. Keep at most two implementing helpers on separate
   lanes and worktrees. Read-only helpers can inspect the supplied revision
   or captures in place. The lead integrates and verifies the final diff.
2. **Keep evidence small and reusable.** Start at the brief's paths and
   search by symbol. Quote only the relevant part of a log and keep the
   full output in a file if diagnosis needs it. A helper returns findings
   or changed paths, checks and outcomes, and any remaining blocker.
   Share the results for the same revision when they cover the check.
3. **Escalate a concrete question.** Move from Medium or High to Sol Extra
   High when a reproducible failure still has no cause or two materially
   different attempts fail. Use an independent Sol Extra High review for a
   phase exit or risky brief. Bring in Astra when a consequential defect
   or regression remains unexplained after that investigation, or when a
   change puts memory or thread safety, GPU synchronization, engine
   invariants, fundamental public interfaces, hard-to-reverse dependencies
   or AI trust at risk. Give Astra the exact question, candidate revision,
   reproduction or measurements, and Sol's findings. The lead owns the
   applicable checks in section 7. Keep required reviews open if the
   necessary evidence or reviewer is unavailable.

Use the named roles when available. If a client exposes only explicit
model and effort selection, use the corresponding pair with a fresh
assignment. If Terra or Luna is unavailable, Sol can do the assignment.
For visual work, give Terra the captures and expected states, and use
the app-scoped test route in section 7 if more evidence is needed.

**Claude Code.** Use Fable for briefs, architecture, hard bugs and review of
phase exits or risky changes. Use Opus or Sonnet for implementation, Haiku for
code motion, renames and fixtures, and a visual-capable model for screenshot
sets. Use a read-only search agent to map unfamiliar code. The two-helper
limit and the lead's verification duties apply here too.

A helper's sandbox may refuse `git bisect run`, a commit message from a
heredoc and chained git commands: it bisects by hand and writes the message
to a file for `git commit -F <file>`.

**Autonomous runs** (user, 2026-11-22). Repeat the loop in section 2 while
the user's run limit permits. The goal of each round is the next brief; do
not invent slices. A coordinator, when there is one, checks the Done-when
list itself, runs the gate on the merged trunk, and only then starts the
next package.

## 12. Git and the machine

- One trunk, named in STATUS. Branch `work/<package-id>` from it, merge back
  when the package is done, delete the branch, push.
- One session at a time works in the main checkout. A second session running
  at the same time needs its own worktree, or the two overwrite each other's
  files: `git worktree add ../rot-<lane> -b work/<package-id> main`. Build
  and test there, merge to the trunk, then `git worktree remove
  ../rot-<lane>`. Run at most one session per lane and two lanes at once.
- Commit as you go. Do not rewrite history on the trunk. Do not leave work
  only in a stash or a worktree.
- Temporary projects and fixtures go under `target/tmp/` in the checkout,
  never in `/tmp` (it is memory on this machine) and never beside the
  repository. Delete them when the package is done.
- Do not create a worktree for a measurement. Build the before and after in
  the same checkout, one after the other.
- `python3 scripts/tidy.py` lists leftovers. Run it at the end of a package
  and remove what is yours, by name. Its `--apply` leaves anything younger
  than a day alone, so it cannot take another session's worktree.
- `python3 scripts/clean_builds.py --apply` removes build output no build
  has used for a week, in this checkout and its `.claude/worktrees`. It
  skips a `target/` that is building, so a daily timer can run it.

## 13. Known gotchas

- **`ui_drive.py` on the hidden workspace.** The test window never has OS
  focus, so the editor ignores keyboard shortcuts there; test shortcuts
  in-process (see the `workspace.rs` tests). Screenshots taken after
  key-only input can be stale frames. `click:` matches the first control
  with that exact label (use `LABEL#2`); menu items' labels include their
  shortcut text. A field with an accessible name is found by that name
  ("Position Y"), not by the number it shows; the Windows smokes click by
  label too, so check them when you name a control. Pointer drags use `down:`, `move:` and `up:`; the
  window is never focused, so code that cancels on `!input.focused`
  cancels every injected drag. The driver starts the editor with Mute Audio
  on, so Play makes no sound; leave it on.
  The Inspector's text fields keep a typed draft only while the window
  is focused (`Response::has_focus`), so the hidden window cannot type
  into them; test typing with a focused `egui` context, as
  `component_declared_properties.rs` does.
- **egui focus.** A widget sensed without `FOCUSABLE` drops focus, and
  allocating an extra widget shifts auto ids so the focused one loses
  focus next frame; give helper widgets explicit ids (`ui.interact`). A
  focus move made at the end of a frame is reset; replay it at the next
  frame's start (`focus::move_on_next_frame`).
- **Draw order is behavior.** Panels see a key in the order they draw.
  Moving a panel changes which one handles Escape first.
- **egui responses.** Between frames, `read_response` reports the frame
  before the last. A test that waits for a change draws one more frame first.
- **egui_tiles.** Hiding a tile in the middle of a frame panics in debug
  builds. Queue the change and apply it at the start of the next frame.
- **Colours.** A near-black background and the dark theme surface look the
  same in a screenshot. Read a pixel's value when a panel background or a
  token matters.
- **Fonts.** Inter and the egui fallbacks lack some symbols (▾ ⋯ ✖ ⓘ).
  Check a glyph with `fontTools` before using it, or paint it.
- **Pixel comparisons.** Convert `u8` channels to `i32` before adding or
  subtracting. A debug build panics on overflow; a release build wraps and
  the assertion passes for the wrong reason.
- **Benchmarks.** Use `Limits::default()`. Close other heavy programs.
- **Bisecting a test.** `cargo test <filter>` exits 0 when no test matches,
  so an old commit without the test looks good. Treat a step as good only
  when the output says `1 passed`, and skip a commit that does not build.
- **Flaky tests under load.** `connection/worker.rs`
  `conflict_never_reads_back…` and `bridge.rs` `enrolled_local_transport…`
  failed once each under heavy parallel load; if the gate fails only there,
  rerun once and add an Inbox line if it repeats.
- **Vendored crates.** Read `ROT-PATCH.md` in the crate before upgrading.

## 14. When the user gives feedback

Treat it as the highest-priority input. Fix small things immediately. For
anything larger, add a one-line **Inbox** item in BACKLOG quoting the user's
words, and tell them where it sits in the order.
