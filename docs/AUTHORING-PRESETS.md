# Authoring guidance and presets

For implementation, start with the [Sol rollout handoff](GUIDANCE-ROLLOUT.md).
It connects the [case inventory](guidance-inventory.md) to the live package queue.

The user wants Rot to help creators and agents choose and apply good starting
points across the engine while preserving each game's identity. This is a
proposed product design. Today Rot has individual presets, editable samples
and MCP reference topics. The shared collection and contextual selection
described here are development targets.

## What belongs in the collection

Organize entries by decisions a developer makes, such as framing a target,
crossing a space, colliding with a wall, shading a surface or exposing a
shot. One decision can be relevant to many genres. A **practice** explains
when a technique helps, what it costs and how to judge it. A **preset** gives
editable values or asset bindings for a precisely named set of fields. A
**recipe** connects related decisions for an outcome, such as a controllable
third-person character. Its parts can be replaced or skipped independently.

Keep one version-controlled entry beside the feature or sample that can
demonstrate it. The editor help and MCP catalog should read the same content.
An author should be able to answer each of the following questions.

| Question | What an author supplies |
| --- | --- |
| When does this help? | Stable ID and revision, intended outcome, searchable terms, applicable components, input scheme, asset or hardware needs. |
| What can I choose? | The trade-off between plausible approaches, parameters with units, an example value or useful range, and what would justify going outside it. Engine limits come from the component schema. |
| What will change? | The target roles and fields, dependencies, editable values, affected shared assets and scope. Resolve roles such as “player” to this project's actual objects. |
| Why trust it here? | A Rot sample, implementation, measurement or cited source, the conditions it covers, and a short check someone can repeat. Label an untried suggestion accordingly. |

For example, a camera framing entry might own only `view.arm_distance`
in world units. The stock Cart Course authors 4.5. A creator can try 3 to
see more of the character or 6 to see more of the route, then enter 5.2
if that suits the shot. Those two variations are proposed experiments.
The sample supplies the reference behavior at 4.5. Target, FOV, collision
probe, player look and scene exposure all belong to other decisions.
[Cart Course](../examples/content/chase-camera/README.md)

## From a request to an editable result

1. **Read the brief and the project.** The agent interprets “third-person”
   or “realistic” and inspects the current character, camera, input, assets
   and target quality as relevant. Keep the creator's stated priorities,
   accepted project conventions and observed values distinguishable from
   the agent's assumptions. A later manual edit is fresh information.
2. **Find a short set of useful choices.** Filter entries by available
   capabilities, then rank by fit to the intent and current project.
   Show why each fits, a meaningful trade-off, and any missing dependency.
   For a broad request, offer materially different options. The agent can
   try a reversible choice immediately and explain the assumption at
   handoff. Ask when a decision would commit substantial work or belongs
   to the creator. For a precise request, go straight to the relevant
   option. Custom values and ordinary editor operations stay available
   even when the catalog has no match.
3. **Apply only the chosen parts.** Let a person or agent select, mix or
   revise the proposed values. Expose the before/after changes and whether
   they affect an instance or a shared source. A read-only lookup never
   applies a preset. An authorized edit can proceed directly. Use the
   usual guarded editor commands and Undo where supported. On stale state
   recompute from a fresh read. For asset writes, expose partial results
   and reuse anything already created on retry.
4. **Play, compare and take over.** Return the affected IDs and a cheap
   check suited to the decision. Committed values are ordinary project
   data and survive disconnect, save and reopen. Anyone can change one
   value in the Inspector or in project-owned game logic. Preset updates
   never silently rewrite an authored game. Creators should also be able
   to capture selected fields as a named project preset and share that
   convention with their next agent.

## Two briefs that test the design

**“Make a third-person game.”** Start with named move and look actions,
a controller fitted to the character, a camera targeting it and a short
playable route. Pick speed from the space and the desired traversal time.
For example, crossing 12 world units in three seconds suggests testing
4 units/s at steady speed. Acceleration, turning and animation then affect
how that actually feels. Canopy's 5.3 units/s and 1.6 run multiplier are
values authored for its particular platformer. Rot's Character Controller
already builds a capsule. Size its radius and height against the mesh and
doorways. A box blocker can describe a wall and a sensor can mark a goal.
[Canopy movement](../examples/rot-platformer/Assets/player.lua) · [Controller and sensor guide](guide/physics.md#set-up-a-character-or-a-sensor)

For a wide Icelandic pass, try a longer arm and frame the next landmark.
For a close encounter, bring the character forward in the frame and test
how quickly the player can turn beside a wall. Either camera can go with
either movement speed. Try the same doorway, turn and climb in Play. When
the creator widens the framing by hand, a later “slow the walk” request
should change only locomotion. A fresh project also needs actual movement
logic and bindings. Surface any missing authoring operation or asset to
the agent so a configured camera alone cannot be mistaken for a playable.

**“Give it a realistic look that still feels like fantasy.”** Inspect the
materials and reference lighting first. For wet basalt, try Rot's lit
metallic-roughness shader with a nonmetal surface, a base-color texture
and variation in roughness where water collects. Use existing project
textures when suitable. If there is no roughness map, a readable scalar
is a workable first pass. Explain the import role when using a map.
Draw attention to a custom shader when a specific effect calls for it.
[Rot material and texture guide](guide/assets.md) · [Khronos material reference](https://github.khronos.org/glTF-Tutorials/gltfTutorial/gltfTutorial_010_Materials.html)

The same basalt can belong to a cool overcast coast with restrained
highlights, or a clear low sun with warm edges and blue shadow. Let the
agent choose lighting, sky, exposure and grading separately. Preserve
an artist's palette and any existing custom shader. Bloom, fog and depth
of field each need a purpose in the shot. Compare matched Game views in
motion for material response, readable silhouettes and the intended mood.
Check the frame cost on the target hardware. Fidelity controls should
preserve the chosen look. Rot already distinguishes **Cinematic**, which
changes a whole post-processing look, from **Performance AA**, which
changes anti-aliasing alone. [Look guide](guide/look.md#set-the-atmosphere-and-post-processing) · [Rendering direction](RENDERING.md)

## How the collection stays useful as Rot grows

- **Grow coverage with the engine.** Use the [parity scorecard](PARITY-PLAN.md#2-where-we-are)
  to find important decisions with weak guidance across gameplay, physics,
  animation, rendering, audio, UI, performance and delivery. Add an entry
  with its owning feature when it answers a real creator question. Check
  for an existing practice before making a genre-specific copy. Build the
  searchable index from the entries and load detail on demand.
- **Maintain entries like the features they describe.** When a component,
  import role, unit or command changes, check the affected entries in the
  same change. For applicable presets, validate referenced fields, units,
  asset roles and sample application against the engine. Update the
  example or mark it unavailable for that version. Keep old IDs resolvable
  to their revision or replacement. Project-specific variants retain their
  source and overrides. Reapplying an updated preset is an explicit edit.
- **Test for creative range.** Give two fresh sessions the same starting
  assets with different briefs. Compare the playable results against each
  brief's intended differences, such as a visible landmark versus a
  close readable character. Ask creators whether those differences came
  through. Count time to a useful first result, handoffs and overrides.
  Pixel differences or random parameter changes alone say little about
  whether the guidance helped.
- **Build in slices.** Start with a framing choice on Cart Course through
  the Inspector and MCP. Next exercise the whole controller on a fresh
  project and the two looks on a common material scene. Use these different
  cases to decide what deserves a shared data format, preset browser and
  project overrides. Follow the rendering plan's cross-project and
  upgrade checks before publishing a library of transferable look profiles.
