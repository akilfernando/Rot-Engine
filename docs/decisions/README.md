# Architecture and project decisions

- [The scene a build starts](2027-01-02-the-scene-a-build-starts.md) records how P5B-323 picks a scene for a project that names none, and what stops it.
- [Numbers that show while dragged](2027-01-02-numbers-that-show-while-dragged.md) records how P5B-326 draws an unfinished value without writing it, what ends the picture, and which decal a click selects.
- [Edit keys for the pane in use](2027-01-02-keys-for-the-pane-in-use.md) records how P5B-322 decides whether Rename, Duplicate and Delete mean an asset or an object.
- [Terrain in chunks with steps of detail](2026-12-31-terrain-detail.md) records how P5B-314 decides how coarse far ground may be, and why paint and light count.
- [Trying a Play Check on the current scene](2027-01-02-trial-run-on-the-current-scene.md) records when P5B-324 offers a temporary run, which scene it belongs to and how a receipt says so.
- [Prefab size and updated copies](2027-01-01-updated-prefab-copies.md) records how P5B-321 tells a prefab's new copies from the creator's edits, and what Save and a changed file do with them.
- [Linux first, and proof before breadth](2027-01-01-linux-first.md) records the user's decision that Windows blocks nothing for now, and that new features wait.
- [The script debugger on a running build](2026-12-31-debug-a-running-build.md) records how P5B-313 stops a Development Build from the editor, and when the game lets go.
- [Import and build scripts](2026-12-31-import-and-build-scripts.md) records how P5B-312 asks a person before a project's import and build scripts run, and what the answer covers.
- [Play tests in Lua](2026-12-30-play-tests.md) records how P5B-310 plays a game from a test, what a wait means and what a test cannot catch.
- [Screen-space reflections](2026-12-30-screen-space-reflections.md) records how P5B-303 learns what each pixel mirrors, and what the other way would cost.
- [Particles on the graphics card](2026-12-30-gpu-particles.md) records how P5B-306 counts particles in the game, moves them on the card and gives them back after a lost device.
- [Assets loaded by address](2026-12-30-assets-by-address.md) records how P5B-307 reads an asset while the game runs, on which tick a script is told, and when the asset goes.
- [Mixer snapshots with effects](2026-12-30-snapshots-with-effects.md) records how P5B-308 moves a bus's effects between snapshots, and why it has a filter of its own.
- [Folders in the Hierarchy](2026-12-30-hierarchy-folders.md) records where P5B-305 keeps folders, what an older editor says to them, and why a game never sees one.
- [Walkable ground that follows the level](2026-12-30-ground-that-follows-the-level.md) records how P5B-302 bakes only what changed on a worker, and keeps every run the same.
- [Large worlds in parts](2026-12-30-large-worlds.md) records how P5B-297 brings and removes scenes by distance, on which tick, and what is kept of them.
- [Save a Timeline as pictures and sound](2026-12-30-render-sequence.md) records how P5B-300 plays a game off screen at exact steps, and why it runs in the player.
- [Several Scene views, and Simulate](2026-12-30-several-scene-views.md) records how P5B-298 shares one editor between four views, and runs a scene with no player.
- [Loose bones and wind with a place](2026-12-30-loose-bones-and-placed-wind.md) records how P5B-299 gives part of a character to physics while the Animator plays the rest, and how it joins the two again.
- [The Version Control pane](2026-12-30-version-control-pane.md) records how P5B-304 commits and discards through Git, what it never runs and where copies are kept.
- [Light shafts in fog](2026-12-30-light-shafts-in-fog.md) records how P5B-291 adds up the light in the fog, what sees it and what it costs.
- [Right-to-left text](2026-12-30-right-to-left-text.md) records how P5B-301 orders and joins Arabic and Hebrew beside epaint, and mirrors a Canvas.
- [The view under water](2026-12-30-underwater-view.md) records how P5B-285 finds what is under water and draws a camera in it.
- [2D characters on bones](2026-12-30-sprite-rigs.md) records how P5B-294 bends a sprite through the skin path of 3D models, and how it works out weights.
- [2D lights and sprite atlases](2026-12-30-2d-lights-and-sprite-atlases.md) records how P5B-287 lights sprites without the 3D surface shader and packs pictures into pages that stand in for them.
- [Terrain shapes](2026-12-29-terrain-shapes.md) records how P5B-288 makes noise, stamps and erosion the same on every machine, and how the preview works.
- [Several scenes open together](2026-12-29-several-scenes-open.md) records how P5B-290 keeps one active scene, moves objects between scenes and plays them together.
- [Particle meshes and lens flares](2026-12-29-particle-meshes-and-lens-flares.md) records how P5B-284 draws particles as meshes and finds how much of a flare's source shows.
- [Touch input](2026-12-29-touch-input.md) records how P5B-293 reads fingers, shares the first with the mouse, and why.

- [The host decides, the player does not wait](2026-12-29-host-decides.md) records how P5B-295 runs a player's step in two games and corrects it, and why.
- [Network relevance and the fast path](2026-12-29-network-relevance-and-fast-path.md) records how P5B-289 hides far objects and uses UDP beside TCP, and why.

- [Session access and Lua publication](2026-12-14-agent-consent.md) records the optional docked grant and global Lua review preference.

- [Project-wide Input Actions](2026-12-10-project-wide-input-actions.md) records the approved map ownership and pre-release compatibility scope.

- [Own FBX reader](2026-12-04-own-fbx-reader.md): the user chose a reader written here over a third-party FBX library.
- [Audit follow-up](2026-12-03-audit-follow-up.md) records the approved recovery and memory policies, deferred browser pilot and immediate repair queue.
- [Recovery slot lifetime](2026-12-03-recovery-slot-lifetime.md) implements the recovery policy: separate drafts, explicit Accept and the 16-slot bound.

- [The Rot style is visual only](2026-12-04-rot-style-is-visual-only.md): the user removed themed wording; copy is the same in every style.
- [Plan document owners](2026-12-04-plan-document-owners.md): the parity plan holds Unity and Unreal parity only; who owns which plan document.
- [2026-12-05 — Ask the creator to name and create a scene](2026-12-05-ai-new-scene-request.md).
- [2026-12-05 — Ask the creator to open a saved scene](2026-12-05-ai-scene-open-request.md).
- [Agent in the editor](2026-12-04-in-editor-agent.md) records the Linux docked provider pilot and its approval lifetime.
- [Independent local AI sessions](2026-11-30-independent-ai-sessions.md) records the reviewed P5A-22 design.
- [Windows local AI transport](2026-11-30-windows-local-ai-transport.md) extends the local approval flow to Windows.
- [Trust AI apps once](2026-11-17-trust-ai-apps-once.md) (2026-11-17) replaces 0050's per-adapter approval for named AI apps.
- [0050 Session-bound MCP authority and owned retirement](0050-session-bound-mcp-authority.md) records the three approved E2a product bundles and CP1-only scope; implementation/security proof remains gated.

Decisions record context, alternatives, rationale, consequences and status. Read [current status](../STATUS.md) and the individual decision's status before treating an old choice as current.

| Record | Decision |
| --- | --- |
| [0001](0001-product-foundation.md) | Product foundation and application-neutral direction |
| [0002](0002-proportionate-verification.md) | Proportionate verification and the shared check runner |
| [0003](0003-scenario-and-vulkan-boundaries.md) | Logistics scenario persistence and initial Vulkan boundaries |
| [0004](0004-editor-session-and-ui.md) | First editor/shared session; 3D split superseded by 0006 |
| [0005](0005-live-mcp.md) | Local editor-owned native MCP proof |
| [0006](0006-scene-and-shared-3d.md) | Bounded neutral scenes and shared procedural 3D |
| [0007](0007-open-source-publication.md) | Public source hosting, dual license and contributor workflow |
| [0008](0008-content-import-and-refresh.md) | OBJ assets, stable catalog, cache and controlled shader refresh |
| [0009](0009-spirv-validation-compatibility.md) | Bounded SPIR-V compatibility patch and corrected validation evidence |
| [0010](0010-standalone-application-kit.md) | Application-owned behavior, reusable host and standalone development packages |
| [0011](0011-behavior-scripting-experiment.md) | Two authoring paths and a provisional bounded Rhai behavior experiment |
| [0012](0012-motion-lab-project.md) | Separate authored Motion Lab project and runtime state |
| [0013](0013-scene-object-lifecycle.md) | Generic construction, display names and stable identities |
| [0014](0014-group-authoring-and-gizmo.md) | Atomic grouped authoring and bounded gizmo toolkit |
| [0015](0015-keyboard-workspace-and-camera.md) | Keyboard ownership, persisted workspace and projection/navigation |
| [0016](0016-derived-mesh-cache-and-snapshots.md) | Packed derived cache and shared immutable mesh snapshots |
| [0017](0017-viewport-antialiasing.md) | Capability-aware bounded hardware antialiasing |
| [0018](0018-language-neutral-behavior-authoring.md) | Scene5 source/binding/property data and byte-pressure history |
| [0019](0019-provisional-lua-backend.md) | Provisional isolated Lua backend, preserving language-neutral data |
| [0020](0020-local-recovery-checkpoints.md) | Detached recovery checkpoints and measured serial-worker ownership |
| [0021](0021-editor-behavior-runtime.md) | Embedded behavior editing, keyed owning VM worker and bounded data parity |
| [0022](0022-independent-scene5-consumer.md) | Non-game Scene5 consumer and selected independent app exports |
| [0023](0023-derived-behavior-working-copies.md) | Derived working copies, explicit conflicts and saved-base authority |
| [0024](0024-owned-behavior-debug-stops.md) | Owned debug stops, exact stepping and asynchronous cancellation |
| [0025](0025-first-alpha-platform-scope.md) | First alpha Linux x86_64 scope with named evidence and Windows retained as intended target |
| [0026](0026-editor-granted-scene-persistence.md) | Explicit editor-granted scene Save/SaveAs through MCP |
| [0027](0027-creator-content-and-runtime-delivery.md) | Creator launch descriptor, accepted source closure and shared standalone export direction |
| [0028](0028-viewport-observation-and-launch-framing.md) | Guarded rendered observation, transient viewport controls and explicit launch framing |
| [0029](0029-opaque-material-and-texture-ownership.md) | V1 scene-owned opaque materials, typed texture assets and compatibility boundaries (accepted bounded V1) |
| [0030](0030-bounded-asset-preparation-and-publication.md) | V1 measured responsiveness dependency: bounded preparation/publication and deferred MCP/root ownership (implemented and qualified within V1/V2a) |
| [0031](0031-authored-diffuse-lighting.md) | Accepted bounded V2a authored diffuse lighting |
| [0032](0032-nonvisual-editor-progress-and-bounded-retirement.md) | Nonvisual model progress and bounded retirement; fenced hidden Close may await exposure |
| [0033](0033-bounded-sun-shadow-feasibility.md) | Bounded Sun shadows, actual-displayed bounds, map ownership and creator/runtime closure (accepted bounded V2b) |
| [0034](0034-direct-lit-dielectric-surface-feasibility.md) | V3a opt-in direct-lit dielectric/HDR/import-policy feasibility (experimental, acceptance pending) |

- [0039 Pending recovery repair and preserved source checkpoints](0039-pending-recovery-repair.md) records the approved first-phase compatibility and journal ownership choice. Native qualification remains in progress.

- [0040 Cumulative application payload admission](0040-cumulative-application-payload-admission.md) records the accepted AUD-005 boundary.
- [0041 Compact mesh GPU storage](0041-compact-mesh-gpu-storage.md) records the candidate AUD-006 representation.
- [0042 Worker-owned export staging](0042-worker-owned-export-staging.md) records the candidate AUD-007 lifecycle.
- [0043 Checked picking and camera framing](0043-checked-picking-and-camera-framing.md) records the candidate AUD-008/016 numeric and failure-feedback contract.

- [0046 F2a measured performance tradeoff](0046-f2a-measured-performance-tradeoff.md) records user-accepted retention with the dense-state cost and unresolved cause preserved.

- [0047 Read-only creator HUD](0047-read-only-creator-hud.md) records the F3a implementation contract, bounded transport and coherent passive presentation.
