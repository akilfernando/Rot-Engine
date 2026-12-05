# Engine capability gaps

> **Superseded 2026-11-17.** The current capability inventory is in the parity plan. Kept as history; do not use it to choose or plan work. See [PARITY-PLAN](PARITY-PLAN.md#2-where-we-are).

Updated2026-11-10. Root/Astra strategic assessment, with state/UI rows reconciled against accepted F2a source `6e44269`, F3a source `7b89344` F3b production source `2eb37a8` and accepted F3c product source `01fe8f9`. Other rows retain their recorded subsystem evidence. This is a product gap inventory and proposed dependency order, not an approved implementation schedule, feature-parity promise or evidence of support. [STATUS](STATUS.md) owns verified deliveries; [ROADMAP](archive/ROADMAP.md) owns milestones.

For a current cross-engine view, see the
[November 16 feature parity comparison](research/MATURE-ENGINE-PARITY.md).
The inventory below retains its dated observations. The cumulative source
and qualification records supersede its older flat-scene baseline. Bounded
hierarchy authoring, Undo/Redo and Save/reopen are installed locally, with
explicit runtime/export limits. See [STATUS](STATUS.md) and the current
[roadmap](archive/ROADMAP.md) for delivery and the proposed next slice.

## Confirmed direction versus proposed scope

The user explicitly requires lighting, shaders and textures as core product capabilities, and LOD and ray tracing further down the line. Creator-first design, lean measured implementation and first-class direct-editor/native-MCP workflows remain requirements. V1’s bounded opaque-material/UV/PNG contract, V2a authored diffuse lighting and V2b bounded Sun shadows are accepted within their recorded scopes. V3a direct-lit nonmetallic surfaces are accepted with verified handoff within their bounded scope. Richer material/shading/environment and broader shadow contracts, physics libraries, general asset formats, animation systems and future rendering architecture remain to be selected. Historical M0–M8 checkpoints are narrow prototype achievements, not a complete game-engine baseline.

## Capability inventory

Inspected owning sources: `crates/rot-scene/src/lib.rs` and `authoring.rs`, `crates/rot-assets/src/lib.rs`, `crates/rot-render/src/lib.rs` and `scene.wgsl`, `crates/rot-app/src/lib.rs` and the current status/evidence guides. Existing lower-level primitives do not prove a complete creator workflow.

| Area | Current boundary | Missing product workflow to plan |
| --- | --- | --- |
| Visual authoring | V1 shared opaque materials, complete OBJ UVs, bounded opaque PNGs/samplers/linear-light mips, safe refresh and direct/MCP/recovery/standalone workflows; V2a accepted one Sun/four points/ambient with diffuse authoring; V2b accepted optional bounded builtin Sun shadows; V3a adds authored normals/scalar nonmetallic roughness/linear HDR/manual exposure/fixed SDR output through qualified editor/MCP/recovery/apps; V3b adds explicit linear roughness images, bounded shared replacement and exact creator/runtime delivery; last-good WGSL replacement remains separately bounded | Metallic/environment lighting, normal maps/tangents, transparency, broader color management and shadows through equally complete workflows |
| Camera/view ownership | Editor perspective/orthographic/axis/orbit/Fit and an optional exported initial camera through GUI/MCP/kit/runtime. F1 fixtures omit that option | Persisted scene-camera components, tracking, lifecycle/aspect policy and richer player-view authoring. The F1 running fixture crops its cube; general camera/presentation quality remains unqualified |
| Scene composition | Flat stable-ID objects with transforms/meshes, shared history and save/recovery | Parent-child transforms, reusable prefabs/instances with clear overrides, scene composition/loading and runtime lifecycle |
| Content pipeline | Bounded UV OBJ/opaque PNG import, stable IDs, source-preserving caches and accepted material/texture export closure | Rich scene/material/animation import, dependency tracking, reimport, compression and runtime asset loading/unloading; select formats from actual creator needs |
| Interaction and player UI | Code-first egui UI, picking and accepted I1a keyboard action authoring/remapping, opt-in Lua API2, guarded programmatic Step and two exact interactive exports; accepted F3a adds one corner-anchored group/up to32static or typed committed-state labels through editor/native MCP, raw recovery and exact standalone delivery. Accepted F3b adds shared button rows, complete typed constant command bindings, native focus/input ownership and Play/Pause activation through both creator paths and exact exports | Accepted F3c below supplies bounded state-driven screens. General nested/freeform layout, additional widgets, pointer/gamepad gameplay action authoring and broader focus/accessibility/device acceptance |
| Motion and physical interaction | Scripted fixed-step transforms, primitive sweeps and targeted sensor overlap. Lua API7 adds [bounded kinematic slide](decisions/2026-11-16-kinematic-move-and-slide.md) for one sphere against stationary sphere/rotated-box blockers | General trigger/event lifecycle, rigid-body dynamics, capsule and slope-aware character controllers, animation clips, skeletal animation and blending |
| Sound | No general authored audio workflow demonstrated | Import/playback, spatial sound, volume/mixing and packaged resources |
| Application state | Accepted F1 typed per-binding state and one nonvisual Application owner. Rust/editor/MCP author defaults and inspect committed values; API4 execution writes own-state patches with tick-start peer reads and atomic state/TRS commit. F2a adds computed initialization and typed paused Application commands with separate commit revision, accepted with the documented dense-state performance tradeoff. Actual recovery and both creator/export paths qualify within recorded limits. F3b adds distinct running/paused button intents against the current owner commit, preserving the existing paused exact-commit API. Rust Application consumers separately own arbitrary Rust state/UI | Broader event lifecycle, dynamic player UI, runtime save/load and scene transitions. Creators define their own objectives/counters and rules using these facilities |
| Scale and diagnostics | Mesh instancing, retained buffers/mips, named CPU/GPU/resource observations and accepted cumulative admission/compact GPU storage, source-unit picking/Fit and worker-owned export cleanup. Scenes capped at256geometry/light targets, combined64mesh/texture assets,48MiBgeometry and64MiBtexture admission payload | Representative larger-workload profiling/budgets, visibility culling, mesh LOD and expanded texture scaling/streaming; then larger scenes as justified |
| Delivery and extensibility | Linux code-first/content exports, source/API documentation and provisional Lua tooling | Broader platform/input/device acceptance, project settings/build ergonomics and a stable extension path; no unsupported-platform promise |

Navigation/pathfinding, terrain/world tools, particles/VFX, cinematics and networking are additional application-dependent tracks. Proper 2D tooling is a separate product-scope question. Not every engine needs all of them at once; choose them from creations that exercise real needs. Reuse suitable maintained libraries where they fit rather than rebuilding every subsystem.

## Packaged audio — 2026-11-16

[One-shot WAV feedback](decisions/2026-11-16-packaged-audio-feedback.md)
supports non-positional Lua-triggered playback in editor and relocated
Linux applications. Native MCP can import assets and author the typed
property through existing guarded tools. Platform breadth, positional
sound, mixer buses, looping and streaming remain further work.

## LOD and ray tracing

LOD reduces geometry detail when it contributes less to the image. Plan mesh LOD alongside visibility culling, texture mipmaps and measured CPU/GPU/memory costs; they address different costs and are not interchangeable. Preserve artist control and source assets. Automatic simplification/import cost, transition artifacts and quality need real asset evidence. Current backface culling, mesh instancing and V2b cached mesh bounds are not evidence of frustum/occlusion culling or LOD support.

Ray tracing is a later quality/rendering path, potentially starting with a bounded effect such as reflections or shadows. It requires explicit hardware/API capability checks, acceleration-structure resource/update ownership, compatible materials, sampling/denoising and measured quality/cost. Keep an effective raster path; adding a ray-tracing checkbox would not deliver the workflow. This is a proposed adoption approach, not an accepted API/backend migration or a guarantee that the current abstraction already supports it.

Primary sources accessed2026-11-05: [Godot mesh LOD](https://docs.godotengine.org/en/stable/tutorials/3d/mesh_lod.html) documents import-time simplification, quality pitfalls and measuring effectiveness; [Epic hardware ray tracing](https://dev.epicgames.com/documentation/en-us/unreal-engine/hardware-ray-tracing-in-unreal-engine) documents hybrid raster/ray approaches, denoising, hardware conditions and scene-update costs. These inform tradeoffs, not Rot Engine capability or comparative-performance claims.

## Current allocation and acceptance

The user subsequently requested Astra's roadmap realignment and a targeted quality-first session goal. [ROADMAP.md](archive/ROADMAP.md#quality-first-capability-sequence) now owns the working capability sequence and qualification track; [V1](plans/V1-TEXTURED-MATERIALS.md) owns the first accepted bounded implementation contract; [V1 acceptance](evidence/V1-readiness.md) records its actual limits. This inventory is not a competing schedule. PumpBench's separately recorded focused keyboard check now passes within [its native injected-input limits](creations/PUMPBENCH.md#focused-native-keyboard-completion--2026-11-05); this closes that finite obligation without qualifying V1 or M9.

The working sequence is root/Astra-selected under the user’s realignment authorization, not user-selected individual architecture or a waiver of existing M9 adoption gates. Every selected capability includes creator interaction, scripting/Rust access where relevant, guarded MCP operations, persistence/recovery, standalone delivery, documentation and proportionate verification. Do not reduce MCP parity to setting raw numbers without useful observation/diagnostics. No public release is authorized by this assessment.


## Post-V2b planning baseline — 2026-11-06

Actual code d163569 retains relative diffuse output clamped into an Rgba8UnormSrgb scene target (`crates/rot-render/src/scene.wgsl`, `lib.rs`); there is no specular/material roughness/metalness or environment/exposure contract. The camera uniform contains only view-projection. `crates/rot-assets/src/lib.rs::parse_obj` validates supplied normal indexes but emits geometric flat normals; it does not preserve authored normals or supply tangents. These are relevant dependencies to investigate for the next material slice, not delivered support or automatic approval of an HDR/PBR/import rewrite. V2b's accepted shared shadow map and bounds can be reused under unchanged inputs, with material/camera/color/lifetime changes requalified where they actually affect behavior.


## Post-V3b next-goal planning — 2026-11-07

Accepted V3b adds scalar×linear roughness-data images under the0035/0036 boundaries; it does not add normals/tangents, metallic/environment reflections or richer scene composition. Actual source still has flat mesh objects with positive Euler TRS, separately stored light transforms and object-only Lua transform resolution. Root/Astra recommend [C1a Assembly Study](plans/C1A-ASSEMBLY-STUDY.md): nested transform-only Group parents, unchanged nonuniform mesh leaves, attached point lights and local hinge behavior through both editor and MCP. After the user challenges priority, root/Astra retain this as a candidate, with creator-authored interaction the revised default direction for investigation; see [reassessment](archive/ROADMAP-REVIEW.md#c1a-priority-challenged-and-reassessed--2026-11-07). This is planning only, not delivered hierarchy or an activated goal. The bounded Group/uniform-scale rule is an explicit proposed product constraint; general affine object parenting/prefabs remain separate, and the early gate must replan if it cannot serve the creator naturally.


## I1a selected recommendation — 2026-11-07

The user requests a decisive highest-contribution goal and proper contract. Root/Astra select [Creator Input Actions / Jog Bench](plans/I1A-CREATOR-INPUT.md) as the proposal: keyboard Button/digital-axis authoring and remapping, read-only per-tick Lua action access, real preview/runtime ownership and two-path standalone delivery. This addresses the source-confirmed gap between existing Rust host input/UI and creator-authored Lua interaction. Explicit tick-pinned paused programmatic Step supports MCP without global input injection; actual native controls remain separately tested. Existing runtime help/action diagnostics suffice for this slice; no authorable player UI, physics or mutable-script-state framework is implied. The user approves activation2026-11-07; implementation/qualification are in progress, not yet verified capability.


## Post-I1a planning — 2026-11-07

I1a is complete within its accepted input/action/authoring/runtime limits. Actual Scene11geometry objects still have no collider fields, and Lua's immutable tick-start transform world has no shared spatial-query contract. Root/Astra recommend [P2a Spatial Queries / Clearance Bench](plans/P2A-SPATIAL-QUERIES.md) ahead of the retained C1a candidate. Sphere translation sweeps against explicit rotated box blockers plus sensor occupancy would let authored motion respond to the environment. This is a planning proposal, with library/shape/API/version/budget choices to qualify at an early runnable gate. Automatic physical constraints, rigid-body dynamics, general triggers/events and character controllers remain separate capabilities. The subsequent user approval activates P2a2026-11-07. The primitive/dependency probe precedes production implementation and the early gate.


## Customer-project readiness assessment — 2026-11-09

This assessment is a recommendation based on inspected current owners and retained creator/runtime evidence. The user explicitly confirms creator-owned scoring/menu/application rules, supported by reusable engine facilities. It activates no new implementation or Goal-tool goal. Historical M0–M8 labels measure their original prototype contracts. They do not measure a percentage of the expanded engine product. Current public-alpha qualification remains incomplete.

The strongest delivered path is a small Linux interactive visual application with supported OBJ/PNG assets, opaque materials/lighting, authored transform behaviors, keyboard actions and bounded spatial interaction. Ordinary editor and native MCP routes can save/recover/reopen and deliver a standalone application. Rust application authors can additionally implement their own state, UI and completion through `rot_app::Application`. Finishing a particular supported application is possible today, as the retained examples demonstrate. An independently adopted customer product built entirely through editor/Lua still needs broader game/application workflows.

| Project type | Current readiness judgment | Principal remaining obstacle |
| --- | --- | --- |
| Small exhibit, scripted mechanism or constrained interactive visual demonstration | Demonstrated end-to-end in retained bounded examples | Independent first-run adoption and named deployment/hardware support |
| Small code-first Linux game/application with custom egui interface | Feasible for a Rust developer inside supported limits | Developer supplies application mechanics/UI and any missing domain services; customer handoff/support remains unqualified |
| Complete editor/Lua-authored small game | Input, spatial motion, F1 state, F2a initialization/paused commands, F3a passive feedback and F3b running/paused authored buttons are delivered foundations | General UI/menu composition, event/scene lifecycle and selected sound/content needs |
| Character/action game or larger production | Substantial capability work remains | Composition/import, animation/physics, content scale, devices/platforms and production qualification according to the creation |

The user subsequently directs addressing the significant remaining gaps before a test project. The [foundation sequence](plans/CREATOR-FOUNDATIONS.md) now owns that working order. [F1 runtime state](plans/F1-RUNTIME-STATE.md) is accepted with a nonvisual application owner and exact creator/runtime parity. Later lifecycle/runtime UI and composition/content/physics/audio/scale packages have separate bounded contracts. Small subsystem/native fixtures verify every slice, and the substantial integrated project follows the selected foundation work. Creators define their own scores, objectives, menus and rules through reusable state/scripting/UI/lifecycle facilities.

The runtime-state recommendation addresses an inspected host API bottleneck. `rot-behavior::Engine::evaluate_with_input` recreates the Lua module/environment and returns `Transform`; `rot_app::Application` separately permits Rust-owned `ui`, `input`, `reset` and `completed`. Prefabs/hierarchy remain important for repeated construction but do not supply scores, objectives or player feedback. Audio, pointer/gamepad, reusable composition, richer import and animation/physics should follow from the chosen game's actual requirements. LOD/culling and later ray tracing retain their existing measured-scale/quality order.

Before calling that scope customer-ready, require an independent creator to build and finish a project from the guide, without engine-source patches or continuing author assistance. The exact application must package/reopen/recover and run on its advertised deployment environment, with meaningful quality/cost and UI/MCP evidence. NVIDIA native results are retained; Intel presentation and broader Linux binary compatibility remain unresolved qualifications. No numerical completion percentage or calendar delivery estimate is established by this assessment.

## F1 capability checkpoint — 2026-11-09

Root/Astra retain source3c8fc8f for bounded creator-defined runtime state, with direct editing/native MCP, raw-draft recovery, exact standalone and named cost evidence. This supersedes the per-run-state gap in the earlier customer-readiness starting assessment. Lifecycle/runtime UI, composition/content/physics/audio/player data/devices and remaining visual/scale/platform work retain separate contracts. The existing optional initial export view is distinct from general authored scene-camera/tracking/presentation ownership. [F1 evaluation](archive/ROADMAP-REVIEW.md#f1-runtime-state-evaluation--2026-11-09).

## F3a capability checkpoint — 2026-11-10

Accepted F3a supplies reusable passive live text through ordinary editor/native MCP, raw-draft recovery, history and exact exported delivery. Sampled NVIDIA native appearance/resize is qualified after the user-authorized reboot; earlier Intel black-capture cause remains unresolved. F3b below subsequently supplies authored controls and commands during Play. Broader composition, content, physics/animation, audio, player persistence and platform gaps retain their separate scope. [F3a evaluation](archive/ROADMAP-REVIEW.md#post-reboot-f3a-acceptance).


## F3b capability checkpoint — 2026-11-10

Accepted F3b supplies one reusable button→creator command→state/HUD workflow during Play/Pause through ordinary editor/native MCP and exact standalone delivery. It retains one corner group/up to32total labels/buttons, static captions and explicit typed constants. Actual broken-reference repair, raw argument recovery, compact/scaled keyboard editing, pointer/focus/lifecycle cancellation and visible errors qualify. Button-enabled generic applications use one completed UI-frame input buffer. Frozen CPU references and the finite default-editor resource probe pass within their named scope. F3c below subsequently implements bounded state-driven panels and conditions. General nested/freeform layout, additional widgets, richer lifecycle/content/audio/physics and broader device/platform qualification need separate contracts. [F3b evaluation](archive/ROADMAP-REVIEW.md#f3b-interactive-controls-evaluation--2026-11-10).

## F3c accepted checkpoint — 2026-11-10

Source01fe8f9 supports up to four flat panels,32shared rows, Center/corner anchors and typed Boolean panel visibility/button availability through ordinary editor and83-tool native MCP. Creator content owns Welcome→Gameplay→Results→Retry. Current-owner eligibility, disappearing focus/held-input cancellation, conservative transparent overlap, legacy history migration and raw per-panel recovery qualify. Both independently authored projects deliver exact source-hidden/native applications. Bounded CPU and equal-history resource references pass. **Root/Astra accept F3c after the fresh matched-camera idle pair passes.** Both stopped10second/N1observations accumulate zero additional process-counter ticks, within the frozen reference. The earlier mismatched comparison remains rejected and preserved. Arbitrary/nested layout, extra widgets, creator rejection ergonomics, physical-human familiarity and broad hardware/platform qualification retain separate scope. [Current evidence](evidence/F3C-STATE-DRIVEN-SCREENS.md).

## Historical next foundation proposal — 2026-11-10

Astra/Root recommend [F4a Assembly Groups](plans/F4A-ASSEMBLY-GROUPS.md) for the current flat-composition gap. The proposal covers bounded connected assemblies and shared transform/render/spatial semantics through both creator paths. It supersedes C1a’s historical baseline. Grouping remains unimplemented. Approval is pending and development is paused at the user’s request.
