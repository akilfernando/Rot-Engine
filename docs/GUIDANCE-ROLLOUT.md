# Sol handoff for the authoring guidance rollout

On 2026-12-04 the creator chose a separate Sol-led session for implementation.
The product goal is to shorten the trip from intent to a playable, inspectable
result. A manual edit can interrupt an agent at any point. Genre, visual style
and sample values give the agent options; the creator decides what fits the game.

## Start on current trunk

1. Fetch `origin/main`, use a clean checkout, and read the session entry points
   in [AGENTS](../AGENTS.md). Find **Authoring guidance rollout** in the
   [backlog](BACKLOG.md#authoring-guidance-rollout). It is the live owner and
   package list. Sol leads this lane. Follow the brief for the first open row,
   record the claim, and take it through the usual gate and integration. When
   the lane is empty, use the [AI authoring rollout](DIRECTION.md#ai-authoring-rollout).
2. At handoff (`9827ea19`), **P5B-CAMERA-PRESETS**, **P5B-MCP-BEHAVIOR**
   and **P5B-118** were already claimed in Production tools. Look up those
   IDs on current trunk. If merged, read the landing commit for results,
   limits and the implementation to reuse. If still owned, leave their
   edits with their owners.
3. Both initial packages and the guide index are complete. The [Harbor Bell exercise](guide/harbor-bell-lighting.md)
   compares two art briefs through the editor or MCP. The
   [Walk Controller exercise](guide/walk-controller.md) builds an editable
   route from fresh Basic 3D. Help → Authoring Guides and `rot_tools` search
   these guides and the follow-camera framings through the shared index.

The creator also endorsed an [in-editor agent panel](DIRECTION.md#work-with-an-agent-inside-the-editor).
Its proposed camera playtest can reuse Cart Course and its shared-edit checks.
Plan that pilot separately. The look and movement trials can proceed with
the existing external MCP client.

## What the investigation established

The [129-case inventory](guidance-inventory.md) is the complete research
input. To see the look cases, run `rg 'A21|A27|A34' docs/guidance-inventory.md`.
Three investigators and a review of project
setup, scripting and progression examined `cb67640f`. They found MCP
source for part of 39 decisions, editor or sample evidence for 75, and
15 ideas needing investigation. The research checked source paths. Live
client behavior, time saved and creative quality still need trials.
The [collection design](AUTHORING-PRESETS.md) defines practices, presets,
recipes, compatible revisions and project-specific overrides.

| Work to reuse | What it establishes and what to check |
| --- | --- |
| Camera framing · G01, G04 | Cart Course authors a 4.5-unit arm. The camera pilot compares 3 and 6 and accepts custom values. Use its Inspector/MCP comparison, stale-write recovery, Undo and save/reopen evidence. The creator judges the shot. [Cart Course](../examples/content/chase-camera/README.md) |
| First mechanic · F07, G08 | The Visual Script package exercises creating and attaching a graph through MCP. Check its actual scope at landing. A button rotating a cube demonstrates input and graph creation. A walking character additionally needs a controller, solid ground, actions and movement code. [Visual Script route](../crates/rot-mcp/src/visual_script_tools.rs) |
| Two rooms and a build · A06, F14, E30 | Dry runs found stale prefab instances, a new room without controls, and a reachable room omitted from the build. Reuse the P5B-118 fix or its open findings. Replay the route in a relocated player. [Observed failures and repair brief](https://github.com/akilfernando/Rot-Engine/blob/9827ea19de49c7cbbcde66116f752cd721efe1b6/docs/briefs/P5B-118.md) |

## Decisions after the first two packages

1. **Compare the two trials and the camera result.** Start with the same
   sample and task on the baseline revision, then use the new guidance.
   Match client, model, hardware and cache conditions where feasible. Time
   first usable Play separately from a warm edit to visible feedback. Count
   calls, avoidable retries and creator interventions. Record intentional
   exploration separately. Run the ordinary editor path with AI disconnected.
   For each route state what was observed, what required a shell or a person,
   and what still needs a creator or target device. Put results in the
   package commit or PR and remaining work in the usual follow-ups.
2. **Promote only what the trials justify.** The first searchable index
   covers the lighting, movement and camera trials. Keep the reference with
   the owning feature, and let both editor help and MCP read it on demand. Each
   entry needs an ID/revision, applicability, evidence and limits, options,
   fields or assets affected, a read-only inspection route, and a cheap
   check after applying. Reuse normal editor commands and their permission,
   Undo and save semantics. Preserve project-specific values and unrelated
   manual edits. Make the precise reason visible when an agent needs an
   unavailable operation.
3. **Widen by demonstrated friction.** Candidate next slices are HUD/input
   and accessibility (E01, E06, E08), shared assets (A06, A20), and
   release preflight (E30, E33, E35). A screen-reader promise needs a
   player-facing test, and build-status inspection alone does not start a
   component build. Write the next bounded brief from current code and
   the measured obstruction. Keep engine repairs in the owning feature.
   The 129 research rows are candidates for choosing work.

**Exit evidence for the first rollout.** A fresh agent can discover a
choice, try it, verify its effect and resume after a creator edit. Someone
working offline can make the same change. A third-person traversal and
two intentionally different looks produce playable results that can be
reopened. Report the measured costs and preserved differences alongside
remaining client, hardware and creative-review gaps. Make any expansion
decision from this evidence.
