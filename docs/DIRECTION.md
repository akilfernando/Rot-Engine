# Product direction

Updated 2026-12-04. The [founding decision](decisions/0001-product-foundation.md) authorized development. Dated entries distinguish user direction from agent proposals.

## Product identity — 2026-11-17

The product is **Rot Engine** (short form **Rot**). On 2026-11-10 the user first named the visible product Rusterize over the original Ruster working name and supplied a [graphite-and-mint editor brief](branding/RUSTERIZE-UI-BRIEF.md); on 2026-11-16 the visible brand became Rot Engine with the [Rot identity](branding/rot/README.md). On 2026-11-17 the user directed renaming the remaining Ruster/Rusterize identifiers and explicitly chose the short `rot-*` crate/binary form (`rot-editor`, `rot-mcp`, libraries `rot_scene`, environment `ROT_*`, application ID `org.rot.editor`) and renamed on-disk identifiers (`.rot-assets.json`, `.rot-cache/`, `.rot-lock`, `rot-application`, `rot-runtime-kit`, Lua `Rot*` types, wire `rot-owner-1`) **without a read-old fallback**. Projects written before this change must be renamed by hand to load.

Dated evidence, decisions, plans, research, spikes, history and earlier status entries keep the names that were true when written. The GitHub repository URL, `Ruster-Audits`/`Ruster-Creations` directories and installed local artifacts keep their existing names until separately renamed. [Editor design direction](EDITOR-DESIGN.md) tracks implementation and visual qualification.

## Promise

An open Rust/Vulkan engine for interactive simulation and visualization, where developers can understand what happened, change it confidently, and reproduce the result through code, visual tools, or an AI assistant. Games are the first proving ground, not the limit of the product.

User experience is the primary product pillar. Performance, reliability and openness support that experience. AI automation is an interface to the same coherent engine, not a separate required workflow.

## Product positioning

On 2026-12-04 the user asked for a clearer reason to choose Rot as competition
grows. The agent's proposal is to **make Rot the open engine where a small
team can change an existing game, see exactly what the change did, and ship
the version they tested.** Start with solo developers and small indie teams
who already use coding agents. They have a reason to try Rot when checking
and repairing an agent's work costs them more time than making the edit.
That is an audience hypothesis to test with creators.

Spark's first closed beta already combines a browser editor, agent-assisted
playtesting, custom tools, restore points and publishing. The full Unity
Editor also supports external agents, MCP and runtime access in development
builds. These are documented capabilities as of December 4. Rot's case
has to hold even as those products improve. [Spark release notes](https://docs.unity.com/en-us/unity-spark/release-notes) · [Unity CLI announcement](https://discussions.unity.com/t/announcing-the-unity-cli-a-new-way-to-connect-your-tools-and-agents/1731104)

### Where to invest

- **Help creators trust the next edit.** Give the editor and the agent the
  same state to inspect. An agent should be able to discover a component
  and its operations through the catalog, make an edit, and read back what
  happened. Show the creator who changed what, support Undo, and leave the
  scene intact if an operation fails. For gameplay, replay named inputs and
  show the expected and observed result. Use the profiler or a matched
  capture for speed or appearance. The creator judges how the game feels.
- **Make the first playable version worth keeping.** Start from a good-looking
  scene and familiar editor controls. A creator should be able to tune a
  mechanic in the Inspector, open its Lua source, and extend the Rust engine
  as their needs grow, all in the same local project. Preserve authored looks
  across fidelity settings. Measure the wait from edit to Play, reload or
  export where it affects the job. [Rendering direction](RENDERING.md) · [Performance budgets](PARITY-PLAN.md#5-performance-budgets)
- **Let the creator keep working on their terms.** Design for offline manual
  authoring, readable version-controlled files, optional external or local
  agents, and native builds the creator can distribute independently. Defer
  browser creation, a marketplace, hosted generation and an embedded chat
  interface until a demonstrated creator problem warrants the investment.

### First proof

Use the sliding gate in Rot Yard. From the checkout, run
`rot-editor --test examples/rot-yard --scene lift.scene.json --json`. The
saved check requires the panel to reach local X = 3 at tick 120. On Linux
at `1f59dc0f`, the agent moved Gate Beacon to X = 2 in a disposable copy
of the scene file. The check flagged the changed scene as stale. After
updating only the scene identity, the same input and expectations produced
a failure at tick 120 with expected X = 3 and actual X = 2. Restoring the
original files passed. [Rot Yard](../examples/rot-yard/README.md) · [Play Checks](guide/play-and-build.md#run-every-play-check)

For the creator trial, make that edit with a connected agent, then find it
in the editor's attributed history, Undo, save and recapture the restored
identity. Observe whether the creator can diagnose and recover unaided.

The next product gap is to run the same inputs and assertions after moving
a native development build away from the project. The player should use its
packaged content, identify a stale check and report the measured position
when a gate falls short. Today the headless editor runs saved component
checks. The player's packaged check path loads a legacy scene session.
[Editor runner](../crates/rot-editor/src/cli_test.rs) · [Player](../crates/rot-player/src/main.rs)

### How to tell if the bet is working

Start with one repair Rot can demonstrate end to end. Give developers an
editable sample and a runnable build they can try before committing to a
port. Ask them to bring a comparable recent bug. Watch
where they need help, how they judge the result, and whether they come back
to try a change of their own. If setup or review takes most of the session,
fix that friction first. If developers can finish the repair but prefer
their current workflow, find out why before investing in more agent tools.

For a comparison, run the same repair on pinned versions of Rot, full Unity
with an agent, and Godot with a comparable integration. Give each equivalent
starting projects, assets, instructions and pass/fail conditions. Match the
model, reasoning effort, hardware and cache state. Record setup separately,
time to a correct playable build, interventions, retries and regressions
across repeated attempts, including failures. Publish the method and results
with any performance claim. Market demand and a comparative advantage still
need evidence.

## Planning authority — 2026-12-03

Agent note under the user-approved [audit follow-up](decisions/2026-12-03-audit-follow-up.md). [PARITY-PLAN](PARITY-PLAN.md) and [BACKLOG](BACKLOG.md) choose the work, as [decided on 2026-11-17](decisions/2026-11-17-parity-plan-and-working-framework.md). [ROADMAP](ROADMAP.md) is superseded. The milestone and delivery-sequence sections below, which call it canonical, and the scope deferrals under Initial audience and scope are kept as history.

## Rendering and product identity — 2026-12-02

The user wants recognizable quality across games with different art directions. Excellent defaults, low runtime cost, a clear manual workflow and inspectable agent-assisted editing are part of that promise. Across Rot, compare established, adapted and bespoke approaches on the improvement they deliver, their measured cost and the alternatives they displace. Substantial engineering effort is justified when it yields a substantially better product. The [rendering direction](RENDERING.md) records the user's preferences and the coordinator's proposed experiments.

## Breadth-first development — 2026-11-23

The user directs Rot Engine to build a well-rounded set of creator
capabilities. Bring each feature to a usable level through its ordinary
editor workflow, with approved MCP, Play and Build where applicable.
Address failures that block that workflow, then move to an underdeveloped
area. Keep deeper refinements in the backlog. Everyday usability,
measured performance and the optional Rot style apply across features.
The user also wants to minimize the cost of maintaining Rot and Plain.
They share the editor's functional paths. Verification covers shared
behavior once and checks presentation differences where affected.

Reaffirmed on 2026-12-02, after 26 packages had deepened areas already at
level 2 without moving any area up a level. The user's words: "instead of
focusing on highly refining the areas we have, try to cover as much ground
as possible, getting each new feature up to a defined 'sufficient state'
before moving onto the next." Later breadth-first passes polish. The agent
reads "sufficient state" as level 2 in [PARITY-PLAN](PARITY-PLAN.md): the
common job can be done by hand and through MCP, with tests, a sample and a
guide entry. That reading is the agent's and is open to the user's
correction.

## Plan review and cost-efficient implementation — 2026-11-27

The user asked for an evaluation of the status, backlog and roadmap against
feature parity with Unity and Unreal, asked that any weakness found in the
plan or in how the project is managed be put right, and asked that
cost-efficient models (the user named Sol 6.2) be able to carry out
implementation properly. The findings are in the
[scorecard](PARITY-PLAN.md#2-where-we-are). The remedies are agent choices,
listed for veto under
[changing this plan](PARITY-PLAN.md#7-changing-this-plan): a Repair lane and
a UX lane, one brief per package in `docs/briefs/`, a code map with recipes,
a sample game that grows with every Phase 4 package, and phase exits that
end in a review and a hands-on check.

## Roadmap realignment and legacy retirement — 2026-11-25

Confirmed by the user on 2026-11-25 following an architecture and roadmap review:

- **Retire the legacy logistics prototype:** Delete `rot-core`, `rot-cli`,
  `rot-viewer`, `rot-script`, `examples/yard-app`, and the legacy editor
  `ui.rs`/`model.rs`/`commands.rs` paths; retire the legacy pre-v23 scene
  editor once automatic v1–v22 to v23 migration lands.
- **Retire superseded MCP registry/enrollment modes:** Delete
  `crates/support/enrollment.rs`, `crates/support/project_startup.rs`, and
  `scripts/enroll_local_connector.py` (superseded by zero-setup discovery and
  trust-once tokens).
- **Realign Phases 2–5:** Freeze new `C-62+` convenience slices until Phase 2's
  exit test passes; split Phase 3 into 3A (PBR & Scene Scale, starting with
  `.material.json` asset files) and 3B (Lighting & Post); split Phase 5 into
  5A (Ship & Scale) and 5B (Production World Tools); isolate platform seams
  (`A11`) and add a Windows `cargo check` CI job right after Phase 2 exit.
- **Confirm the mushroom brand mark:** [The mushroom](../crates/rot-editor/assets/rot-mushroom.png)
  is the Rot Engine mark. [The brand note](branding/rot/README.md) lists the
  current assets.

## Creator-owned application logic clarification — 2026-11-09

The user explicitly confirms that Rot Engine is the foundation through which creators implement their own scoring systems, menus and other application rules. Reusable state, scripting, UI and lifecycle facilities must support creator-defined designs through code, direct editing and native MCP. Example challenges supply acceptance exercises for those capabilities. Their particular scoring/objective/menu rules are application content. The next-work recommendation remains a proposal. Engine architecture and the acceptance exercise require their own bounded selection.

## Foundation-first execution clarification — 2026-11-09

The user directs addressing remaining significant gaps before a test project. Develop the reusable creator facilities in bounded milestones under the [foundation sequence](plans/CREATOR-FOUNDATIONS.md), starting with runtime-state/nonvisual-owner investigation. Focused correctness, native usability, MCP, recovery, standalone and cost fixtures remain part of every milestone. The later integrated project tests the assembled facilities. Stage order and implementation choices remain source-informed agent proposals until their specific decision/acceptance gates.

## Project ethos: serve the creator

Confirmed by the user on 2026-11-04: having systems in place is useful only insofar as those systems serve end users and help them create what they want to create. Creative intent should guide the engine; the reference examples should not define the limits of what people can imagine building with it.

For Rot Engine, this means helping creators turn their own ideas into working applications: understand the tools, bring their own content, express behavior, iterate with confidence, and share the result. The experience of people using those finished applications also matters. Technical foundations, performance, visual tools and optional agent assistance should support that complete journey.

This is a long-term design principle, not a claim that the current prototype can build every kind of application or a request to add every subsystem now. Keep staged scope explicit. When choosing or reviewing work, identify the creator's intended result, the obstacle it removes, and the evidence that the workflow is usable. Internal infrastructure can be necessary; connect it to that result rather than treating its existence as the product outcome. Prefer understandable defaults and documented ways to extend behavior over assumptions that constrain every application to the sample's needs.

The original ethos clarification did not itself revise the milestone sequence. The user’s subsequent2026-11-05 request explicitly authorizes the [quality-first roadmap realignment](ROADMAP.md#quality-first-capability-sequence); earlier sequence statements remain historical.

## Familiarity is a product requirement

Confirmed by the user on 2026-11-04: creators who have spent their working lives in Unity or Unreal should feel at home immediately in Rot Engine. Everyday quality-of-life behavior is non-negotiable, including the small interactions people ordinarily take for granted. Treat it as part of delivering a workflow, not discretionary finishing work. The [editor experience baseline](EDITOR-EXPERIENCE.md) records the working breakdown, current gaps and required human acceptance evidence. Current prototype completion does not establish that this requirement is met.

## Visual authoring is core product scope

Confirmed by the user on2026-11-05 after reviewing PumpBench: lighting, shaders and textures are crucial product capabilities, as in other creation engines. Treat them as core creator workflows, not optional visual polish or an unspecified post-alpha enhancement. Carry the existing first-class direct-editor/native-MCP requirement into these workflows, along with keyboard usability, undo, persistence/recovery, preview and standalone delivery.

V1 now delivers verified shared opaque materials, complete OBJ UVs, bounded PNG textures/mips/samplers and full direct-editor/native-MCP authoring, recovery and standalone delivery. V2a now adds authored Sun/four bounded point lights/ambient, and V2b adds optional bounded builtin Sun shadows with complete direct-editor/native-MCP, recovery and standalone journeys. V3a adds opt-in direct-lit nonmetallic response with scalar roughness, authored normals, linear HDR/manual exposure and a fixed SDR output transform, preserving the separate legacy diffuse/SDR lane. V3b now completes explicit linear roughness-image authoring, direct-editor/native-MCP recovery/runtime qualification and exact handoff within its accepted scope. Normal maps, metals and environment/reflections remain absent. Bounded WGSL replacement/validation and last-good recovery are separate existing facilities. [V1 acceptance](evidence/V1-readiness.md), [V2a acceptance](evidence/V2A-readiness.md) and [V2b acceptance](evidence/V2B-readiness.md) and [V3a acceptance](evidence/V3A-readiness.md), rather than historical prototype milestones or PumpBench, establish those delivered capabilities.

The user also explicitly identifies LOD and ray tracing as capabilities required further down the line. Preserve them in the long-term plan without inferring an immediate implementation slice, mandatory ray-tracing hardware or a selected renderer architecture. The [capability gap assessment](ENGINE-CAPABILITIES.md) separates this confirmed direction from proposed priorities.

The user has confirmed importance, not individual light types, shading models, map formats, node-editor design or a rendering architecture. Those remain design choices to assess against representative creations and measured cost. Schedule a bounded visual-authoring plan before claiming the intended product baseline; preserve the separately recorded PumpBench verification evidence and distinguish any proposed release-scope revision from an accepted one.

## Autonomous delivery authorization

2026-11-04: the user authorized continued development through M9, adjusting short-term goals when they serve the creator outcome above, with an evaluation after each milestone. Lean, efficient and optimized code is an explicit priority. Measure meaningful runtime/memory/iteration costs, avoid speculative framework/dependency growth, and retain optimizations only with relevant correctness and before/after evidence. The user later narrowed the current run to complete M8 only and defer M9. The milestone sequence remained unchanged at that point; the later quality-first realignment now supersedes its scheduling. On2026-11-05 the user reactivated the original through-M9 goal, superseding that stop for development; actual public publication remains separate. This authorization does not turn unverified human/platform gates into completed milestones or authorize claiming publication/readiness without evidence.

## Current bounded milestone state — 2026-11-07

*Historical: superseded on 2026-11-17 by the parity plan; see Planning authority above.*

The user requested targeted goals after the quality-first roadmap realignment. [V1 opaque textured materials](plans/V1-TEXTURED-MATERIALS.md), [V2a authored diffuse lighting](plans/V2A-AUTHORED-LIGHTING.md) and [V2b Sun shadows](plans/V2B-SUN-SHADOWS.md) are accepted within their respective evidence/limits. V2b stops after final root/Astra quality review and exact editable/application/evidence handoff. Astra/root propose [V3a Surface Study](plans/V3A-SURFACE-STUDY.md), and the user explicitly approves starting2026-11-06. Its bounded direct-lit nonmetallic implementation and exact handoff are accepted after root/Astra quality, creator, recovery, compatibility and cost review; [STATUS](STATUS.md) records the stopping point. The recorded defaults are agent-selected implementation choices, not additional user requirements. No entire capability stage becomes a single goal by implication. The user subsequently approves [V3b Finish Patterns](plans/V3B-FINISH-PATTERNS.md) with “Set goal and start work”; explicit linear roughness-image authoring, ordinary/MCP/recovery/current runtime/resource qualification and exact handoff now pass root/Astra final acceptance2026-11-07. V3b is complete within its recorded limits. At the user’s next planning request, root/Astra propose [C1a Assembly Study](plans/C1A-ASSEMBLY-STUDY.md), a nested assembly-Group workflow. The user then challenges prioritization; root/Astra retain C1a as a candidate and favor investigating one creator-authored interactive application/input workflow for the broader ambition. The [priority reassessment](ROADMAP-REVIEW.md#c1a-priority-challenged-and-reassessed--2026-11-07) records assumptions and alternatives. Root/Astra now define [I1a Creator Input Actions](plans/I1A-CREATOR-INPUT.md) as the selected recommendation: one creator-authored keyboard-controlled application, with real script/runtime parity and bounded focus/tick semantics. The user approves “Set it and go ahead”2026-11-07; I1a subsequently completes its bounded creator/runtime/cost/handoff scope with root/Astra acceptance2026-11-07. Root/Astra recommend [P2a Spatial Queries / Clearance Bench](plans/P2A-SPATIAL-QUERIES.md) at the next planning request. The user approves P2a with “Set the goal and proceed”2026-11-07; it subsequently completes its bounded contract2026-11-08. The accepted scope and retained engineering defaults are recorded in0038 and STATUS. The2026-11-09 reliability milestones also complete their separately accepted contracts. The next capability is under customer-readiness assessment, without an activated implementation goal.

The [canonical capability sequence](ROADMAP.md#quality-first-capability-sequence) explicitly allocates lighting, deeper material/shader work, scene composition, interaction/audio/physics/animation, runtime state, pipeline/scale and later ray tracing. These stages are not one long-horizon session goal. The former finish-M9-first/stop-after-handoff schedule is superseded by this user-authorized realignment. Preserve M9 human/platform/resource gates as a separate qualification track and define an explicit capability contract before a future creator-ready alpha; passing the historical matrix alone is insufficient.

The user-confirmed requirement that direct-editor and native-MCP routes are first-class remains in force. Preserve shared validation, human/agent interleaving and authority boundaries; human-only creation needs no AI service. Useful bounded engineering may continue while the desktop is locked, but required focused checks remain incomplete until normal unlock. PumpBench's separately retained keyboard check now passes with actual OS focus and injected keys; [its evidence](creations/PUMPBENCH.md#focused-native-keyboard-completion--2026-11-05) preserves the earlier failures and physical-input limitation. Clearing its goal did not itself pass it. No public push/tag/release, replacement language or broad framework rewrite is authorized by this planning revision.

## Session goal discipline

On 2026-11-22 the user authorized ongoing development across verified goals. Astra defines each finite creator outcome, Sol implements it, and the coordinating agent verifies and continues into the next goal without a separate prompt. Pursue Unity and Unreal parity, measured performance, first-class manual and AI-assisted workflows, and the optional Rot aesthetic within the existing roadmap.

Confirmed by the user on2026-11-05: future session goals must be more targeted; generic long-horizon goals led to overlooked key details. Keep the product vision separate from the finite objective of an implementation session. Before setting a substantial goal, inspect the actual capability baseline and identify missing dependencies; a successful example must not stand in for the engine capabilities it bypasses.

Use one concrete creator outcome and record: the starting state and final runnable artifact, included behavior and explicit exclusions, required direct-editor/MCP and exported-runtime journeys, failure/recovery/keyboard cases, relevant correctness and measured-cost evidence, unresolved decisions/external gates, and an objective stopping condition. Scale this checklist to the work; it is not a new universal test suite. User confirmation is needed for consequential scope/product choices, not routine authorized implementation details. Set the goal only after it is concrete enough to evaluate, and do not silently grow it into a new subsystem.

At close, evaluate the original requirements against observed evidence, explain what the creator can now do and what remains unsupported, record new gaps and propose the next bounded slice. If a supposedly small goal exposes a consequential dependency, make the scope change explicit and revisit the plan rather than counting a workaround as completion. Historical prototype milestones and a finished demonstration never imply a complete game-engine baseline. [Capability gaps](ENGINE-CAPABILITIES.md) are a planning input, not an instruction to implement all subsystems in one session.

## Pillars and observable outcomes

The user accepted two complementary authoring paths on 2026-11-04: Rust for native applications/extensions and an approachable scripting path for everyday behavior. The language is not user-selected. Scripting acceptance covers attaching behaviors, exposed inspector properties, IDE/project setup, source diagnostics, debugging and fast recoverable iteration; embedding an interpreter alone does not meet the requirement. [Decision0011](decisions/0011-behavior-scripting-experiment.md) bounds the initial Rhai experiment and the later language/tooling decision gate.

| Pillar | Design rule | Evidence to collect |
| --- | --- | --- |
| Developer experience | Easy first run; visible state; clear errors with recovery actions; reversible edits; useful defaults | Time to first successful run, task completion, mistakes, recovery time, manual/agent parity |
| Measured performance | Explicit ownership and data flow; bounded workloads; profile before adding complexity | Frame/tick distributions, memory, startup/import/build latency with hardware and workload recorded |
| Trustworthy iteration | Validate before mutation; stable identities; versioned data; replayable scenarios | Invalid edits preserve state; repeatable runs; save/reopen/migration tests |
| Open ownership | Documented formats/APIs; offline workflow; no mandatory AI account | Clean-checkout reproduction, independent use, dependency/license inventory |

Do not trade simplicity for speculative optimizations. Record a hypothesis, baseline and representative workload; measure correctness, latency, memory and developer complexity before retaining an optimization. Codex assistance does not establish a performance advantage. Never compare different quality settings or hardware as evidence of superiority.

## Initial audience and scope

Initial proving ground: small teams and individual developers making small-to-medium factory, colony or management-style games. The user explicitly broadened the engine beyond games: training, visualization, configurators and digital-twin applications are potential future uses, not current support commitments. Start with a tiny logistics scenario (source, processing/transport, destination) as the reference project. Initial development is Linux; Windows is an intended target, not verified support. [Decision0025](decisions/0025-first-alpha-platform-scope.md) explicitly selects Linux x86_64 for the first alpha candidate, with named test limits and remaining adoption gates. Desktop 3D and Vulkan remain the rendering direction.

The reference game must exercise the engine, not become a second large product. Defer multiplayer, massive worlds, unrestricted executable mods, advanced GI, terrain, visual scripting, marketplace, and a custom general ECS until justified. *(Historical: Phase 5B has since shipped first terrain, visual scripting and networking foundations; see [PARITY-PLAN](PARITY-PLAN.md#2-where-we-are).)*

## Architecture boundaries

- Headless simulation owns state and explicit stepping; presentation observes it. Core lifecycle, state, time and commands must not require players, scores, win conditions or game modes. Game-specific behavior belongs in applications. External data ingestion, enterprise deployment, CAD/BIM import, certified simulation accuracy and digital-twin synchronization require separate future requirements; do not imply support.
- Stable authored identities and versioned scenario data precede complex world models.
- Validated commands/queries become the common surface for CLI, editor and MCP; editing operations are transactional and revision-aware as those capabilities are introduced.
- Authored content and play state are separate. Applying play changes back is explicit.
- Assets preserve original sources; derived caches are rebuildable.
- Renderer owns Vulkan resources behind a small audited boundary; isolate unsafe code and test lifetime/synchronization behavior.
- Human users can complete core workflows without AI. MCP returns bounded structured observations and actionable errors.

## Delivery sequence

*Historical: superseded on 2026-11-17 by the parity plan; see Planning authority above.*

The canonical phase definitions, deliverables, scope limits and acceptance gates are in [ROADMAP.md](ROADMAP.md). M0–M3 now provide the local seed, saved-scenario workflow, first Vulkan schematic view and visual authoring. M4 now provides the bounded native editor-owned MCP proof; M5 now supplies bounded neutral scenes and shared procedural3D; M6 now supplies the bounded OBJ/cache/WGSL iteration route; M7 now provides the standalone application kit and delivery challenge; M8 independent reuse and the allocated editor authoring/tooling slices are complete within their recorded Linux development scope; M9 prototype qualification remains incomplete alongside the new2026-11-05 capability sequence. The accepted post-M3 revision separates shared scene/3D foundations, content iteration, standalone application kit, independent reuse proof and public alpha (M5–M9).

A dependency-free prototype is a temporary scope choice, not a ban on libraries. Authoring undo restores authored changes; simulation reset/replay is distinct from runtime rollback.

## Early experience acceptance

- A clean checkout has documented prerequisites and a short command to a successful visible or textual result.
- Invalid inputs fail clearly, return nonzero status, and preserve state where mutation was attempted.
- Repeating a documented scenario produces the expected result within its stated determinism contract.
- A later editor or MCP client uses the same validated operations; failures are explainable without reading engine source.
- Runtime builds do not require editor or MCP services.

Market demand and comparative workflow advantage remain unvalidated. [Market research](MARKET-OPPORTUNITIES.md) supplies hypotheses, not proof. Source licensing is MIT OR Apache-2.0 under decision0007. Hardware floor and supported binary/alpha release commitments remain unresolved; new3D rendering follows decision0006.
