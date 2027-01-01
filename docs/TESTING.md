# Testing policy

> **2026-11-17.** The [PLAYBOOK](PLAYBOOK.md) decides how much to verify and what to write down. This file is the detail of the gate and the risk-specific checks; where they differ on process, the playbook wins.

Adopted 2026-11-04 under the user's request for diligent verification with minimal overhead. This is the single policy; [the testing skill](../skills/rot-testing/SKILL.md) applies it during development.

## Principles

Protect behavior, not test counts. Select checks by changed behavior and dependency impact. Keep frequent feedback fast; isolate expensive evidence without making it optional when relevant. A failed or missing required check is never a pass. Avoid duplicate verification of unchanged final inputs.

### Check the notices that travel with a game

Run `python3 scripts/dependency_notices.py --check` for the workspace
and `python3 scripts/game_notices.py --check` for exported games.
To regenerate, run both without `--check`. Review changed texts before
committing them. The editor embeds the game file at compile time.

Check the locked player on Linux x86-64 and both Windows x64 toolchains,
alone, with the editor and adapter, and in workspace builds with default
and all features, including inspection. Shared
features can add dependencies. Inspect new source files with separate
credits. Check the header ranges in `scripts/dependency_notices.py` after
updates. The [common](../packaging/license-sources.json) and
[Windows](../packaging/windows-license-sources.json) manifests pin
supplements. Record versions, sources and SHA-256 digests. A passing
comparison establishes byte coverage for this inventory. Review the
terms of the distribution separately.

## Verification lanes

| Lane | Trigger | Required evidence |
| --- | --- | --- |
| Documentation | Only recognized docs/skills changes | Local links/whitespace, human review of accuracy; skill validator when skill metadata changes. No Rust build. |
| Focused development | Iterating on a known behavior | The relevant existing or newly justified regression test; expand only when results or changes warrant it. |
| Change gate | Ready for handoff/PR | Formatting, strict Clippy, tests for affected workspace packages plus reverse dependents; docs checks. Shared build/configuration, unknown paths or uncertain scope select full workspace. |
| Risk-specific | Change touches a sensitive boundary | Additional checks from the matrix below, required for that change before acceptance. |
| Broad validation | Release candidate, toolchain/dependency changes, structural changes; periodic CI once introduced | Full workspace plus supported platform/feature/hardware coverage relevant to release. Avoid exhaustive feature cross-products. |

With `--base`, a local run also fails when a commit that changes `crates/` has an empty message body; hosted runs skip that check because trunk commits cannot be amended. `docs/STATUS.md`, `docs/BACKLOG.md` and each brief have byte limits.

The Linux GitHub Actions workflow in `.github/workflows/ci.yml` calls the same runner against the actual PR base SHA or previous push SHA, with full scope for initial publication/manual dispatch. Rot is [Linux first](decisions/2027-01-01-linux-first.md): a failed Windows part is shown but does not make the run red. The Windows checks run as four parts side by side; a new step's `if` names its part, and only main saves builds for later runs. Report hosted results in the commit or handoff; configuration alone is not a pass. There is no merge queue, GPU suite, scheduled job or supported release matrix. CI does not duplicate overlapping checks by default. Full validation is not automatically a GPU/performance/platform audit.

When only Markdown under `docs/` changed, the hosted job runs the Markdown
gate without native package installation, the Rust toolchain, the Cargo
cache or dependency inventory generation. Other paths retain normal setup,
including vendored Markdown that may supply license text.

## Commands

```sh
# Local edits, including staged/unstaged/untracked files
python3 scripts/check.py --dry-run
python3 scripts/check.py

# Whole PR: use the fetched, actual target reference (example only)
python3 scripts/check.py --base origin/main --dry-run
python3 scripts/check.py --base origin/main

# Conservative full workspace verification
python3 scripts/check.py --full

# Offscreen Vulkan probes in rot-render, in a debug build; needs a GPU
python3 scripts/check.py --gpu

# Gallery frame budget in release, on a quiet RTX 4060
python3 scripts/check.py --gpu-timing

# Runner regression checks when selection/execution tooling changes
python3 -m unittest discover -s scripts/tests -v
```

Source archives without root-owned Git metadata select full verification, including with `--full`; no manual Git initialization is needed. Their Markdown inventory walks the source itself, excluding root `target/` and Git metadata. An unrelated parent checkout is not used. Git remains a prerequisite; `--base` requires an actual checkout/worktree and fails for an archive. Corrupt own metadata fails visibly instead of becoming archive/unborn mode.

Default base is HEAD. The runner includes changes since the merge base plus working-tree/index/untracked changes, including deleted paths. Before the first commit it selects full scope. An explicitly supplied invalid base fails. It computes Rust reverse dependencies from Cargo metadata; it cannot infer semantic dependencies, external consumers, feature-gated integration or GPU behavior. Review the plan and broaden manually when these matter. A printed dry plan does not execute checks.

The runner uses Cargo's normal incremental cache and `--locked` for builds/tests. Missing Cargo/toolchain, stale lockfiles and nonzero child exits are visible failures. Bootstrap commands for a deliberately changed dependency/lockfile must be explicit in the task evidence. No pass-result cache or silent retry loop exists.

Formatting uses ordinary `cargo fmt` for the full virtual workspace (which has no `default-members` restriction), or explicit affected packages. Do not add `--all`: Cargo also traverses excluded vendored path dependencies under that flag. Preserve their upstream bytes and review declared patches instead. If a future workspace adds `default-members`, update full formatting selection to explicitly enumerate every member.

## Risk-specific evidence

| Change | Additional evidence, when applicable |
| --- | --- |
| Arithmetic or simulation ordering | Invariants, boundary/overflow cases, fixed input replay; release-profile test when optimization/overflow semantics are relevant |
| Serialization, save formats, migrations | Roundtrip current data, failure atomicity and corrupt or truncated inputs. Use older fixtures for versions the change explicitly supports. |
| Commands, undo, MCP and permissions | Valid/invalid transactions, stale revisions, authorization boundaries, bounded output; one small transport smoke for changed wire behavior |
| Unsafe code, FFI, resource ownership | Targeted safety review and relevant sanitizer/Miri checks where supported; Miri does not validate Vulkan driver behavior |
| Concurrency | Adversarial ordering or model checking where feasible, bounded stress; repeated success alone does not prove race freedom |
| Vulkan/rendering | Validation layers and synchronization diagnostics, representative device smoke, resize/shutdown; image comparisons only for meaningful visual contracts with documented tolerance |
| Performance claims | Release build; fixed workload, hardware/configuration, warmup/repeats and noise reported; compare before/after and verify correctness |
| UI/UX | Exercise the changed user journey, error/recovery and keyboard interaction; use targeted visual inspection, not screenshots of every widget |
| Tooling/test selection | Temporary-repository tests for classification, dependency closure, base resolution and failure propagation; runner changes conservatively trigger full scope |

Several later subsystems do not exist yet. Add executable checks alongside the feature they protect; do not prebuild speculative infrastructure. Unavailable required hardware/tools must be recorded as an unresolved validation gap and resolved before claiming that support/release criterion.

Run a shared UI journey in one representative appearance. Add a focused check
in another appearance only when a concrete palette, wording, artwork or
control-state difference could change the result. For example, check focus
contrast in the affected palette or wrapping in both wording variants. A
shared command, saved result, Play, Build, audio or MCP behavior needs one
functional proof.

Use focused tests for permutations that share a code path. Keep native
checks for distinct ownership or integration boundaries, such as device
failure or a compositor transition. Combine native, real-client and
save/reopen or Build checks in one disposable scenario when that covers
each changed contract. Reuse verified evidence when its relevant inputs
are unchanged.

## Release measurements

Choose the endpoint that answers the performance question. CPU tessellation,
rendered capture with readback, and compositor presentation measure
different work. For a comparison involving GPU, compositor or audio
behavior, smoke both cases first. Confirm the real backend, matched
workload and drawable size where applicable, and working timing or output
capture. Reuse an existing fixture and measurement path when possible.
If the setup fails repeatedly, switch to a known method that answers the
same question, or record the gap before claiming support.

Measure repeatable costs on changed hot paths, such as per-tick Lua work or
scene transactions that scale with selection size. Carry a benchmark over
to an unchanged path only when it provides a control. An idle benchmark
needs an idle risk such as a new repaint, poll or scan. Confirm that both
timed cases still produce the expected result.

### Gallery frame budget

The offscreen Vulkan suite checks the Gallery's rendered colors, effects and
debug views. Run its 16.67 ms timing check separately when assessing Gallery
frame cost. Build with
`cargo test --release --locked -p rot-render --lib --no-run` before the quiet
interval. On the reference RTX 4060, let builds, other probes and GPU workloads
finish, then run `python3 scripts/check.py --gpu-timing`. Keep the adapter and
per-batch output with the revision. At each resolution the runner warms up 10
frames and measures 60 in each of three batches. At least two batches must
meet both the frame median and the sum of the CPU prepare and GPU scene p95
limits. Attribute timings from a shared or busy machine to that run's
conditions. If a quiet candidate fails, measure its base with the same release
profile, Vulkan device and workload before attributing the failure to the diff.

## Feedback budgets and suite growth

Initial engineering targets, not measured service guarantees: warm local change gate under 30 seconds, typical hosted PR gate under 2 minutes when CI exists. Record cold builds separately. Exceeding a budget triggers investigation, not automatic failure, test deletion or skipped checks. Prefer fixture reuse, less process startup, narrower valid dependency scope and elimination of duplication before adding parallel jobs.

Each added test must protect a named failure mode. Prefer one table-driven invariant test over many nearly identical examples. End-to-end tests should protect wiring, exit behavior or workflow contracts that lower layers cannot. Do not duplicate a complete input matrix at every layer. No universal coverage threshold, compulsory test for every edit, or mandatory benchmark per PR.

Use focused tests during iteration, then the selected final gate once. Root and worker must not both run the same final suite unless integration changed its inputs or evidence is inadequate. CI may independently validate remote changes; its authoritative result can satisfy review without another local replay on identical inputs.

When hosted checks are slow, compare runner setup, cache restore and save,
and gate execution separately. Measure total time before changing the
cache or test selection.

## Failures and maintenance

Fix relevant failures. Classify environmental failures separately and report them. Flaky tests are defects; do not hide them with retries. A quarantined check needs a one-line **Inbox** item in [BACKLOG](BACKLOG.md) naming the failure and what it protected. Critical coverage needs a reliable replacement before removing its blocking role.

Review slow or redundant cases when they impair feedback, when replacing an implementation, and before release. Preserve regression value when consolidating. Keep timing evidence in handoffs; avoid a permanent append-only log of every green command.

## Evidence template

Scope/base and why; commands; pass/fail/counts; wall time and cold/warm context where measured; supplemental checks; exclusions/limitations. A short task or PR paragraph is sufficient. Never copy secrets or enormous test logs into documentation.

## Native editor checks

Use `python3 scripts/ui_drive.py` to launch an `inspection` build of the editor on hidden workspace 2, click, type, take screenshots and dump the Tab order with app-scoped events only (`--help` lists the steps). View the screenshots; a passing script is not a UI review. The editor quickstart in `crates/rot-editor/README.md` is the manual journey. Keep it default-off and loopback-only. Test on disposable scenario copies. Record platform/window context and distinguish model tests, native interaction, framebuffer inspection and external human usability studies.

On the current workstation, follow AGENTS.md’s workspace-2 isolation rule. Hidden Wayland windows may stop painting, so an inspection timeout is an environment observation rather than evidence that a UI action succeeded. A temporary, editor-scoped Hyprland `render_unfocused=true` rule can permit background verification; remove it after testing and record the altered rendering condition. Do not compare those measurements with normal occluded idle behavior. AGENTS.md permits required focused tests while the user is away; preserve/restore their workspace and exact window, stop on unexpected activity and require a normally unlocked session. While the user actively uses the computer, the silent workspace2 restriction remains.

## Captured Vulkan diagnostics

Run `python3 scripts/check_vulkan_log.py PATH...` on captured stdout+stderr for native GPU checks. It fails case-insensitively on VUIDs, synchronization hazards and uncaptured validation errors, while permitting ordinary loader layer-injection notices. A previous uppercase-only check missed mixed-case Validation Error; the scanner regression protects that failure mode. Retain raw logs and state which callback/layer/profile produced them: no text scanner proves absence of errors suppressed upstream or omitted from capture. The M6 correction records the known upstream10684 filter and its removal in the bounded HAL patch. Handled invalid candidate WGSL rejection is separate from Vulkan driver validation failure.
