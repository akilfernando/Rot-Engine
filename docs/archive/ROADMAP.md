# Milestone roadmap

> **Superseded 2026-11-17.** The active plan is now the parity plan and backlog. Kept as history; do not use it to choose or plan work. See [PARITY-PLAN](../PARITY-PLAN.md) and [BACKLOG](../BACKLOG.md).

## Current delivery roadmap — 2026-11-16

**Latest engine milestone:** [imported transform animation](../plans/IMPORTED-TRANSFORM-ANIMATION.md)
is implemented on `claude/rot-next-20261117` (2026-11-17) after packaged
one-shot audio, kinematic move-and-slide, repeatable play
checks, static GLB import, articulated assembly and authored player view.
It is not yet merged into the cumulative branch.
The [status](../STATUS.md) records qualification of source and artifacts.
The [post-GLB plan](#post-glb-priority-and-next-capabilities--2026-11-16)
retains the recommended sequence. Follow-on slices are provisional.

**Latest actual-client acceptance:** essential MCP visual grounding is source-integrated through
reviewed `e5e5ad1` (cumulative `66c4c4b`), exact226-file byte equivalence verified.
Human-operated actual ChatGPT passes image-to-engine-ID points in perspective,
stale-capture refusal after native Projection change, and a fresh orthographic
point query. Image/camera/projection/selection pairing and read-only capture-bound
engine geometry IDs are accepted for authored scenes, not composited-overlay
ownership. Runtime grounding explicitly remains unsupported; projected bounds,
annotations and runtime grounding are follow-ons. No further human checks are
required for this slice. [Dated acceptance/evidence](../verification/2026-11-16-human-qualified-visual-grounding-integration.md).
Normal matched editor/MCP promotion is locally INSTALLED with rollback and scoped
post-install checks; this is not a public release or real-project enrollment.
[Local promotion evidence](../verification/2026-11-16-local-native-mcp-promotion.md).
The frozen open human trial/configuration is preserved. Broader engine/runtime
work retains the existing plan.

**Latest user-approved priority:** native-first, viewport-focused Rot Engine UI
alongside ChatGPT. Astra defines interface/implementation, then regular Sol builds.
Browser viewing remains a deferred nice-to-have, not deleted or a native-first gate.

**Connection acceptance:** ChatGPT request → select registered project → connected,
without recurring native Approve/Connect AI/browser pairing. User explicitly permits
that approval removal. Define one-time enrolled connector/project trust, exact owner
binding and revocation; do not make the older per-run prompt an immutable requirement.

**User-confirmed direction:** converge native editor, engine, MCP and browser work
into one cumulative product line, and preserve the reasons for significant
planning decisions so later work can learn from them. This section is the current
near-term plan. The older capability sequence below remains the longer-term
inventory, not a competing active schedule.

- **Where we have been and why:** [development decision record](ROADMAP-REVIEW.md#development-decision-record--2026-11-15), including a clearly labeled retrospective and the convergence decision.
- **What is actually implemented/tested/blocked:** [STATUS](../STATUS.md) and its linked evidence.
- **Architecture contracts:** [decision records](../decisions/); the roadmap links them rather than duplicating their specifications.
- **Working convergence home:** `feat/cumulative-editor-20261115`. Protected feedback candidates remain frozen references, not alternative permanent products. The matched native AI workspace/editor and MCP binaries are now installed locally with verified rollback. The actual ChatGPT trial retains its frozen registration; installing a binary does not enroll arbitrary real projects. This is not a canonical merge, full browser promotion or public release.

### Starting point before cumulative client trial: source progress is not delivered parity

The actual ChatGPT trial demonstrated native/browser approval, shared-session MCP
inspection, one edit and Undo (revisions 0→1→2), visible native/browser agreement,
and revocation. Its browser was preview-only. ChatGPT-managed startup from closed
still failed; a local diagnostic opened the editor, so that launch is not a passed
prompt-startup test. Those results are human-reported actual-client evidence,
not an inference from an automated browser.

The newer normal-workspace candidate supports camera navigation and selection.
A same-build, equal-quality hidden-workspace comparison reduced camera response
median 527.05→329.00 ms; source/live capability checks pass, but actual-client
usability is now explicitly **rejected**: the cumulative actual-client controls
work, but Akil reports a noticeable responsiveness regression against the earlier
accepted fixture. Capture completion/service pacing remains unsplit; diagnose
that path against the actual accepted reference, not an arbitrary refresh target.

The qualified hierarchy repairs are already present under cherry-picked commits;
source comparison, not ancestry alone, establishes that. The cumulative editor's
native compound edit/history/Save/fresh-reopen passes. The discovered grouped
collider-guide defect is repaired and its changed native visual behavior passes;
parent changed-risk review is GO, with the final close-selector harness failure
retained. The default native editor is now installed with rollback, verified hash
and a no-GUI executable smoke. Human acceptance and the remaining MCP/browser
workflow are still open. The gap was not simply missing source merges.

### Immediate convergence milestone

**Creator outcome:** use one identifiable editor/MCP/launcher combination to open,
organize, inspect and edit the same project beside ChatGPT in a compact native
workspace, navigate directly, Undo confidently, and save/reopen without selecting
an old demo or copying per-run capabilities. Browser viewing is optional.

| Workstream | Next bounded outcome | Current state / acceptance gate |
| --- | --- | --- |
| Native-first AI workspace — PRIMARY | Native viewport-first layout and enrolled registered-project connection, same Session/history | SOURCE INTEGRATED through qualified `1dad9d0`, byte-equivalent in cumulative branch. Astra trust review GO_SCOPED_QUALIFICATION; parent layout review and actual ChatGPT/native layout, image agreement, guarded MCP edit/native Undo PASS for the enrolled fixture. Actual same-conversation close/discard/reconnect PASS at new revision0; parent verifies the same adapter remains alive, old native absent and new reviewed native parented by that adapter, without manual MCP restart. The matched pair is installed locally. Responsiveness benchmarking and release remain open. |
| MCP visual grounding — ESSENTIAL | Pair the actual client's image/context with capture-bound engine IDs, without mutating scene/selection/history | SOURCE INTEGRATED through reviewed `e5e5ad1`, exact bytes in cumulative `66c4c4b`. Astra two-P1 closeout GO_SCOPED_QUALIFICATION; human actual-ChatGPT perspective IDs/background, stale refusal and fresh orthographic point PASS. Authored geometry only, not composited-overlay ownership; runtime explicitly unsupported. The matched pair is installed locally. This slice has completed its human qualification. |
| Cumulative engine/editor | Native nested groups, supported nonuniform leaves/attached light, shared transforms/history, Save and fresh reopen in the current cumulative candidate | Functional compound PASS; grouped-guide repair has RED/GREEN, native visual proof and parent changed-risk GO. Default native candidate **INSTALLED** with verified rollback/hash/help smoke; no extra GUI launch, physical-human acceptance pending. Final visual-run close-selector failure is preserved, not relabeled normal close. |
| Managed ChatGPT startup | Enrolled registered project cold-starts/reopens through the same actual ChatGPT conversation without recurring native approval or manual MCP restart | **PASS for the enrolled native fixture**, including parent-verified same-adapter close/discard/reconnect at revision0. Earlier diagnostic browser journey is historical, not a native-first requirement. Local installation is complete. General distribution and broader production onboarding remain open. |
| Browser view — OPTIONAL/DEFERRED | Preserve future browser use cases without blocking native-first | Measured capture repair remains in cumulative source; responsiveness unaccepted. SDK diagnostic build checkpointed/stopped, no backend runtime. Retain code/evidence; revisit on a concrete use case or user direction. |
| Intended browser editing | Future optional browser manipulation/shared Undo | **DEFERRED** with browser view, not granted by current navigation approval. AI authors through direct MCP; no silent browser editing authority. |
| Usable delivery | Promote one matched editor/MCP/launcher set, with exact versions, rollback and short changed-surface smoke | Matched editor/MCP binaries installed locally with rollback and executable/STDIO smoke. The frozen trial still uses its existing launcher and enrollment. Ordinary installed desktop launch with user preferences and broader onboarding remain open. |

These gates need not block all independent work. A desktop refusal blocks that
GUI journey, not safe headless diagnosis. Native-only improvements may be handed
off with explicit browser limitations when their own gates pass; that is a partial
delivery from the same cumulative line, not completion of the whole convergence
milestone. An aspirational 60 Hz target must not indefinitely block usable editor
capabilities, but clearly clunky controls must not be labeled accepted.

### Delivery and process rules

1. Keep one named cumulative integration home and an explicit matched artifact/launcher set. Feature branches are temporary bounded experiments or repairs; give them a path back before counting the feature delivered.
2. Distinguish source implemented, component tested, combined workflow tested, actual-client/human accepted, and installed. Record each separately; do not substitute commit/test totals for a creator outcome.
3. Freeze human feedback candidates. Integrate and qualify elsewhere, then deliberately promote the selected candidate; do not mutate a running test or carry old browser consent into a new native lifetime.
4. Check the actual intended client and ordinary startup early. A fixture, a local environment, tools/list or a successful diagnostic launch does not establish the end-user flow. State missing interactions prominently before a trial.
5. Reuse matching evidence and fix demonstrated failures. Coordinate the actual desktop opportunity instead of repeatedly attempting a refused guard. Preserve refusals and exact recovery; never lower consent, quality or safety to make a gate pass.
6. At a meaningful priority, parallel-flow, scope, architecture or promotion decision, update this plan and append the rationale/evaluation to the decision record. Do not produce paperwork for every routine fix.

### Research before implementation

The [feature parity study](../research/MATURE-ENGINE-PARITY.md) proposes a mature
3D baseline, project-dependent workflows and advanced capabilities. The
[editor study](../research/EDITOR-WORKFLOW-COMPARISON.md) proposes a baseline
walkthrough for current Rot Engine. These are planning inputs for the bounded
assembly contract below.

### Accepted assembly runtime and delivery contract

The [assembly runtime/delivery plan](../plans/ASSEMBLY-RUNTIME-DELIVERY.md) scopes
the accepted goal: author a nested mechanism, express a Group-local hinge
behavior, run it, and ship the same result standalone. Static hierarchy and
articulated delivery passed through matched kits. See the [acceptance record](STATUS-2026-11-17.md#articulated-assembly-delivery-accepted-for-the-bounded-goal--2026-11-16). This bounded follow-up leaves the
larger F4a package, prefabs and scene transitions separate. The evening
editor familiarity walkthrough is independent of implementation.

### Authored player view

[Authored player view](../plans/AUTHORED-PLAYER-VIEW.md) follows the completed
assembly goal. The selected slice persists and verifies a camera that follows
a keyboard-controlled subject in preview and relocated Linux playback.
The [implementation decision](../decisions/2026-11-16-authored-player-view.md)
records the contracts.

### Static GLB import and safe reimport

[Static glTF import and safe reimport](../plans/STATIC-GLTF-REIMPORT.md) covers
one textured model through placement, source revision, save/reopen and
standalone delivery. The [verification record](STATUS-2026-11-17.md#static-glb-import-and-safe-reimport-integrated-locally--2026-11-16)
records the production identity and failure recovery checks.

### Post-GLB priority and next capabilities — 2026-11-16

The user requested assimilation of the supplied competitive research and a plan
forward. [Research assimilation](../research/AGENT-WORKFLOW-STRATEGY.md) retains the
report, corrects consequential claims against primary sources and maps its ideas
to actual `b012e50` owners. The following is Astra's recommended sequence under
that planning request, not user approval of a new product identity or all future
subsystem contracts. It supersedes the generic “select next” paragraph here.

**Completed bounded slice:** [repeatable play checks](../plans/REPEATABLE-PLAY-CHECKS.md).
Turn already working fixed-input playback into one saved creator expectation →
pass/fail → repair workflow across ordinary editor, MCP and relocated runtime.
A cheap complete-path probe precedes UI/schema work. Stop/reselect if it requires
a second runtime or broad verification infrastructure. The opportunity cost is
one bounded slice before a missing core capability; this is justified only by
reuse and immediate value to subsequent interaction work. Human UX and gameplay
capability remain primary, and checks do not certify a whole game.

| Order | Bounded creator outcome to scope next | Selection criterion / dependency |
| --- | --- | --- |
| 1 | Repeatable play checks | Locally verified through ordinary editor, guarded MCP and relocated runtime. [Acceptance](STATUS-2026-11-17.md#repeatable-play-checks-integrated-locally--2026-11-16). |
| 2 | Collision-aware movement | [Bounded kinematic slide](../plans/KINEMATIC-MOVE-AND-SLIDE.md) covers one sphere against stationary primitive blockers. Existing overlap and typed state cover the selected occupancy workflow. Cross-binding event delivery remains a separate candidate when a creator workflow needs it. |
| 3 | Packaged audio feedback | [One-shot WAV feedback](../plans/PACKAGED-AUDIO-FEEDBACK.md) passed ordinary authoring, guarded MCP and relocated playback. The bounded output owner supports pause, resume, Stop and Reset. |
| 4 | Imported transform animation | [Bounded node-transform clips](../plans/IMPORTED-TRANSFORM-ANIMATION.md) passed real Blender import and Refresh, the ordinary native editor journey and relocated playback on 2026-11-17. [Evidence](../evidence/IMPORTED-TRANSFORM-ANIMATION-2026-11-17.md). Keyboard reach of the Inspector, an actual MCP client run and cost measurement remain open. Skeletal data/blending is separate; move it earlier only for a concrete required actor workflow. |
| 5 | Reusable composition and application continuity | Select prefab/override, scene transition, player save/settings, broader UI or gamepad slices from the actual missing workflow. Static placed GLB copies do not establish live prefabs, and editor Save is not player persistence. |
| Alongside subsequent slices | Visual baseline and usability | Normal maps/tangents, metallic/environment lighting and transparency remain required candidate slices; evaluate the next asset's actual fidelity blocker. Preserve keyboard, focus, recovery, ordinary human and MCP parity in every slice. |
| After representative content | Measured scale/LOD, then later ray tracing | Profile a named useful scene; choose culling/LOD/resource changes against equal-quality evidence. No unsupported Rust performance advantage. |

Row 5 remains provisional. After each slice,
compare the next blocker with the remaining [foundation packages](../plans/CREATOR-FOUNDATIONS.md)
and record any reorder and rationale. A short acceptance fixture is not the
substantial integrated test project: retain the user's foundation-first direction
and revisit that project's coverage before starting it. Broader target/first-run
qualification continues alongside features; publication remains separate.

Defer multi-agent merging, general query languages/subscriptions, universal edit
preview, runtime visual grounding and competitive benchmark campaigns until a
concrete measured workflow needs them. Preserve existing enrolled trust, guarded
operations, bounded queries and authored visual grounding. Neither the report nor
this plan authorizes a framework migration, per-edit approval regression, engine
restart, install, marketing publication or release. No calendar promise or
percentage of engine completion is implied.

## Retained capability roadmap

The following earlier plan and prototype history are preserved for context. Later
dated decisions above and in ROADMAP-REVIEW supersede their scheduling where stated.

Updated 2026-11-10. This is the working delivery plan requested by the user. Milestone scope is an implementation plan, not a promise of dates or already delivered capabilities. Developer experience is the primary pillar; the product is an interactive simulation and visualization engine with games as one application.

The user requested a quality-first realignment with Astra on2026-11-05 after identifying missing core capabilities. The sequence below supersedes finish-M9-first scheduling and generic long-horizon session goals. Historical M0–M8 evidence remains valid within its original scope. [Capability inventory](../ENGINE-CAPABILITIES.md) records the gaps; [reassessment](ROADMAP-REVIEW.md#quality-first-roadmap-realignment--2026-11-05) records the rationale.

## Delivery contract

Every milestone ends with something runnable or directly inspectable, a short repeatable demonstration, relevant verification, updated documentation, and explicit limitations. Completing code alone does not complete a milestone. Apply the user-confirmed [creator ethos](../DIRECTION.md#project-ethos-serve-the-creator): explain what someone can create or change with the delivered systems, and where the workflow still limits them. This clarifies the existing user-outcome gates; it does not expand milestone scope. Use [TESTING.md](../TESTING.md) to select evidence; do not add an expanding universal suite for each phase.

M0 through M8 are complete within their documented local scope; see [M1/M2 evidence](../evidence/M1-M2.md), [M3 evidence](../evidence/M3.md) and [M8 evaluation](ROADMAP-REVIEW.md#m8-completion-evaluation--2026-11-04). M9 remains incomplete as a prototype qualification track. Its human/platform/resource/compatibility gates stay in the [candidate matrix](../ALPHA-CANDIDATE.md); passing them alone would not establish the expanded creator-product baseline. The former linear M0→M9 sequence is historical, not the current capability plan. Collect UX/performance evidence with each slice, not only during release hardening.

## Quality-first capability sequence

This is the root/Astra working plan under the user's realignment authorization. Lighting/materials/textures and later LOD/ray tracing are explicitly user-required; the breakdown and order are agent-selected and revisable. Rows are capability stages, **not single session goals**. Decompose each into a written, bounded creator workflow before implementation. No dates, architecture, library or complete mature-engine feature catalog are promised.

| Stage | Creator outcome and deliberately separate slices | Dependencies and quality evidence |
| --- | --- | --- |
| V1 Textured materials | Import UV-mapped geometry and a base-color image; create/assign an opaque material and tint; edit, reopen and export the same appearance | Accepted complete within [V1 evidence](../evidence/V1-readiness.md); explicit asset/material identity, color-space/sampling policy, compatibility, last-good refresh, dependency packaging, UI/MCP and actual rendered evidence |
| V2 Authored lighting | Accepted [V2a diffuse-light authoring](../plans/V2A-AUTHORED-LIGHTING.md) and [V2b bounded Sun shadows](../plans/V2B-SUN-SHADOWS.md): directional, bounded point lights, ambient and optional Sun-shadow map | V2a/V2b accepted2026-11-06 after both creator paths, recovery/runtime, exact four-output delivery and named quality/cost audits. Broader shadows, PBR/specular/environment/HDR remain separate; no new goal starts automatically |
| V3 Material and shader depth | [V3a Surface Study](../plans/V3A-SURFACE-STUDY.md) accepted: direct-lit nonmetallic/authored-normal/manual-exposure workflows and verified handoff. [V3b Finish Patterns](../plans/V3B-FINISH-PATTERNS.md) accepted2026-11-07: explicit linear roughness images, both creator paths and exact handoff. Metallic/environment/reflections, normal maps, transparency and custom-shader authoring remain separate | Preserve verified normal/color/material/runtime boundaries; select tangents/maps/environment from a concrete next creator contract. Node graphs remain unselected |
| C1 Reusable composition | User-approved bounded native/MCP hierarchy, transforms/history and Save/reopen technically qualify in the November 15 cumulative candidate. The bounded native capability is installed locally. The larger [F4a Assembly Groups](../plans/F4A-ASSEMBLY-GROUPS.md) scripting/duplication/recovery/runtime/export scope is not approved wholesale. Prefabs/overrides and scene lifecycle remain separate | Explicit transform/reference/lifecycle semantics, atomic history and migration, authoring/runtime separation and reusable content outside the sample |
| P1 Complete interaction | Accepted [I1a Creator Input Actions](../plans/I1A-CREATOR-INPUT.md), completed2026-11-07: keyboard actions/Lua/operable standalone through both creator paths. Accepted [F3b controls](../plans/F3B-INTERACTIVE-CONTROLS.md) adds authored HUD buttons and typed command activation during Play/Pause. General UI composition, pointer/gamepad gameplay actions and audio require separate slices | Separate sessions for each workflow, shared code/script access, focus/accessibility, packaged resources and usable controls in the exported creation |
| P2 Physical and animated worlds | Accepted [P2a Spatial Queries / Clearance Bench](../plans/P2A-SPATIAL-QUERIES.md), completed2026-11-08: explicit primitives, sphere sweeps and sensor occupancy through both creator paths. Then separately select rigid-body/character interaction; animation clips/playback; then skeletal/blended animation and navigation/pathfinding as required | Exercise a small playable creation; choose maintained libraries against concrete needs, verify fixed-step interaction and diagnostics; scripted translation is not animation/physics acceptance |
| D1 Runtime state and content delivery | Runtime save/load/settings; richer scene/material/animation import and reimport; complete dependency packaging and asset lifecycle | Grow with the earlier dependent slices; editor Save/recovery is not a player save, and raw OBJ is not a rich-scene importer |
| S1 Measured scale | Bounds/frustum culling; mesh LOD and expanded texture scaling/resource policy (basic mip/minification quality belongs to V1); then occlusion/HLOD and asynchronous loading/streaming when workloads justify them | Profiling starts at V1; declare scenes/hardware/quality targets, compare equal-quality correctness and CPU/GPU/memory costs; existing instancing is retained, not rediscovered |
| R1 Advanced rendering | A bounded ray-traced effect such as reflections or shadows, followed by further effects only when justified | After materials/lights and representative scale; capability checks, acceleration updates, denoising, measured budgets and an effective raster path; no implied backend choice or mandatory RT GPU |
| Q Ongoing qualification | Human familiarity, keyboard/accessibility, first-run/platform/device checks, exact-candidate CI/notices/documentation and support expectations | Apply alongside every delivered workflow; retain unresolved M9 gates and completed PumpBench evidence and requalify changed final inputs; publication remains separately authorized |

V1 precedes V2/V3; reusable composition precedes broad prefab/scene-lifecycle claims. Input, UI, audio, physics and animation are separate slices around a representative playable creation rather than one huge game goal. Rich import evolves before its dependent animation/material workflows can be accepted. Basic visibility/LOD should precede expensive ray-traced quality features. Profiling, API/script ergonomics, asset identities, compatibility, recovery and packaging are continuous dependencies, not a late cleanup stage.

Terrain/open worlds, networking/multiplayer, broader VFX/particles/cinematics, proper2D tools, enterprise integrations and additional platforms remain explicit application-dependent planning decisions. They are tracked gaps, not silently included in every session or declared unnecessary. Windows remains intended but unverified; Linux prototype support does not expand by roadmap wording.

The2026-11-08engineering improvement first phase is accepted under its [evaluation](ROADMAP-REVIEW.md#engineering-first-phase-attribution-evaluation--2026-11-08). Recovery and editable-source integrity, honest measurement metadata, native creator workflow references and ordinary Open camera restoration qualify within their recorded limits. The subsequently authorized [asset-admission repair](../plans/ASSET-ADMISSION-EXPERIMENT.md#accepted-result--2026-11-08) is accepted after its own loading/overlap baseline, source/correctness checks and fixed paired measurements. Remaining audit repairs require separately bounded selection. Broader capability stages and M9 retain their existing scope.

## Foundation-first execution — 2026-11-09

The user directs addressing the remaining significant gaps before a test project. The [foundation work packages](../plans/CREATOR-FOUNDATIONS.md) now own the working dependency order and supersede an immediate substantial-game exercise. Runtime state/nonvisual ownership, lifecycle/runtime UI, composition, content/animation, physics/audio/devices/player saves, visual completion and scale receive separate bounded milestones. [F1 runtime state](../plans/F1-RUNTIME-STATE.md) is accepted on3c8fc8f after its bounded creator/runtime/cost evaluation. A separately scoped lifecycle/paused-command proposal precedes runtime UI. Each slice retains focused native/component/export verification and its own quality/cost evaluation. The package order is agent-selected and revisable with documented dependencies. A later integrated project tests the accepted facilities together.

## Session and promotion gates

Select **one primary cumulative delivery milestone** at a time. Independent bounded engine/editor and MCP tasks may run alongside one another when ownership is clear and their results converge into that milestone, rather than separate product forks. Write the start state, final artifact, dependency choices, acceptance journeys and exclusions before substantial implementation. Conduct an early feasibility review across the relevant import→authoring→render→export path before extensive UI or format work. If a new fundamental dependency appears, replan explicitly; do not substitute a sample-specific workaround or silently add another subsystem. Use [session goal discipline](../DIRECTION.md#session-goal-discipline) and [testing policy](../TESTING.md).

At each runnable checkpoint, evaluate visual/interaction quality, ordinary failures/recovery, shared editor/MCP semantics, compatibility and representative costs. Stop at the defined slice boundary and report residual gaps; do not continue merely to grow a milestone list. Missing focus/human/hardware evidence remains open and cannot be replaced by source tests. An engineering candidate may be recorded without declaring feature acceptance.

For a future creator-ready alpha, first define the exact advertised capability contract from delivered slices, then qualify that exact candidate using the retained M9 gates. Neither the old M9 checklist alone nor finishing this entire long-term table automatically authorizes a release. Changes to the release capability contract must be explicit. [V1 opaque textured materials](../plans/V1-TEXTURED-MATERIALS.md) is accepted complete. The user requested Astra’s next bounded goal; [V2a authored diffuse lighting](../plans/V2A-AUTHORED-LIGHTING.md) is accepted complete under its recorded Linux/workload limits. [V2b Sun shadows](../plans/V2B-SUN-SHADOWS.md) and [V3a Surface Study](../plans/V3A-SURFACE-STUDY.md) and [V3b Finish Patterns](../plans/V3B-FINISH-PATTERNS.md) are also accepted within their bounded contracts; broader shadows/materials remain separate. The initial [C1a Assembly Study](../plans/C1A-ASSEMBLY-STUDY.md) recommendation is now a candidate under [priority reassessment](ROADMAP-REVIEW.md#c1a-priority-challenged-and-reassessed--2026-11-07); creator-authored interaction is the revised default direction for investigation. The [I1a Creator Input Actions](../plans/I1A-CREATOR-INPUT.md) contract is completed and accepted2026-11-07. Root/Astra now recommend [P2a Spatial Queries / Clearance Bench](../plans/P2A-SPATIAL-QUERIES.md) to connect input with authored surroundings. The user approves “Set the goal and proceed”2026-11-07; P2a completes its declared creator/runtime/quality scope2026-11-08. C1a remains a composition candidate. The2026-11-09 reliability milestones subsequently qualify compact mesh storage, source-unit picking/transactional Fit and worker-owned export cleanup. The [customer-readiness assessment](../ENGINE-CAPABILITIES.md#customer-project-readiness-assessment--2026-11-09) recommends investigating a complete creator-authored play loop next, beginning with persistent per-run state and player feedback. The user subsequently selects the foundation-first direction above, superseding the immediate integration-project proposal. F1 is now accepted; later package implementation remains separately scoped.

## Historical prototype milestones

| Milestone | Demonstrable deliverable | Status |
| --- | --- | --- |
| M0 Engineering seed | Headless logistics experiment and lean verification command | Complete, narrow local scope |
| M1 Reproducible project | Saved scenario that can be inspected, edited, undone and replayed | Complete |
| M2 First Vulkan view | Interactive window showing the same simulation | Complete, Linux schematic scope |
| M3 First authoring experience | Minimal editor for a complete create/edit/run/save workflow | Complete, Linux scenario scope |
| M4 Native agent workflow | MCP client performs the same workflow with reviewable results | Complete, Linux editor-owned proof |
| M5 Shared scene and 3D | Minimal scene and rendering shared by editor/runtime | Complete, bounded Linux procedural-scene scope |
| M6 Content and iteration | Asset import, stable references and recoverable refresh | Complete, bounded OBJ/WGSL Linux scope |
| M7 Standalone application kit | Code-first template and packaged interactive example | Complete, Linux development-kit scope |
| M8 Independent reuse proof | A meaningfully different non-game application | Complete, recorded Linux development scope; human/adoption limits retained |
| M9 Prototype qualification | Retained candidate/adoption checks for the recorded prototype | Incomplete; runs alongside the capability plan, not evidence of a complete creator-ready engine |

## M0 Engineering seed

**Deliverable:** Rust workspace, logistics fixture and CLI, documentation, adaptive development/testing skills, and a change-aware check runner.

**Demo:** run ten ticks, change transport capacity, rerun and compare inventory; reject invalid arguments clearly.

**Exit evidence already recorded:** 11 Rust tests, 13 check-runner tests, formatting and Clippy pass on this Linux workstation. Current full warm gate measured 1.19 seconds. This is historical evidence, not a future timing guarantee.

**Limits:** no generalized engine world, renderer, persistence, editor or MCP. A local baseline is established with M1/M2; hosted CI was not configured at M0 (current workflow is in TESTING.md). M0 completion describes local functionality only, not release readiness.

## M1 Reproducible project

**User outcome:** make a change confidently and return to a known result.

**Deliverable:** a checked-in example scenario, documented versioned format and CLI operations to create/load, inspect, edit, save, reopen and run it. Stable authored identity, validation and a small command/query API establish the future editor/MCP boundary. Separate the logistics fixture from reusable project mechanisms when that separation becomes concrete.

**Demo:** open the example; inspect transfer capacity; change it; reject an invalid value; undo the authored edit; save/reopen; reset and replay the scenario. Show the state difference caused by a valid edit.

**Exit criteria:**

- Same documented inputs reproduce the canonical result under the stated integer/order contract.
- Invalid edits and stale revisions leave the authored project unchanged.
- Save failure does not destroy the previously valid project; corrupt or unsupported versions give actionable errors.
- Undo restores authored state. Reset/replay is explicit; arbitrary simulation rollback is not implied.
- A clean-checkout user can follow the example without reading engine internals.
- Record first build/run/edit latency as a baseline, without claiming competitive advantage.

**Boundaries:** one tiny scenario format and bounded undo history; no schema DSL, general ECS, multiplayer or executable plugins. Select serialization dependencies for maintainability rather than extending the temporary zero-dependency constraint.

**Decision gate:** choose the supported format/version policy and command error model; establish a local Git baseline. Before a remote PR workflow begins, configure the existing lean gate against the actual PR target.

## M2 First Vulkan view

**User outcome:** see and control the simulation instead of reading counters alone.

**Deliverable:** a minimal desktop window, Vulkan initialization/device diagnostics, camera navigation and simple geometry showing the M1 scenario. Play, pause, step and reset observe the same authoritative simulation as the CLI.

**Demo:** launch the scenario in a viewport, step it, resize/minimize/restore the window, reset, then compare its result with a headless run.

**Exit criteria:**

- Presentation does not change simulation outcomes for the same explicit input/tick sequence.
- No unexplained validation-layer or synchronization errors in the demonstrated lifecycle.
- Resize, unavailable/unsupported device and orderly shutdown are handled and documented.
- Record tested GPU/driver/display environment and CPU/GPU/frame-time baseline; choose initial workload and frame budget before optimization claims.
- Run a bounded window/device feasibility check on the intended second platform as early as access allows; do not claim support until tested.

**Boundaries:** simple geometry and lighting sufficient for legibility; no PBR showcase, advanced GI, render-graph framework or massive streaming system. This must remain a short visual integration phase.

**Decision gate:** choose Vulkan/windowing libraries, supported device feature baseline and ownership strategy; record unsafe/resource-lifetime boundaries before growing the renderer.

## M3 First authoring experience

**User outcome:** build and change a small project through a coherent visual workflow.

**Deliverable:** a minimal editor with scene/object list, viewport selection, inspector, useful diagnostics, open/save and undo/redo. It invokes M1 operations rather than introducing a second editing implementation.

**Demo:** create or duplicate an object, change a property, make an invalid edit, recover, run, stop, undo and reopen the saved project. Show explicit treatment of runtime versus authored changes.

**Exit criteria:**

- Edits, errors and undo agree between CLI and editor.
- Demonstrate a small throughput-inspection workflow with no player or win-state concepts; keep logistics-specific behavior out of shared public APIs. This is an early application-neutrality check, not the complete M8 non-game reuse application.
- Keyboard navigation, focus behavior, readable labels and a visible unsaved-state indicator work for the demonstrated journey.
- Closing with unsaved changes offers an explicit recovery choice.
- A developer other than the implementing agent completes the core journey using the quickstart; record blockers and fix critical ones before declaring completion.
- Establish a small measured UX baseline: first success, edit-to-feedback and error-recovery time. Do not treat an automated screenshot as usability validation.

**Delivery scope:** one authored scenario is the creatable/duplicable object; source, transport and destination are selectable views, not arbitrary ECS entities. An independent agent completed the native quickstart journey. Timings are instrumented automation baselines; external human usability testing remains a later validation need. See [M3 evidence](../evidence/M3.md).

**Boundaries:** one complete workflow; no general docking system, theme marketplace, visual scripting or custom widget framework. Evaluate existing UI libraries against the actual workflow.

## M4 Native agent workflow

**User outcome:** delegate a project edit and verify exactly what changed.

**Deliverable:** a native MCP adapter for discovery, bounded inspection, validated editing, simulation control and diagnostics, backed by the same operations as CLI/editor. Include a documented connection example for a tested client.

**Demo prompt:** “Inspect this transport bottleneck, raise capacity, run the same scenario and compare results.” Show the resulting diff, execution evidence and undo through the editor.

**Exit criteria:**

- A real MCP client completes the demo against the engine, not a mocked transport alone.
- Invalid arguments, stale revisions and disallowed operations fail predictably without partial changes.
- Responses are bounded and expose stable identities, structured errors and operation outcomes.
- Test a human edit interleaved with an agent edit; conflicting state must not be silently overwritten.
- Human-only/offline workflow remains complete; shipped runtime does not require an MCP service.

**Boundaries:** a small capability set; no arbitrary shell execution tool, hosted AI account, embedded chatbot, multi-user collaboration or generic autonomous planner.

**Decision gate:** document transport, client compatibility, capability/permission boundary and protocol-version policy. First decide live-session ownership: editor session, headless session, or both; expected revisions, unapplied drafts, runtime ownership, cancellation/work limits and visibility of agent edits must be explicit. File locking alone does not provide live parity. Keep the first capability surface narrow and versioned; extend it alongside later scene/content operations.

M4 delivered scope: editor-owned Linux attachment, protocol2025-06-18, official Python SDK2.3.0 client, shared native undo and interleaved conflict proof. See [M4 evidence](../evidence/M4.md). Broader clients/platforms/headless hosting are unverified.

## M5 Shared scene and first 3D viewport

**User outcome:** author objects in a reusable scene and see the same scene in the editor and standalone runtime.

**Deliverable:** stable object identities, transforms, camera and minimal procedural mesh/material rendering, with sample-specific logistics behavior extracted from shared facilities.

**Runnable slices:**

1. Define briefs for the game and a meaningfully different non-game example. Extract the minimal scene/application boundary and demonstrate headless scene edit/save/reopen. Choose storage/ECS from actual access patterns; a custom general ECS is not presumed.
2. Render a small procedural 3D scene without asset import. Decide Vulkan device baseline, resource lifetime and renderer ownership; measure CPU preparation, GPU time and memory against a declared workload.
3. Integrate the same scene/rendering boundary into the editor: select/edit transforms, save/reopen, run/reset and compare standalone behavior. Extend CLI/MCP parity for actual scene operations.

**Exit criteria:** the slices work together; invalid/stale edits preserve the scene; rendering lifecycle passes relevant validation; the two applications' briefs fit without game/player concepts in shared APIs. Record compatibility treatment for existing v1 scenarios before changing stored data.

**Decision gate:** resolve the current ash-viewer/egui-wgpu-editor rendering split before duplicating substantial 3D infrastructure. No backend winner, general render graph, plugin ABI, advanced GI or full editor framework is predetermined.

M5 delivered scope: neutral bounded scene/session/Preview, separate identified scene format, shared procedural cube/depth/camera renderer in standalone/editor, guarded transform authoring and scene CLI/MCP parity. Static preview ticks do not imply simulation behavior. Existing logistics-v1 workflows remain legacy/reference support. Native client/UI and declared release workload evidence were recorded; the original release Vulkan validation acceptance was incorrect and is superseded by the M6 correction and patched rerun. See [M5 evidence](../evidence/M5.md) and [decision0006](../decisions/0006-scene-and-shared-3d.md). Full kit, asset import and complete second application remain later milestones.

## M6 Content and fast iteration

**User outcome:** bring owned content into the project and see source changes quickly with recoverable failures.

**Deliverable:** one documented asset import route, stable references, rebuildable derived caches and controlled asset/shader refresh.

**Demo:** import content, change the source, reimport, inspect the result, save/reopen; introduce invalid content and recover without destroying the last valid project.

**Exit criteria:** clean-checkout derived-data reproduction; supported rename preserves identity; actionable missing/broken-reference errors; declared format/version handling; measured import/edit feedback. Expose the supported operations coherently through code, editor and MCP.

**Boundaries:** one useful route, not universal CAD/BIM import, arbitrary Rust hot reload or an asset marketplace. Original sources remain owned and caches disposable.

M6 delivered scope: bounded triangle-only OBJ import, stable-ID catalog with its own immediate persistence, versioned rebuildable cache, strict scene-v1 migration/v2 mesh history, real shared geometry and controlled WGSL refresh retaining last-good results. Native/real-client, cache reproduction, rename and raw GPU lifecycle evidence passed; see [M6 evidence](../evidence/M6.md). The real upstream SPIR-V defect and prior M5 acceptance mistake were corrected via decision0009. Textures/MTL, general import formats and automated watchers are outside this delivered route.

## M7 Standalone application kit

**User outcome:** develop through code and distribute an application independent of editor/agent tooling.

**Deliverable:** a documented Rust template and one tiny interactive application/game using shared scene, rendering, input and lifecycle facilities, with a standalone development package.

**Demo:** modify application behavior through code, build/package, then launch outside the checkout without editor or MCP services.

**Exit criteria:** no developer-local paths or secrets; explicit runtime prerequisites; clean-checkout build; source/asset provenance and dependency notices; an independent developer can change and rebuild the example.

**Decision gate:** source licensing is now MIT OR Apache-2.0 under decision0007; retain notices and review binary distribution obligations before packaging. Test Windows runtime feasibility before packaging assumptions harden, or explicitly narrow the support target. Add audio/physics/UI capabilities only where the chosen small application requires them.

M7 delivered scope: rot-app shared host with application-owned behavior, read-only resources and focus-aware bounded lifecycle; editable Yard challenge, portable source workspace and Linux x86_64 development archive. Independent source modification/rebuild, native controls/resize/shutdown, final release Vulkan validation and readonly relocation/recovery passed; see [M7 evidence](../evidence/M7.md) and [distribution](../DISTRIBUTION.md). Exact binary requires GLIBC2.44. Focus routing has real egui widget coverage; focused native keyboard and experienced-human familiarity remain unverified. No public binary release or editor readiness claim.

## M8 Independent reuse proof

**User outcome:** demonstrate that the kit supports applications with genuinely different behavior and data needs.

**Deliverable:** a small non-game application using the same kit as M7. Define its requirements in M5 so they guide extraction, then implement it here. The selected implementation is Motion Lab’s non-game Scene5 motion-comparison consumer; decision0022 records why it supersedes the earlier configurator candidate.

**Demo:** inspect and change application data without player, score or win-state concepts, then package/run it independently. An independent developer modifies both examples.

**Working implementation slices:** the [experience allocation](../EDITOR-EXPERIENCE.md#implementation-allocation) assigns generic object/manipulation, content/workspace and recovery work alongside the second application before reuse acceptance. These are concrete follow-on requirements; the current prototype does not already provide a familiar editor.

2026-11-04: the user accepted Rust plus approachable behavior scripting. Motion Lab now verifies per-object behavior/source edits, atomic errors, separate project save/reopen and session-local undo, under [decision0011](../decisions/0011-behavior-scripting-experiment.md) and [decision0012](../decisions/0012-motion-lab-project.md). Rhai remains an agent-selected experiment. This does not complete generic editor integration, tooling selection, the everyday editor allocation or independent distribution/reuse.

The [post-persistence reassessment](ROADMAP-REVIEW.md#post-m8-persistence-reassessment--2026-11-04) makes the working order explicit:

1. **Next: generic scene construction.** New scene, create/name/duplicate/delete, position, shared guarded undo and save/reopen through the human/CLI/MCP command boundary. Preserve stable identities and supported history; distinguish naming from identity before choosing storage.
2. **Everyday manipulation.** Multi-selection/copy-paste, gizmos, snapping/local-world/pivot and precision/cancel/focus behavior, guided by interaction research and early creator feedback.
3. **Behavior/tooling gate and integration.** Trial real language/tooling workflows before hardening generic components; then support attached behavior on creator-authored objects, source navigation/debugging, guarded commands and saving/reopening unfinished code separately from last-good runtime.
4. **Content/workspace/recovery.** Deliver the allocated finding/assignment/navigation, discoverable/remappable controls, readable persisted layouts/recent context and explicit save/recovery behavior.
5. **Independent reuse closeout.** Independently modify both applications; export/package the non-game application outside the checkout with representative cost, resource and notice evidence.

Report reuse, editor baseline and behavior/tooling as separate open gates. This order is an agent-selected implementation plan under authorized development, not a new user-selected language/control scheme. No allocated M8 gate is waived or moved to M9. Bounded tooling trials and human feedback should occur early enough to change dependent implementation. Keep M9 focused on adoption/release evidence and corrections rather than postponing ordinary editor creation until alpha hardening.

**Exit criteria:** no copying engine internals into the second example; shared mechanisms remain domain-neutral; exposed coupling is corrected; representative performance and iteration costs are recorded. Two differently presented logistics demos alone do not establish broad reuse.

**Boundaries:** no enterprise connector, CAD/BIM, certified simulation or digital-twin synchronization promise. Live external datasets are unnecessary for this proof.

M8 completion,2026-11-04: independent application changes/exports/relocation, allocated generic editor authoring/recovery, actual Zed/LuaLS and native/SDK debugging passed within the recorded Linux development scope. See [completion evaluation](ROADMAP-REVIEW.md#m8-completion-evaluation--2026-11-04) and [current handoff](../STATUS.md). The preceding implementation sequence and its open-gate language are historical; no allocated M8 feature was silently moved to M9. Full human/platform/adoption evidence remains separate. The initial M8-only stop was superseded by the user's2026-11-05 reactivation of through-M9 development; public publication remains separate.

## M9 Public alpha candidate

The criteria below retain the historical prototype qualification contract. The2026-11-05 quality-first sequence above supersedes finish-M9-first scheduling. A future creator-ready release needs an explicit advertised capability contract as well as these qualification gates; this historical section alone cannot establish that baseline.

2026-11-05 scope decision: [0025](../decisions/0025-first-alpha-platform-scope.md) selects Linux x86_64 for the first alpha under the target-verification exception below. Windows remains intended future scope; no remaining Linux resource/adoption or Unity/Unreal familiarity gate is waived.

**User outcome:** another developer can adopt the engine without continual assistance from its authors.

**Deliverable:** versioned source release candidate, tested examples/packages, quickstart/API guidance, known limitations, compatibility matrix, contribution process and release notes. Actual public publication is a separate concrete release action.

**Exit criteria:**

- Linux and Windows core workflows are tested on recorded configurations; if a target cannot be verified, explicitly revise the release scope instead of calling it supported.
- Representative CPU/GPU workloads meet budgets chosen from earlier baselines on named hardware; record tail latency, memory and iteration cost, not only average FPS.
- Persistence/version changes follow the declared compatibility policy; release blockers and critical recovery failures are resolved.
- External-user walkthroughs cover first run, editing, error recovery, packaging and MCP connection.
- License/notices, support expectations, vulnerability reporting and contribution instructions are ready.
- CI uses the risk-based fast gate; expensive platform/GPU/performance validation is scoped to affected changes and release evidence, not blindly attached to every PR.

**Boundaries:** alpha does not mean stable ABI, universal hardware support, feature parity with mature engines, or production enterprise guarantees.

### Prior execution focus — accepted earlier2026-11-05

Historical scheduling, superseded by the quality-first capability sequence above: the user accepted the [creator-goal reassessment](ROADMAP-REVIEW.md#creator-goal-reassessment--2026-11-05) and explicitly required first-class direct-editor and MCP routes. The next finite engineering deliverable is a creator-owned scene with imported content and Lua behavior, preview/repair/save/recovery and relocated standalone execution through shared validated mechanisms. Verify corresponding manual and MCP outcomes, including interleaved human/agent edits and safe failures; editing tools alone do not prove end-to-end parity. Constrained persistence/delivery capability gaps are part of the work, with explicit project/destination authority and existing conflict/draft guards preserved.

This changes execution order so unavailable participants or locked-desktop checks do not stall independent useful engineering. It does not complete M9, weaken its acceptance criteria, authorize public release or start a broad M10. Stop at an engineering-ready evaluation handoff and retain unavailable acceptance evidence explicitly. [Direction](../DIRECTION.md#current-working-goal--2026-11-05) owns the accepted goal; [candidate gates](../ALPHA-CANDIDATE.md) remain the acceptance matrix.

## Continuous adoption and engineering gates

**Non-negotiable editor experience:** the user requires experienced Unity/Unreal creators to feel at home immediately. Apply [EDITOR-EXPERIENCE.md](../EDITOR-EXPERIENCE.md) alongside each affected workflow and before editor/public-alpha acceptance. Track missing everyday interactions as unfinished product work; historical prototype milestones do not satisfy this gate. Validate with experienced users from both backgrounds. That historical milestone sequence is superseded for current scheduling by the quality-first capability plan above; remaining baseline gaps must still be scheduled and resolved for supported creation journeys.


Seek an external human walkthrough of the current editor before major UI expansion. Keep agent-assisted timing distinct from human usability evidence. Choose representative workloads and hardware tiers before performance claims; measure tail latency, memory, idle use and iteration/build cost. Establish Windows runtime feasibility and another GPU class where access permits before distribution decisions harden.

Source licensing, public hosting and scoped Linux CI are delivered under decision0007. Maintain dependency notices and use TESTING.md as workflows evolve; new binary payloads still require their own distribution/notices review; M7 evidence covers its recorded Yard package. Keep CLI/editor/MCP semantics and schema compatibility aligned as facilities grow.

Lighting, shaders and textures are now explicitly confirmed core product requirements; see [visual authoring scope](../DIRECTION.md#visual-authoring-is-core-product-scope). Their missing authoring workflows must receive an explicit implementation and acceptance allocation, rather than being hidden under a generic post-alpha rendering track. The sequence above allocates these capabilities; V1 is now accepted and the next bounded authored-lighting proposal is being defined; later detailed contracts and the future release capability contract remain open. Historical milestone acceptance does not prove this baseline. Advanced rendering beyond that baseline, animation, larger simulations, networking, extensibility and enterprise integrations remain evidence-driven future tracks, not simultaneous scope commitments.

The user also requires LOD and ray tracing further down the line. The [capability gap assessment](../ENGINE-CAPABILITIES.md) records confirmed direction and missing non-rendering workflows. The quality-first sequence above owns the current working allocation without renumbering historical milestones or waiving qualification gates.

## Milestone review and scheduling

At each close record: artifact/launch command, demo steps, acceptance evidence, UX/performance observations, remaining limitations, architectural decisions and the next slice. Reference existing valid test results rather than rerunning everything to prepare the demonstration. If an exit criterion fails, fix it or explicitly revise scope and rationale; never silently mark it complete.

Estimate only the next milestone after a short task breakdown. Do not assign calendar dates across the entire roadmap without capacity and measured velocity. Binary distribution prerequisites/notices, access to Windows/GPU testing and independent usability participants are explicit dependencies to arrange before they block the relevant gates. Source license selection is complete. The M8 order above and EDITOR-EXPERIENCE.md allocation own the remaining editor slices; they are implementation work with open acceptance evidence, not a completed familiarity baseline.

## Completed M1 slices

1. Specify one scenario example, version handling and error vocabulary; decide save-failure guarantees.
2. Implement load/inspect/run and boundary/roundtrip evidence.
3. Implement validated edits, revision checks and bounded authored undo/redo.
4. Implement safe save/reopen and reset/replay; complete the demo and update status.

Each slice should be independently reviewable and follow affected-package testing. Do not begin all later milestones in parallel.
