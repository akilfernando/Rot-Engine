# Product direction

Updated 2026-12-04. The [founding decision](decisions/0001-product-foundation.md) authorized development. Dated entries distinguish user direction from agent proposals.

## Product identity — 2026-11-17

The product is **Rot Engine** (short form **Rot**). On 2026-11-10 the user first named the visible product Rusterize over the original Ruster working name and supplied a [graphite-and-mint editor brief](branding/RUSTERIZE-UI-BRIEF.md); on 2026-11-16 the visible brand became Rot Engine with the [Rot identity](branding/rot/README.md). On 2026-11-17 the user directed renaming the remaining Ruster/Rusterize identifiers and explicitly chose the short `rot-*` crate/binary form (`rot-editor`, `rot-mcp`, libraries `rot_scene`, environment `ROT_*`, application ID `org.rot.editor`) and renamed on-disk identifiers (`.rot-assets.json`, `.rot-cache/`, `.rot-lock`, `rot-application`, `rot-runtime-kit`, Lua `Rot*` types, wire `rot-owner-1`) **without a read-old fallback**. Projects written before this change must be renamed by hand to load.

Dated evidence, decisions, plans, research, spikes, history and earlier status entries keep the names that were true when written. The GitHub repository URL, `Ruster-Audits`/`Ruster-Creations` directories and installed local artifacts keep their existing names until separately renamed. [Editor design direction](EDITOR-DESIGN.md) tracks implementation and visual qualification.

## Promise

Rot is an open Rust/Vulkan engine for creators who want to turn an idea into
something people can play, shape how it looks and feels, and distribute it on
their own terms. Games are the first proving ground for these tools. The same
foundation serves interactive simulation and visualization.

## Product positioning

On 2026-12-04 the user asked for a reason to choose Rot “from the first
playable prototype through release, both with and without AI.” The agent’s
proposed promise is **start small and keep building in the same project**.
A prototype earns its keep when the movement that felt good on day one,
the look the artist chose and the gameplay code the team wrote all carry
into the game players receive.

The proposed first audience is solo developers and small teams making a
native game. A familiar editor, strong visual defaults and short waits for
Play should reward someone working entirely by hand. A creator who brings
an AI app should gain a collaborator in that same editor. They can delegate
an edit, see it in the scene, take over by hand and keep working after the
app disconnects. In both cases the creator owns the project files and game
logic, can edit that logic in Lua or extend the engine in Rust, and controls
distribution.

Spark’s closed beta already offers browser authoring, assisted playtesting
and publishing. Full Unity also supports external agents and runtime access.
The competitive hypothesis is that the *combination* of an approachable
first session, artistic control, fast native iteration and independent
release will give a small team a reason to choose Rot and stay with it.
[Spark release notes](https://docs.unity.com/en-us/unity-spark/release-notes) · [Unity CLI announcement](https://discussions.unity.com/t/announcing-the-unity-cli-a-new-way-to-connect-your-tools-and-agents/1731104)

### What makes Rot worth choosing at each stage

These are proposed creator outcomes. Each row describes the same job from
both sides of the editor.

| Creator outcome | Working by hand | Working alongside an AI app | What would count as success |
| --- | --- | --- | --- |
| **First playable.** Find out quickly whether an idea is fun. | In a lit scene, place two landings, give the player a jump and try the gap. | Ask the app to lay out the crossing. Move the landing yourself and play again. | From opening the project, time the first **creator-authored** interaction. Record setup and any point where the creator needed help. |
| **Find the game's identity.** Make a familiar mechanic feel and look like this creator's game. | Tune the jump in the Inspector or Lua. Light the far landing so it reads at a glance. | Ask for a lighting variation, inspect it in Game, then keep, adjust or undo it. | The creator can reach the feel they wanted and recognize their chosen look at a lower quality setting. Measure the edit-to-Play wait and compare the same camera view. |
| **Grow the game.** Carry good work into the next level. | Reuse a pickup prefab on a second route, revise it once and reopen both levels. | Have the app place the linked pickups. Edit their shared source by hand and inspect which instances changed. | Both levels inherit the intended change. The team can review the project files, and a second creator can continue from that revision. |
| **Release.** Put a native game in a player's hands. | Choose startup scene, name, version and quality, build the game, and give its folder to another player. | Have a shell-capable agent run the documented build command on the saved project and summarize its size report. The creator plays and distributes the result. | On a named target, the moved build launches independently, opens the intended scene and preserves progress on relaunch. Record frame time and memory on the target hardware. |

Keep the editor usable offline and the AI connection optional. Preserve
readable files and the authored look as the project grows. Browser creation,
a marketplace and hosted generation remain proposals to
revisit when a creator task justifies them. [Rendering direction](RENDERING.md) · [Performance budgets](PARITY-PLAN.md#5-performance-budgets)

### From a creative brief to a playable foundation

On 2026-12-04 the user asked for agents to work throughout Rot through MCP.
In their ChatGPT example, the creator connects it to the intended Rot
project, describes the game in ordinary language, and gets a playable
first draft. The chosen agent interprets the brief and chooses
how to organize the game. Rot supplies discoverable operations, useful
defaults and feedback from the running game. Both the creator and agent
work on the ordinary scenes, assets and code that ship.

Use the user's **third-person, story-driven action game** as a design
exercise. They specified Norse mythology, Icelandic geography and grounded
materials with a sense of fantasy. They reserved the plot, scenes and set
pieces for a later conversation. The following draft and iteration are
agent proposals for testing the experience.

1. **Translate the brief into a small playable space.** Keep a short,
   creator-editable note in the project with the agreed direction,
   assumptions and open story decisions. Inspect the available assets and
   use the project's art and performance settings. Block out a basalt pass
   with moss, glacial light and one distant landmark. Identify placeholder
   art so the creator knows what they are judging in Game. Build a
   controllable character, a follow camera and one provisional action such
   as a dodge. Leave authored encounters and narrative beats for the
   creator. They should be able to pick up the controls at handoff.
2. **Leave a foundation another person can extend.** Keep movement and the
   provisional action in small project-owned behaviors, bind named inputs,
   expose tuning values in the Inspector, and reuse a player prefab between
   levels. Follow the project's conventions when extending an existing game.
   Let a future story scene use the player and signal game events without
   putting plot logic in the movement script. Preserve stable references
   when reorganizing files or hierarchy. Give the creator a short account
   of what runs, where to change it and which choices are provisional.
3. **Make the second request cheap.** Try “shorten the dodge and give me
   another area with the same player.” The creator first moves the landmark
   by hand. The agent reads that edit, tunes the exposed parameter, reuses
   the prefab and runs the changed behavior. The creator can play either
   area, tune it again without AI and see that their landmark stayed put.
   Use live reload or a Play restart for ordinary tuning. Let the agent
   capture the view, inspect a script error, repair it and rerun. Build
   when the creator needs a standalone playtest or the question concerns
   packaged content.

Try this from the named chat client with a fresh project and **only the MCP
connection**. Record which steps require a person, filesystem access or a
shell. Measure connection to first controllable frame, a warm tuning edit
to playable feedback, and the wait for a requested build. Compare like
workloads against the [existing performance budgets](PARITY-PLAN.md#5-performance-budgets).
Independently start, edit, play and build by hand with AI disconnected.
The trials establish how much setup and boilerplate Rot actually removes.
[MCP development priorities](#agent-access-through-mcp)

### Choosing work from creator friction

Moved from the parity plan on 2026-12-04, when the user kept that plan to
parity with Unity and Unreal.

For each breadth-first pass, look for where creators get stuck making a
first playable, finding the game's look and feel, adding content, or
shipping it. Within the current phase and among equally ready gaps, favor
the one that lets someone take the next step in the same project. For
example, if newcomers can open Basic 3D but cannot get a first interaction
working, address that obstacle. If creators have a good level but must
rebuild its pickups for every course, prioritize reuse. Use the manual and
assisted routes to locate the friction and the scorecard and budgets to
bound the work. A reproducible gameplay check is one way to earn trust
when reliability is the obstacle.
[Product positioning](#product-positioning)

### Agent access through MCP

Plan for a client that has Rot's MCP connection and no terminal or local
filesystem of its own. As each area comes up in the breadth-first queue,
follow a creator task through discovery, inspection, authoring, Play and
readback wherever they apply. This includes project and level setup,
code and reusable assets, input, physics and animation, terrain and
rendering, UI and audio, debugging, profiling and delivery. Reuse the
same editor services and native project formats. A shell shortcut can
help a coding agent today, but leaves a gap for a chat-only client.
For rapid iteration, return the IDs and revisions a follow-up needs, page
large reads, and group related scene edits into the same Undo step a
creator would expect by hand. Measure round trips and time spent waiting
on the editor before expanding the API.

| Route | Starting point on 2026-12-04 | Proposed next work |
| --- | --- | --- |
| Connect and start | The native stdio adapter discovers an open editor. In discovery mode, `project_connect` can launch an existing project or scene. | Trial the actual ChatGPT connection from a fresh session, including project selection, approval and reconnect. The local Linux New Project request is covered in the rollout below. A browser view of the editor is a separate, deferred pilot. [Connection guide](../crates/rot-mcp/README.md#connecting) · [Pairing decision](decisions/2026-11-15-browser-project-pairing.md) |
| Author the foundation | The catalog describes components and Lua. An agent can edit hierarchies, materials and prefabs, create and attach a plain Lua starter for review, and create, inspect or replace a Visual Script on Linux. A real Claude Code client made a cube turn on a held button in new Basic 3D using MCP. | Prove that references survive refactoring and exercise them in a growing project across levels. [Lua review](guide/ai.md#review-a-lua-change) · [Script tools](../crates/rot-mcp/src/visual_script_tools.rs) |
| Iterate in Play | MCP can reset, play, pause, step with named input, inspect committed state, use the Lua debugger and request a Game capture. | Exercise a tuning edit and a recoverable script error. Expose any missing diagnostic or profiling measurement through the shared service. Time the warm loop and count handoffs. [Runtime tools](../crates/rot-mcp/src/runtime_tools.rs) |
| Hand over a build | The editor and CLI start builds. An approved app can read the saved build order, request a build for creator review, and inspect progress and destination. | Check readiness and warnings with real clients. Verify relocated gameplay on physical target platforms. [Build tools](../crates/rot-mcp/src/export_tools.rs) · [CLI builder](../crates/rot-editor/src/cli_build.rs) |

Use the [fantasy-game exercise](#from-a-creative-brief-to-a-playable-foundation)
to find the next missing operation. The agent should be able to resume
after a human edit from current project state, and the creator can take
over at any point in the conventional editor.

### AI authoring rollout

On 2026-12-04 the creator asked Sol to orchestrate this work continuously.
On 2026-12-13 the creator set the stopping point at technical verification
of the [two authoring journeys](#what-to-try-with-creators) in both workflows.
Human walkthroughs and broader polish remain separate.

| Stage | Creator outcome and exit check |
| --- | --- |
| Reliable iteration | Connect, edit, see the result, hand an object back and stop. Try Cart Course in the Linux dock and with real external clients, including a separate ChatGPT first-run trial. |
| First playable | From an approved Basic 3D project, use MCP to make a playable traversal and tune it after a manual Inspector change. Use the Norse/Icelandic brief for a distinct scene and provisional behavior. |
| Grow one project | Reuse the player across two scenes. Review a source diff, reject a conflict, reopen, and prove another developer can continue from the latest project state. |
| Debug and release | Reproduce a named Play Check failure, repair and replay it, then request and verify a relocated standalone build. Use Rot Yard and Canopy Crossing. |
| Broader polish | Widen based on repeated creator friction. Qualify physical platforms and provider integrations and expand proven guidance through the existing feature docs. |

In the Linux Cart Course trial, a fresh external Claude Code session
found the open project, received native approval, and shortened the
follow camera arm from 4.5 to 3.75 while keeping its 55° field of view.
The creator started and paused the course, and the app captured Game at
committed tick 126. Native Undo restored the original arm. After the
creator saved a 4.0-unit Inspector edit, the app read it, disconnected,
received fresh approval and read it again in the same editor. Both grants
were one-time. The separate ChatGPT first-run and physical input remain
open.

The Linux debug and release trials reproduced Rot Yard's gate failure,
reviewed its Lua repair and replayed the original 120 inputs in the
relocated build. A docked app requested the Canopy Crossing build, the
creator chose the output, and a fresh turn identified the exact receipt.
The relocated Canopy build completed its 268-input course replay. The
editor trials used app-scoped input and the replays ran headlessly.
[Play Check trial](https://github.com/akilfernando/Rot-Engine/pull/101) ·
[Build request trial](https://github.com/akilfernando/Rot-Engine/pull/102)

In a disposable Linux copy of Basalt Pass, a misspelled Lua method stopped
the first fixed step and left tick 0 committed. Given the symptom, docked
Codex found Wayfarer and the failing line in `Assets/Walk.lua` with one
one-time approval. The creator reviewed and applied the one-line repair.
The same Grounded Dodge check passed both assertions at tick 13 in the
editor with AI disabled and from the command line. The saved scene and
check matched the originals.

In the Linux first-playable trial, docked Codex turned a fresh Basic 3D
project into a provisional basalt pass with a walkable player and a
follow camera. The creator reviewed a Lua diff for a single-press dodge.
Committed inputs verified walking, the dodge, and its collision with a
blocker. The creator set the dodge distance to 0.35 in the Inspector, then
a fresh turn read that value and shortened it to 0.25. Both saved versions
passed the same 13-frame named Play Check in the editor with AI connections
disabled and from the command line. The trial used app-scoped editor input
and deterministic replay.

A later Basalt Pass trial carried the same authored project through
Glacier Terrace and a Linux release. The creator moved the standing stone.
Docked Codex preserved that edit and reused Wayfarer as a linked prefab
with its 0.25-unit dodge. A Lua reference reply exceeded the adapter's
frame limit during crossing authoring. The paged reference kept the
connection open and the fresh turn staged a Lua change for review.

Both the editor and the relocated release crossed on input 29. Neutral
input stayed in the pass, and 18 inputs moved Wayfarer 0.90 units in
the terrace. With AI disabled, app-scoped keyboard input crossed the
threshold and moved Wayfarer in the terrace. The original Grounded
Dodge assertions still passed at tick 13 after an identity refresh.
File → Build reproduced the scene order and crossing with AI disabled.
[Basalt Pass release trial](https://github.com/akilfernando/Rot-Engine/pull/164)

In a read-only lookup for **Scenes and time scale**, stock Codex and
Sonnet both gave the exact Glacier Terrace load call and correctly
explained its deferred commit. Each went from two Lua reference calls
and 40,314 reply bytes to one named call and 17,001 bytes. Codex
repeated the result after the parity merge. Sonnet reached its account
limit before the repeat lookup. The named reply matched its numeric
page, and the updated base and candidate advertised identical tools
at 14,932 bytes including the newline.
[Named Lua reference pages](https://github.com/akilfernando/Rot-Engine/pull/187)

In the Linux Two Rooms trial, docked Codex listed both rooms and
requested Atrium. The creator chose **Open Requested Scene** in AI
Connection. A new approved turn found the second room's player. A live
external adapter lost its old document connection and required fresh
approval. Cancel preserved unsaved work, and a target changed after
review was refused. [Saved scene handoff](https://github.com/akilfernando/Rot-Engine/pull/106)


In a disposable Button Counter project, a once-approved Windows adapter
asked to open `tally.scene.json`. Dismiss, origin disconnect, dirty
Cancel and replacement of the target with the same bytes kept Counter
open. A new request opened Tally. The old binding lost access and the
adapter read Tally after fresh Allow Once. Both scene files kept their
original bytes. Hosted Windows used SwiftShader and app-scoped input.
The Windows picker and file identity tests and two isolated Linux
window sizes passed. [Windows saved-scene handoff](https://github.com/akilfernando/Rot-Engine/pull/193)


The stock Windows adapter now has a hosted test for an editor-owned
turn. The named-pipe fixture required one-time approval and refused a
wrong token. Stop rejected a queued edit and a separately approved
adapter still read Counter. The stock process refused discovery and
rejected the retired binding before connecting to the replacement. It
read Tally after fresh approval with the new binding. This exercises the
connection layer. The native Windows pane and provider worker are still
open. [Windows turn binding](https://github.com/akilfernando/Rot-Engine/pull/194)


The hosted Windows worker sent the exact prompt and streamed replies
through native pipes. It refused an oversized event, stopped with input
blocked and retired a descendant holding stdout after clean leader
exit in eight repetitions. Terminating the private supervisor after
assignment retired both job members and left a separate process live.
The test used a disposable fixture provider. Connection to the Windows
Agent pane is the next step. [Windows provider worker](https://github.com/akilfernando/Rot-Engine/pull/195)


Hosted Windows opened Agent from Window in Button Counter. Enter sent
the prompt with Marker selected. The fixture provider used the stock
adapter after Allow Once and moved Marker 0.25 units. Native Undo
restored it. Stop withdrew an unapproved request and a new turn moved
Marker 0.5 units after fresh approval. All authored files kept their
original bytes. The compact and maximized captures show the reply and
the stopped request. This was an app-scoped SwiftShader trial with a
private provider fixture. A signed-in Windows Codex turn remains open.
[Windows Agent pane](https://github.com/akilfernando/Rot-Engine/pull/196)

In hosted Windows Button Counter, the Agent turn moved Marker and returned
a Game PNG through the stock adapter. The compact and maximized previews
matched that image. Escape returned focus to the thumbnail, and Enter
reopened it. A separate approved app's capture stayed out of the reply.
Undo and Stop passed, and the sample files matched the originals. Windows
used SwiftShader and a private provider fixture. A signed-in Linux Codex
CLI turn also returned Game after one approval and left Play stopped.
Both hosted gates passed after the Windows retry. The first Windows
attempt completed its tests and timed out while saving the build cache.
[Windows Game reply](https://github.com/akilfernando/Rot-Engine/pull/197) ·
[Windows screenshots](https://github.com/akilfernando/Rot-Engine/actions/runs/48757912461/artifacts/16514610142)

The hosted Windows editor opened Counter using a filename case variant and
returned through the on-disk entry. Counter got its draft, reply and Game
image back. Tally kept its own draft. Leaving during a Tally turn retired
its provider, and returning to Tally showed only the stopped request.
A fresh Counter turn asked for approval. A changed saved revision opened
with a fresh chat, and the sample files matched the originals at the end.
Windows used SwiftShader and a private provider fixture. A signed-in Linux
Codex turn correctly recalled Counter's label after the round trip and a
fresh approval. Both hosted checks passed after the Windows time limit
increased to accommodate cold builds and cache publication.
[Windows scene conversations](https://github.com/akilfernando/Rot-Engine/pull/198) ·
[Windows screenshots](https://github.com/akilfernando/Rot-Engine/actions/runs/48777406719/artifacts/16521527523)

In hosted Windows Tally, a docked Agent turn received Allow Once and
proposed a sibling scene. The editor refused a stale revision and kept
the proposal pending until review. Cancel and an occupied filename left
both originals intact. Choosing Landing and pressing Enter created the
scene with its camera and sun. The old connection retired, and a fresh
approved turn read Landing's saved scene ID. Windows used SwiftShader
and a private provider fixture with the stock adapter. Signed-in Linux
Codex found the proposal command from a plain request and the creator
cancelled its review. Both hosted checks passed. The advertised MCP
catalog stayed at 34 tools and 14,932 bytes including the newline.
[Windows scene creation](https://github.com/akilfernando/Rot-Engine/pull/199) ·
[Windows screenshots](https://github.com/akilfernando/Rot-Engine/actions/runs/48785202614/artifacts/16525781237)

The hosted Windows editor blocked Build readiness while Counter had an
unsaved edit. Undo restored readiness. An approved Agent request stayed
passive until creator review, and Cancel published no output. A second
request published the folder the creator chose. An independent approved
app read its exact receipt. The relocated Windows executable opened
Counter and ran two headless ticks. Both hosted checks passed with the
stock adapter, a private provider fixture and SwiftShader in the editor.
The first Windows check stopped at a string comparison between two
spellings of the same path. The final check compared directory identity.
Signed-in Linux Codex also presented a Build request for review.
[Windows Build review](https://github.com/akilfernando/Rot-Engine/pull/200) ·
[Windows screenshots](https://github.com/akilfernando/Rot-Engine/actions/runs/48799989855/artifacts/16533006956)

The hosted Windows editor paused Button Counter on its Marker fault.
**Draft in Agent** kept the draft editable and attached the exact source
path, asset ID, accepted digest, line and bounded message. The creator
could remove the attachment without losing the draft. Send started the
provider, and the stock adapter read the diagnostic after Allow Once.
An edited source blocked another send and showed the reason beside
Remove Lua Fault. Opening Tally retired the attachment. The seeded
files matched after shutdown. Windows used SwiftShader and a private
provider fixture. Both hosted checks and 64 local Vulkan probes passed.

In isolated Linux Button Counter, signed-in Codex inspected the exact
source and staged a one-character repair when asked to use AI Connection
review. Apply restored the original Lua bytes. On the first attempt,
Codex reported a pending review after posting a diff in chat. AI Connection
had received no proposal.
[Windows Console handoff](https://github.com/akilfernando/Rot-Engine/pull/201) ·
[Windows screenshots](https://github.com/akilfernando/Rot-Engine/actions/runs/48819885744/artifacts/16543344520)

Hosted Windows took the Marker fault from Console into Agent and
staged an exact Lua repair. The stock adapter refused a no-diff,
invalid and stale proposal. Discard preserved the seeded source.
Apply published the one-character correction, and an independent
approved app read the matching imported digest. Play advanced without
the fault and every other seeded file matched after shutdown. The
Windows tests also checked source and registration changes, a
replacement junction, and a paged read after a source move. Windows
used SwiftShader and a private provider fixture. Both hosted checks
passed. Signed-in Linux Codex staged the repair from the same plain
request that had previously returned only a chat diff.
[Windows Lua review](https://github.com/akilfernando/Rot-Engine/pull/202) ·
[Windows screenshots](https://github.com/akilfernando/Rot-Engine/actions/runs/48828870040/artifacts/16550042520)

Hosted Windows created a plain Lua starter in Button Counter after
Allow Once. An approved app read the matching ID and digest and
attached the starter to Ground. Play advanced from the edited scene.
Native Undo removed the component and kept the starter. Every seeded
file retained its bytes. Windows also exercised both templates, a
pinned destination, late file and sidecar collisions, and rollback of
the worker's own output. Publication uses a narrow Windows file-handle
wrapper in rot-support. Both hosted checks passed with the stock
adapter, a private provider fixture and SwiftShader. Signed-in Linux
Codex created and attached the same kind of starter from a plain prompt.
[Windows Lua starter](https://github.com/akilfernando/Rot-Engine/pull/203) ·
[Windows screenshots](https://github.com/akilfernando/Rot-Engine/actions/runs/48839856478/artifacts/16555004302)

Hosted Windows used Allow Once to create GroundSpin in Button Counter,
read its exact authored graph and attach it to Ground. The worker
confirmed the graph digest and accepted compiled Lua. The Play capture
shows 41.25 degrees of Y rotation at tick 55. Native Undo removed the
attachment and kept the new graph and its sidecar. All original bytes
matched. Both hosted checks passed with SwiftShader, the stock adapter
and a private provider fixture. Signed-in Linux Codex also created
and attached a graph from a plain request.
[Windows Visual Script starter](https://github.com/akilfernando/Rot-Engine/pull/204) ·
[Windows screenshots](https://github.com/akilfernando/Rot-Engine/actions/runs/48848981541/artifacts/16560287387)

Hosted Windows attached AgentProbe.lua from Assets while Inspector
still showed AgentProbes.lua. Remove kept the draft. Send requested
Allow Once, and the stock adapter read the exact registered ID, path,
kind and accepted hash. A removed source refused Send before another
provider launch. Tally started without Counter's draft or attachment,
and all seeded files matched. The Windows tests also covered changes
before Assets refreshed and a duplicate sidecar ID with last-good data.
Both hosted checks passed with SwiftShader and a private provider
fixture. Signed-in Linux Codex read the same exact attachment after one
approval without editing.
[Windows asset attachment](https://github.com/akilfernando/Rot-Engine/pull/205) ·
[Windows screenshots](https://github.com/akilfernando/Rot-Engine/actions/runs/48860916472/artifacts/16564831904)

Hosted Windows started a fresh Agent conversation in the Riverside
prefab draft. The approval card named that draft. After Allow Once,
the stock adapter read its exact registration and moved the roof 0.5
units along X. Native Undo restored it. Back to Scene restored the
Counter reply, unsent request and Marker.lua attachment. Entering
Prefab Mode retired an outstanding Counter approval, and leaving
retired a running prefab turn. The independent app stayed connected
in the focused test. Every seeded authored file matched. Both hosted
gates passed with SwiftShader and a private provider fixture.
Signed-in Linux Codex also read the active prefab after Allow Once.
[Windows Prefab Mode](https://github.com/akilfernando/Rot-Engine/pull/206) ·
[Windows screenshots](https://github.com/akilfernando/Rot-Engine/actions/runs/48872851385/artifacts/16568669959)

A stock Windows adapter opened the native New Project form. A second
adapter received Busy. Cancel left the destination empty, and a new
request created Windows Garden with Basic 3D in the creator's chosen
folder. The receipt matched the saved scene and live editor PID. After
fresh Allow Once, the requesting adapter read the four starter objects.
The saved scene bytes matched after readback. Hosted Windows also
checked disabled AI connections and an invalid sibling editor using
the stock adapter and SwiftShader. In an isolated Linux editor, the
same request reused one idle Hub and returned Cancel.
[Windows New Project](https://github.com/akilfernando/Rot-Engine/pull/207) ·
[Windows screenshots](https://github.com/akilfernando/Rot-Engine/actions/runs/48887937359/artifacts/16578716399)

Hosted Windows saved an Agent conversation in Counter and reopened it
in a new editor. The reply and unsent prompt returned, and the
Marker.lua attachment stayed local to the first visit. Tally opened
empty. Counter's follow-up read required fresh Allow Once. Forget
kept the current text visible, and a third editor opened Counter
without that text. Authored files matched. Focused tests refused stale Save
and Forget after a scene switch and rejected storage inside the
project. Windows used SwiftShader, the
stock adapter and a private provider fixture. The same restart test
passed on an isolated Linux display.
[Windows conversation save](https://github.com/akilfernando/Rot-Engine/pull/208) ·
[Windows screenshots](https://github.com/akilfernando/Rot-Engine/actions/runs/48902667091/artifacts/16586073129)

A saved Inspector edit in Rot Yard made Sliding Gate Travel stale.
On Linux and Windows, Dismiss and explicit disconnect preserved the
saved case. A final proposal survived ordinary adapter closure and
stayed available for creator confirmation. Only the saved identity
changed. Replay passed all 120 frames and both original assertions.
The authored scene bytes matched after the refresh and replay.
Windows ran with SwiftShader and the stock adapter. Signed-in Codex
in the Linux Agent dock also found the request from a plain prompt
and left the review available after finishing its turn.
[Reviewed Play Check refresh](https://github.com/akilfernando/Rot-Engine/pull/209) ·
[Windows screenshots](https://github.com/akilfernando/Rot-Engine/actions/runs/48910241740/artifacts/16589254094)

The adapter offers project discovery to external connections that can
choose an editor. Both bound modes advertise 31 tools in 14,379 bytes.
External discovery still measures 34 tools in 14,932 bytes including
the newline. Signed-in docked Codex used the same Rot Yard prompt for
both trials. It made one external project lookup in 12 calls on the
earlier build and went to the bound document in 10 calls on the
revised build. The creator confirmed the refresh after the turn, and
Sliding Gate Travel passed. Both hosted checks passed.
[Bound session discovery](https://github.com/akilfernando/Rot-Engine/pull/210) ·
[Hosted CI](https://github.com/akilfernando/Rot-Engine/actions/runs/48922678441)

In the hosted Windows Agent dock, the creator attached Agent Copper
while Agent Copper Patina stayed selected in Inspector. The creator
removed and reattached it without losing the draft. After Allow Once,
the stock adapter read the exact registered source and roughness
from the scratch project. Editing the source blocked a second launch
and kept the draft. All authored files matched after the editor closed.
Windows used SwiftShader and a private provider fixture. Signed-in
Linux Codex read Worn Red and its parent in one typed MCP call after
Allow Once. Both hosted checks passed. The attachment fixture's
runner scratch state displayed the saved-conversation warning seen
in the earlier import smoke. The dedicated Windows save and reopen
check passed with private state.
[Windows material attachment](https://github.com/akilfernando/Rot-Engine/pull/211) ·
[Windows screenshots](https://github.com/akilfernando/Rot-Engine/actions/runs/48929843549/artifacts/16599282620)

In the hosted Windows editor, the creator attached Blue Stall while
Market Stall stayed selected in Inspector. After Allow Once, the stock
adapter found the exact prefab ID, source and digest, and identified
Market Stall as the direct base. Changing the attached source blocked
a second provider launch and kept the draft. The authored files
matched after shutdown. The conversation controls opened with the
smoke's private editor state. Windows used SwiftShader and a private
provider fixture. Signed-in Linux Codex read Blue Stall and its base
by exact ID after Allow Once. Both hosted checks passed.
[Windows prefab attachment](https://github.com/akilfernando/Rot-Engine/pull/212) ·
[Windows screenshots](https://github.com/akilfernando/Rot-Engine/actions/runs/48935597084/artifacts/16602606310)

A signed-in Linux Codex turn read Blue Stall and its direct base
after Allow Once. The open pane showed the reply and returned to the
composer. External app arrival and departure still displayed the
editor toasts. The native Windows Agent checks exercised a streamed
reply, Stop and a fresh approval. Docked attachment and turn status
stayed in Agent. Both hosted checks passed.
[Docked turn feedback](https://github.com/akilfernando/Rot-Engine/pull/213) ·
[Windows screenshots](https://github.com/akilfernando/Rot-Engine/actions/runs/48941975368/artifacts/16603829134)

In the hosted Windows editor, Spin stayed selected while Open was
attached, removed and attached again in Agent. After Allow Once, the
stock adapter read Open by exact clip ID and returned its source,
digest, two keys and the opened event at one second. A source edit
kept the draft and blocked a second provider launch. The authored
files matched after shutdown. Windows used SwiftShader and a
private provider fixture. Signed-in Linux Codex read the attached
clip in one MCP call after Allow Once. Both hosted checks passed.
[Windows Animation Clip attachment](https://github.com/akilfernando/Rot-Engine/pull/214) ·
[Windows screenshots](https://github.com/akilfernando/Rot-Engine/actions/runs/48947235063/artifacts/16607228543)

In Button Counter, Agent kept a Lua proposal available after the
provider finished and opened its diff directly from the dock.
Discard preserved the source. A fresh approved proposal applied
the exact Marker correction, displayed the import result in Agent
and passed repaired Play. External Visual Script proposals still
opened through AI Connection. Both hosted checks passed. Signed-in
Linux Codex staged the same correction and creator Apply restored
the original script from the dock. A second signed-in turn staged
and applied a one-line Visual Script change from Agent, moving the
door threshold from three button presses to four.
[Docked source review](https://github.com/akilfernando/Rot-Engine/pull/215) ·
[Windows screenshots](https://github.com/akilfernando/Rot-Engine/actions/runs/48954590226/artifacts/16610272164)

In Rot Yard, a saved camera rename made Sliding Gate Travel stale.
Agent offered **Review Play Check Refresh** after the provider finished.
The compact dock kept the composer available. Close and Escape kept the
request pending. Dismiss preserved the saved case. Fresh confirmation
changed only the identity, then both assertions passed at tick 120.
The external request still used AI Connection. Isolated Linux and hosted
Windows exercised both routes. Signed-in Linux Codex prepared the same
review from a plain request and the creator confirmed through Agent.
[Docked Play Check review](https://github.com/akilfernando/Rot-Engine/pull/216) ·
[Windows screenshots](https://github.com/akilfernando/Rot-Engine/actions/runs/48961213347/artifacts/16614679718)

In Button Counter, a completed Agent turn left **Review Build Request**
available in the compact dock. Keyboard activation opened the ordinary
Build dialog. Cancel left no output. A fresh request published to the
creator's chosen folder and the relocated player ran two ticks. The
authored files matched. External review and dismissal stayed in AI
Connection. Signed-in Linux Codex also prepared a build and read its
exact publication receipt. Linux used software Vulkan after the local
NVIDIA driver and library versions diverged. Hosted Windows used
SwiftShader and the stock adapter.
[Docked Build review](https://github.com/akilfernando/Rot-Engine/pull/217) ·
[Windows screenshots](https://github.com/akilfernando/Rot-Engine/actions/runs/48978142166/artifacts/16619108741)

In Tally, Agent offered **Review New Scene Request** after its turn.
Keyboard review opened the prefilled New Scene form from the compact
dock. Cancel and an occupied filename preserved both originals.
Entering Landing saved and opened that sibling, with fresh approval
for an Agent turn in Landing. The external offer was dismissed in AI
Connection. A stale docked proposal explains its withdrawal in the
originating document. Signed-in Linux Codex prepared a proposal from
a plain request and read Landing's exact saved scene ID after creation.
Linux and hosted Windows passed native verification with software Vulkan.
[Docked New Scene review](https://github.com/akilfernando/Rot-Engine/pull/218) ·
[Windows screenshots](https://github.com/akilfernando/Rot-Engine/actions/runs/48982957859/artifacts/16621964131)

A fresh docked turn proposed a third room in Two Rooms. The creator
renamed it Landing in New Scene and confirmed creation. The editor kept
the existing rooms and their shared assets, and Landing inherited the
movement actions. A new approved turn read the saved room in the same
editor. [New scene handoff](https://github.com/akilfernando/Rot-Engine/pull/107)

In a separate Two Rooms copy, the creator listed both rooms in Build and
made an empty Lua asset. Docked Codex placed a marked crossing and
proposed the script that loads Atrium. The creator reviewed it, applied
it and saved the room. The editor and relocated Linux game stayed in
the first room with neutral input and switched to Atrium on the 21st
forward step. The creator could also cross after reopening with AI
connections disabled, using app-scoped keyboard input on an isolated
display. Stop returned to the editing room. Adding a script to the first
room invalidated the saved checks in both rooms. Refreshing both checks
updated their resource identities and preserved their inputs and
expectations.

A later docked run started from Two Rooms with no door asset. Codex
created the native plain Lua starter, attached it to a sensor and left
the new behavior for review. After creator Apply and Save, the same
forward input entered Atrium in the editor and the relocated build.
The creator still chose the scenes in Build. [Plain Lua starter](https://github.com/akilfernando/Rot-Engine/pull/111)

A further Two Rooms trial asked docked Codex to check whether Landing
was in Scenes in Build. Codex reported the missing entry. The creator
added Landing in position 2, and a fresh turn read all three saved
positions. The builds before and after matched both reports. The
earlier listing could no longer be used to browse the next page or
request a scene open. [Build scene listing](https://github.com/akilfernando/Rot-Engine/pull/112)

A Two Rooms replay showed why each saved Play Check was out of date.
The starting room had scene and resource changes. Atrium had only
resource changes. Docked Codex quoted the starting room’s diagnostic.
After the creator refreshed that saved identity, the original case
passed both assertions at tick 4 in the editor and from the terminal.
[Play Check readiness](https://github.com/akilfernando/Rot-Engine/pull/114)

In a Linux Canopy Crossing trial, the creator recorded and paused the
editor Profiler and selected two frames. An approved MCP read matched the
available values for both visible frames. End returned to follow the
newest completed frame. Codex reported the selected ID and CPU Work from
the frozen chart after Allow Once. File bytes, Undo, recording and the
selection stayed unchanged. The isolated display verified agreement with
the chart for those recorded frames.
[Selected Profiler frame](https://github.com/akilfernando/Rot-Engine/pull/176)

A cold tool discovery trial sent 12 plain requests to each client. Codex
CLI 0.173.0 used the intended hidden command on all ten hidden-command
requests in each run. Claude Code 2.1.335 used it on seven baseline
requests and all ten with the added discovery hints. Three cold French
translation attempts per adapter produced zero baseline edits and three
verified edits with the hints. The full advertised response is 14,997
bytes under the 15,000-byte cap. That trial left follow-ups for direct
animation command advertising, operation-specific component fields and tile
arguments. [Tool discovery trial and counts](https://github.com/akilfernando/Rot-Engine/pull/115)

Fresh Codex and Claude Code turns found Lantern's four uses and the
Game camera through a focused `rot_tools list` query. Across those four
requests, discovery replies fell from 126,366 to 6,282 bytes. The same
clients created a direct Prefab Variant on both adapters after retrying
arguments. The six requests completed on both adapters. The candidate
made 38 calls with seven refusals, compared with 33 calls and five
refusals before. The unfiltered catalog was identical, and 34 advertised
tools fit in 14,439 bytes after the gamepad schema landed. With AI disabled, the editor showed the same
uses and camera and created a linked variant.
[Command search trial](https://github.com/akilfernando/Rot-Engine/pull/162)

In a fresh Nested Prefabs trial, Codex and Claude Code both tried the
variant selector. The baseline refused it and returned 5,720 bytes on
the subsequent full Describe. Each candidate received 1,942 bytes on the
first Describe. Both cold candidate turns stopped while approval was
pending. After a follow-up and native Allow Once, each wrote a valid
Evening Lantern variant on its first direct call. The original scene and
asset files were byte-identical. The native Assets menu also made the
linked variant with AI connections disabled.
[Focused Prefab Variant inputs](https://github.com/akilfernando/Rot-Engine/pull/174)

Following the variant edit, Claude Code received Allow Once and read
Evening Lantern by its returned asset ID. One exact lookup returned its
registered path, the raw hash of its saved prefab file and Lantern as
its direct base. The regular Lantern read had a null base. Scene and
asset files were byte-identical, and native Undo History stayed empty.
[Exact saved prefab readback](https://github.com/akilfernando/Rot-Engine/pull/175)

Consider protocol pagination if host evidence shows that it reduces the
catalog presented to the model.
[MCP tools specification](https://modelcontextprotocol.io/specification/2025-11-25/server/tools)

Canopy's shared progression module was inspected and proposed for review
by its project asset ID. In Two Rooms, docked Codex proposed one setting
change in the module used by both rooms. After creator Apply, both rooms
reopened and replayed the new value at tick 1 in the editor and relocated
Linux build. A later conflict preserved a manual source edit, and a new
connection read the accepted source by the same asset ID.
[Reviewed shared Lua modules](https://github.com/akilfernando/Rot-Engine/pull/116)

In Button Counter, docked Codex proposed opening the door on the fourth
press. The creator reviewed the one-value diff and applied it in Rot.
The graph kept its asset ID and sidecar. A fresh approved app read back
the accepted source. Invalid and discarded proposals kept the saved file
unchanged. In editor replay and the relocated Linux Development Build,
the door stayed shut after three presses and rose 2.5 units after four.
The app-scoped trial left the original sample unchanged.
[Reviewed Visual Script edits](https://github.com/akilfernando/Rot-Engine/pull/127)

In a disposable Button Counter project, an approved Windows adapter
changed the graph threshold from three presses to four. The editor
reimported the exact bytes under the original asset ID and opened the
graph. Retrying with the old digest preserved the accepted change.
The sidecar and scene files kept their original bytes. Focused Windows
tests also covered an edit after staging, changed registration, a
reparse parent and cancellation. The app-scoped smoke used SwiftShader
on hosted Windows and ran separately on Linux.
[Guarded Windows graph replacement](https://github.com/akilfernando/Rot-Engine/pull/189)

In Windows AI Connection, a once-approved adapter offered Button
Counter's exact three-to-four press diff. Discard and confirmed
disconnect preserved the graph. A newer manual wording edit survived
the stale Apply. With fresh approval, the creator applied the new
threshold and Rot imported it under the same asset ID. In stepped
Play the door stayed shut after three presses and rose 2.5 units
after four. The scene and sidecar stayed byte-identical. The hosted
SwiftShader smoke and separate Linux trial used app-scoped input.
[Reviewed Windows Visual Script edits](https://github.com/akilfernando/Rot-Engine/pull/190)

In a fresh Basic 3D project, docked Codex created and attached Space Step,
bound Space to Step Right and saved the scene. Its attempt to test the key
through Rot returned an input refusal. A separate editor trial opened the
editable graph and passed a saved Play Check. In Linux replays the cube's
X position was 0, 2 and 4 after zero, one and two presses, including a long
hold. The relocated Development Build agreed with the editor.

With the Play input guide, docked Codex read the current guards and
committed the press, hold, release and next press on four consecutive
ticks. It read back X 2, 2, 2 and 4 and stopped Play. The same request
on the previous adapter returned 11 malformed-input refusals and one
wrong-route refusal before the client completed the test. The Linux
editor and relocated game replayed the new graph, and an invalid Step
left the committed tick unchanged.
[Verify a game action in Play](https://github.com/akilfernando/Rot-Engine/pull/128)

In Harbor Bell, stock docked Codex inferred SFX reverb from Walker's
position and the authored zone. The same request read the committed mix
target directly with the new tool, using 20 calls instead of 47. Silent
Steps returned 0.70 inside, 0.35 in the blend and 0.00 beyond the zone.
Music stayed at 0.00. Codex stopped Play, the old run was refused, and
the Linux trials preserved the scene and assets.
[Read the Play mix](https://github.com/akilfernando/Rot-Engine/pull/135)

With an unsaved edit in Two Rooms, docked Codex read the Save
requirement from Build inspection. After creator Save, a new turn saw
availability and submitted a request for review. The creator chose the
destination. The completed build contained both selected rooms, and
a fresh turn read the exact warning for the omitted Landing scene.
[Build request readiness](https://github.com/akilfernando/Rot-Engine/pull/117)

In Canopy Crossing, moving the HUD texture and player script with their
sidecars preserved both IDs and accepted hashes. Docked Codex found
the HUD texture’s current path and Ready status by exact ID. Its
metadata lookup took one call and 413 result bytes. Reading the same
row through the stock catalog took two calls and 29,107 bytes. The
second course still used both assets, and the original first-course
Play Check passed at tick 268. All four scene files stayed unchanged.
[Exact asset lookup](https://github.com/akilfernando/Rot-Engine/pull/119)

The next Two Rooms trial captured Atrium as the expected destination in
Play Checks. Run Saved Check, Run All, the terminal and approved docked
Codex reported the crossing on input frame 21. Neutral input stayed in the
starting room. Changing only the saved Atrium scene made the check out of
date. The editor test used app-scoped input on Linux. This slice covers
one listed room load with matching input maps.
[Saved room check](https://github.com/akilfernando/Rot-Engine/pull/120)

In Canopy Crossing, inactive and visible Game showed the same three
hearts and coin count at the same paused tick. Docked Codex read those
values from the image while Scene stayed active. A separate Linux trial
confirmed the project font and legacy HUD text. Refreshing the project
fonts retired the old capture. The native trials used app-scoped input.
[Game capture with Canvas and HUD](https://github.com/akilfernando/Rot-Engine/pull/121)

The Canopy Crossing title menu was captured in a disposable copy with
its only camera removed. The stopped and paused captures matched the
native Game layout. Changing pane, aspect or size retired the old
capture. A Lua-positioned marker stayed in the same relative place
in the bounded image. Docked Codex read Canopy Crossing, Play,
Options and Quit while Scene stayed active. The source project remained
unchanged. Linux was checked with app-scoped input.
[Capture a Canvas-only Game menu](https://github.com/akilfernando/Rot-Engine/pull/126)

In Rot Yard, ordinary Play recorded 229 input frames across pause and
resume. Use Recording replaced only the draft's frames. The saved check
changed after Save Check. The editor, terminal and freshly approved
docked Codex replayed the saved case to the same gate position at tick
229. An external save to the scene blocked Use Recording, and replacing
the draft left its original frames intact. The Linux trial used
app-scoped input in a private display for ordinary Play. Recording covers
one scene and the current Play Check input format.
[Record Play input](https://github.com/akilfernando/Rot-Engine/pull/122)

An external Codex trial on Linux started without an open project and
opened Rot’s New Project form. The creator chose Basic 3D and the name
and folder. After a fresh Allow Once in the resulting scene, Codex read
its four starter objects. The native trial matched discovery after an
alternate folder spelling. Cancelling kept its result after another
project opened in the same Hub, and disabled AI connections opened no
window. Existing Codex setups can pass the desktop session through
Connect an AI App.
[Start a project from an external app](https://github.com/akilfernando/Rot-Engine/pull/123)

Two independent local apps raced to open New Project in a private Linux
session. One form opened. The second app could retry after it closed,
and Codex told the creator to use or cancel a form already open. The
form remained usable after its requesting app exited. The app that
requested the successful creation received the exact scene and needed
fresh approval to inspect it.
[One AI-requested New Project form](https://github.com/akilfernando/Rot-Engine/pull/137)

With an idle Linux Hub open, an external Codex request opened New Project
in the same window. The creator made Frost Garden after that turn ended.
A fresh Codex turn found the exact scene in the original editor process
and read it after Allow Once. The Basic 3D scene matched an untouched
fixture. In separate stdio trials the second app received Busy, a manual
draft kept its own creation result, and disabling AI before confirmation
prevented the requested project from being written.
[Reuse an idle Project Hub](https://github.com/akilfernando/Rot-Engine/pull/173)

In Rot Yard, docked Codex requested a build and the creator chose
Development Build and the destination. The relocated player's
`--play-check` reported the saved gate position at tick 120, matching
the editor. An intentionally wrong assertion failed at tick 120. A
valid replacement for the packaged sound made the check stale before
replay. Stale authored cases were omitted with a Build warning. The
Linux trial used app-scoped input and moved the source project away
before running the build. This slice checks the saved startup scene.
[Check a relocated Development Build](https://github.com/akilfernando/Rot-Engine/pull/124)

The shared guide index lists Walk Controller, third-person framing and
Harbor Bell in Help and `rot_tools`. With no project open, a fresh Codex
turn read the index and the two relevant details in three calls and
18,706 response bytes. The same movement and camera request on the previous
adapter took four calls and 43,311 bytes, including a refused scene read.
Both turns answered the request. Cart Course verified the compact Linux
guide view, keyboard use and unchanged sample files with AI disabled.
[Shared authoring guides](https://github.com/akilfernando/Rot-Engine/pull/131)

The component edit catalog can describe one operation at a time. A
read-only Claude Code turn read `set_script_text` in one 2,442-byte
reply. The final docked Graphics Settings edit used the full description,
saved only the Low button's existing text setting and left its label
intact. Native Undo restored Low. In a private Play session, clicking
Low applied Medium. A guarded Waypoints edit kept an empty reference
slot in order and Undo restored the four original entries. The same
34 advertised tools took 14,168 bytes, down from 14,997.
[Component edit guidance](https://github.com/akilfernando/Rot-Engine/pull/132)

A plain Waypoints request reordered only the Walker’s existing stops.
Exact Script inspection gave Codex the edit operation and reference kind.
The paired Linux turn used 11 calls and 135,579 response bytes, down from
13 calls and 193,189 bytes. It made one broad schema request and received
no refusal. Native Undo restored the original order. Manual Inspector
moves recreated the saved scene byte for byte. The Lua file and other
authored files stayed unchanged.
[Lua list edit guidance](https://github.com/akilfernando/Rot-Engine/pull/138)

The Waypoints Inspector displayed all four post names at 405 px after
the list label column was narrowed. At 297 px, the same rows showed
short prefixes. Hover and accessible labels exposed the full long name
and missing ID. Picker keyboard focus, exact reveal, reorder and Undo
worked at both sizes in the Linux editor.
[Readable reference lists](https://github.com/akilfernando/Rot-Engine/pull/139)

In Graphics Settings, native Undo of an app’s Player edit was followed
by an independent edit to the saved title and version. Native and MCP
Redo kept both values and the pending history entry. The editor pointed
to Player settings, and MCP returned `stale_player_profile`. A second
editor reopened the same scene and read the manual values in Player
settings. After restoring the expected Player profile, the original
editor redid the edit and kept an unrelated Development Build change.
[Player settings history conflicts](https://github.com/akilfernando/Rot-Engine/pull/140)

At each stage exercise the same job by hand with AI disconnected. Count
time to first playable feedback, calls, retries, approvals and repeated
context. Separate provider response time from Rot's work and retain the
[performance budgets](PARITY-PLAN.md#5-performance-budgets). Scope and independently
review changes to project authority. The creator owns the artistic choices
and release decision. [Creator trials](#what-to-try-with-creators)

### Work with an agent inside the editor

On 2026-12-14 the user asked to take a broad request through an agreed
brief to a verified, playable result. Keep clear edits direct. Give the
creator a single Start action and a single progress indicator with access
to connection controls. A provider finishing its turn cannot establish
that the game works. Continue while making progress within the agreed
scope, without a turn or elapsed-time cap on the goal. Stop for a decision,
blocker, usage limit or creator interruption. Require explicit resumption.

The requested order after the brief is goal verification, fewer Rot prompts,
a dockable Preview, then an end-to-end original card-game trial. Keep project
consent explicit and offer a revocable session grant per project and docked
provider. The user chose automatic validated Lua changes for all approved
connections with one global **Review each Lua edit** preference. Keep
external app trust separate and preserve provider safeguards and consequential
operation reviews. The user wants the goal and intentionally shared Preview
media to survive restart in private local editor storage. Defer isolated 3D
previews until the image and audio workflow works.

On 2026-12-04 the user endorsed a dockable agent panel. A creator working
in Rot should be able to choose a supported agent installed on their machine,
such as Codex, Claude Code or Antigravity, and prompt it beside the viewport.
An external MCP client remains a first-class way to work. The full manual
workflow is available offline with the panel closed.

The panel should identify which agents are ready and show the next setup
step for the others. The creator chooses when to start a session and grant
project access. Make the active project, attached selection, progress,
permission requests and Stop control visible. Route engine operations through
the same MCP tools and editor commands as an external client. Keep scene
edits in ordinary Undo and show direct source-file changes as diffs.

The [Linux pilot](guide/ai.md#prompt-an-agent-inside-rot) hosts installed
Codex and Claude Code. [The implementation decision](decisions/2026-12-04-in-editor-agent.md)
records how sessions use the editor's existing approval and MCP.

On Linux, a disposable connector that exited during initialization
made Agent show its restart instruction before any approval. After
reopening the same Waypoints scene with the working connector, docked
Codex received a fresh Allow Once and found Walker in one read-only
call. The project files stayed unchanged.
[Agent startup feedback](https://github.com/akilfernando/Rot-Engine/pull/141)

Selecting North Post and West Post in Waypoints exposed a two-object
attachment. After the creator checked it and used Allow Once, a docked
Codex turn received the exact pair in scene order and named both IDs.
The trace identified a scene inspection and one additional call without
an operation name. Both posts stayed selected and the project files
stayed unchanged. Group attachments include up to 16 visible, enabled
objects. The final tooltip was checked without sending another turn.
[Agent group attachments](https://github.com/akilfernando/Rot-Engine/pull/142)

In a Linux dock trial, the creator attached Gate Latch from Assets and
then selected Cube. With one Allow Once, Codex used the exact registered
sound ID despite a similarly named asset. Seven calls added one Audio
Source with Play On Start off. Native Save verified the reference and
Undo restored the scene bytes. App-scoped checks reached the attachment
through the palette and a remapped shortcut, and removed it at 960×900.
[Agent asset attachment trial](https://github.com/akilfernando/Rot-Engine/pull/171)

In Nested Prefabs, the creator attached Lantern while Blue Stall stayed
selected and a second Lantern file shared the basename. After Allow
Once, docked Codex read the attached ID, created Evening Lantern as a
linked variant, and read its saved path, ID and direct base. Only the
variant and its sidecar were written. The original scene and assets
matched byte for byte. App-scoped Linux checks also reached the same
attachment through the Assets menu, palette and remapped shortcut.
[Agent prefab attachment trial](https://github.com/akilfernando/Rot-Engine/pull/177)

In a restored five-line Nested Prefabs reply at 1280×800, the default
Agent dock went from zero complete lines to three with selection and
Lantern attached. Scrolling reached the whole reply. Agent's controls
fit after reopening it at 960×600. Dragging the divider to expand the
dock restored the two-line composer. App-scoped checks reached both
attachment controls and verified Shift+Enter and Undo. A local test
process verified Send and Stop. The trial preserved the authored files.
[Short Agent dock](https://github.com/akilfernando/Rot-Engine/pull/178)

In Material Instances, the creator attached Worn Red while Blue Paint
stayed selected and a second file shared the Worn Red basename. After
Allow Once, docked Codex found the attached ID in the paged material
catalog and assigned it to Swapping Crate's Mesh Renderer. Native Save
changed only that material binding. Undo restored Blue Paint and the
whole scene, and all asset and sidecar bytes matched the originals.
An exact `asset_inspect` request for the material was refused before
the catalog lookup succeeded. App-scoped compact checks covered the
attachment menu, palette, remapped shortcut and removal.
[Agent material attachment trial](https://github.com/akilfernando/Rot-Engine/pull/180)

In a fresh Material Instances copy, docked Codex received Allow Once and
made one typed exact read of the attached Worn Red. It reported the
registered source and direct parent, and the returned raw and effective
hashes matched the accepted fixture. The 1,207-byte exact reply fit the
same read that previously used a 4,657-byte catalog. The turn made no
catalog requests or retries. Scene and asset bytes and Undo History
stayed unchanged.
[Exact registered material readback](https://github.com/akilfernando/Rot-Engine/pull/181)

When listening was stopped, the Agent composer opened AI Connection
with the draft still editable. The creator confirmed Start Listening.
Closing the panel with the keyboard returned to the draft before any
provider started. A separate deliberate Send and Allow Once let docked
Codex name Cube with one scene read. With access disabled, the composer
opened AI Preferences. The app-scoped Linux checks covered 1280×800 and
960×600.
[Agent connection setup](https://github.com/akilfernando/Rot-Engine/pull/182)

In Basalt Pass, native Play stopped at the Lua fault on `Assets/Walk.lua:23`.
**Draft in Agent** brought that fault alongside the creator's draft.
App-scoped keyboard checks at 1440×900 and 960×600 verified attachment,
removal and preserved draft text. With one Allow Once, stock Codex read
the exact source and suggested the repair in chat. In a fresh turn that
explicitly requested native review, Codex queued the two-byte correction.
The creator reviewed and applied it. The original Grounded Dodge check
passed both assertions at tick 13. The scene and saved check matched
their original bytes.
[Console fault handoff](https://github.com/akilfernando/Rot-Engine/pull/184)

In Animation Clips, the creator attached the original Bob while Open
stayed selected and a second Bob shared the basename. With Allow Once,
stock Codex read the attached ID, raised the 1.5-second Y key to 2 and
read the same clip back. Only the original clip changed. Its other
keys retained their values and easing. Native Undo restored every
authored byte. The app-scoped controls also covered the Assets menu,
palette, remapped shortcut and removal.
[Animation Clip handoff](https://github.com/akilfernando/Rot-Engine/pull/185)

In Generated LODs, the creator attached `Assets/Rock.glb` while
`Other.glb` stayed selected. A byte-identical Rock in another folder
had a 75% LOD. Docked Codex used Allow Once, read `lod-rock` as a Model
in one 988-byte reply, and reported the original path and its 50% and
25% LODs. The nine fixture files kept their bytes. App-scoped Linux
checks also covered the full path tooltip, Assets menu, palette and
remapped shortcut. The advertised catalog stayed at 14,932 bytes.
[Model handoff](https://github.com/akilfernando/Rot-Engine/pull/191)

In Root Motion, both Assets chooser paths attached the exact generated
WalkBack. The fixture included a byte-identical Walker in a second
folder and a file-backed WalkBack that stayed selected in the Inspector.
With Allow Once, docked Codex read one 920-byte reply and reported
`Assets/Walker.glb` and 1.25 seconds. The Animator still showed Route
at 14.00 seconds and all 12 fixture files kept their bytes. The Linux
trial used app-scoped input.
[Generated clip handoff](https://github.com/akilfernando/Rot-Engine/pull/192)

Antigravity CLI 1.5.26 negotiated ACP v1 over stdio in two fresh Linux
profiles with no credentials and no network access. Creating a session
with one declared stdio MCP server and creating one with an empty list
both returned `Authentication required` (`-32000`). The inert adapter
never started. Both processes exited cleanly on stdin EOF, and the
disposable workspaces stayed empty.
[Google's ACP guide](https://antigravity.google/docs/cli/acp/) ·
[ACP session setup](https://agentclientprotocol.com/protocol/v1/session-setup)

Keep Antigravity in qualification. In a signed-in disposable workspace,
verify that the provider routes project access through the one
turn-bound Rot adapter. Exercise Deny and Allow Once, one undoable edit
and Stop during approval and during an active turn. Verify that agent
file and shell tools cannot change the project, and that Stop revokes
the adapter and retires both processes. Google permits preapproved
actions and documents a sandbox for terminal commands, so actual tool
and file access need checking in that signed-in session.
[Antigravity permissions](https://antigravity.google/docs/ide/extensions/acp/#permissions) ·
[ACP cancellation](https://agentclientprotocol.com/protocol/v1/prompt-turn#cancellation)

In the Linux dock, choosing `sonnet` started Claude Code on
`claude-sonnet-5-5`. One Allow Once preceded three successful scene
reads. Codex accepted an explicit `gpt-6.2-sol` and read the same scene
with its own Allow Once. Both trials left the scene file byte-identical.
In a two-scene trial each scene kept its provider choice while the editor
stayed open. A fresh editor restored the saved draft with the provider
default. Enter applied or cleared the choice, and the Model field,
Cancel and Apply were reachable in order at 960×1080.
[Agent model choice trial](https://github.com/akilfernando/Rot-Engine/pull/172)

Completed replies render closed code blocks in the same selectable
transcript as the explanation. A live Codex reply with Lua and JSON was
checked for wrapping, scrolling and selection in narrow and wide docks.
[Code in the Agent dock](https://github.com/akilfernando/Rot-Engine/pull/113)

The Canopy Crossing asset comparison rendered as selectable cells in Agent.
The same saved Codex reply reopened in wide and compact docks with the
prose intact and long paths wrapped. A wider test table could be scrolled
with the arrow keys from a named focus region.
[Tables in the Agent dock](https://github.com/akilfernando/Rot-Engine/pull/136)

The Cart Course follow-up trial stopped each provider before approval.
After the creator saved a 4.0-unit arm edit in the Inspector, Codex and
Claude Code each requested fresh access, recalled the creator’s two
constraints and read the 4.0-unit arm and 55° field of view. The stopped
creator request reached the next turn as context. Partial replies stayed
in the transcript.
[Continue after Stop](https://github.com/akilfernando/Rot-Engine/pull/118)

In Rot Yard, approved docked Codex learned a tuning brief in Lift Dock.
The creator opened Riverside through Project Scenes, where the transcript
and composer started empty. Returning to the unchanged Lift Dock brought
back its own transcript and draft. A freshly approved turn read the current
scene and recalled the original brief. Leaving during an unapproved turn
marked the request stopped. The same filename with changed saved bytes and
an identical scene in a different project started fresh. Prefab Mode hid
the scene conversation until the creator returned. The Linux trial used
app-scoped input and left the sample files unchanged.
[Resume a saved scene conversation](https://github.com/akilfernando/Rot-Engine/pull/125)

In Lift Dock, **Save Conversation** kept the recent Agent text and
draft across both the Hub and an editor restart. A freshly approved
Codex turn used the restored draft, recalled the earlier naming brief,
and read the live Sliding Gate. A newer draft in memory took precedence
on a sibling switch. A copied project and a changed saved scene opened
without the saved conversation. **Forget Saved Conversation** removed
the local copy. The Linux trials used app-scoped input and preserved
the scene and assets during conversation actions.
[Save an Agent conversation](https://github.com/akilfernando/Rot-Engine/pull/134)

Save and Forget release the private directory lock as soon as the
action ends. A retained descriptor used to delay a stale-save refusal.
The regression verified immediate stale-record feedback after release.
An app-scoped Lift Dock replay restored the exact draft after reopening,
then forgot its saved copy and kept the current draft editable.
[Conversation lock handoff](https://github.com/akilfernando/Rot-Engine/pull/183)

In Step Practice, docked Codex offered the Visual Script attached to Cube.
Ground and a different asset with the same filename stayed selected until
the creator chose Show in Assets. Rot focused the exact graph in Tuning.
The creator opened it with Edit Visual Script. The same native action
worked in AI Connection. Dismiss, disconnect and stale offers preserved
the selection. An offer waited through maximized Play, and releasing a
held click on a replacement offer did not select it. The scene and
graph bytes stayed unchanged in the docked Linux trial.
[Take over an asset edit](https://github.com/akilfernando/Rot-Engine/pull/129)

In Graphics Settings, docked Codex saved the Low button's setting as
Medium and offered **Menu / Low**. The same-name root object stayed
selected until the creator chose **Show in Hierarchy**. Rot expanded Menu,
selected its Low child, and showed Medium in the Inspector. Ordinary Undo
restored Low. The baseline saved the same scene and gave manual inspection
steps. The Linux trials used app-scoped input. An external offer also
worked by keyboard and expired after target deletion or disconnection.
[Take over an object edit](https://github.com/akilfernando/Rot-Engine/pull/133)

In Canopy Crossing, two approved adapters offered the registered
`Assets/Scripts/progress.lua` and an unselected coin in AI Connection.
Selection held until the creator chose **Show in Assets** or
**Show in Hierarchy**. An originating disconnect withdrew its offer. A sibling
disconnect left the other app's offer available. The scene revision
and saved files stayed intact. The smoke used app-scoped input on
hosted Windows with SwiftShader and on an isolated Linux display.
[Windows handoff](https://github.com/akilfernando/Rot-Engine/pull/188)

In Lift and Door, docked Codex saved a Sun ramp from 0.2 to 1.0 over two
seconds. The title fade and the Sun's saved 0.85 Inspector value remained
intact. The Game frame at tick 61 matched the image in the reply and its
larger view. The thumbnail and caption fit at 1280×800. Escape left Scene
active, and Save and Undo shortcuts left the scene revision and save
receipt intact while the image was open. A separate approved external
capture stayed out of Agent, and returning to Lift and Door restored its
attachment. The Linux trial used app-scoped input and one-time approvals.
[Game images in Agent](https://github.com/akilfernando/Rot-Engine/pull/130)

**Pilot exercise.** In Cart Course, select the follow camera and ask
the agent to keep the player visible by a wall while preserving the field
of view. Play the corner and try Undo and Redo on the agent's edit.
Adjust the follow distance in the Inspector and ask the agent to retry
the corner. Check that it picks up the new value and that the creator can
continue by hand after closing the panel. Repeat with a second agent on the same
starting scene. Compare the time to replay and how often the creator
has to switch windows or describe the scene again. Evaluate the Agent
Client Protocol (ACP) for hosting conversations during the pilot.

### Shared editing and agent visibility

On 2026-12-04 the user asked for low friction, rapid iteration and the
freedom to move between manual and AI-driven work at any time. Agents
should have as much visibility into the approved project as possible.
Engine guidance should help them choose their own way to do the work.
Apply this direction from the first playable through release.

The creator supplies the intent, grants access to the chosen project and
decides what ships. They can reserve the plot or art direction and return
to it when ready. In between, an authorized agent can run builds and
playtests, inspect failures and try repairs. Bring the creator back when
their taste, a decision they reserved, or new authority is needed. They
can also take over simply because they want to work on the game themselves.

- **Pick up where the other developer left off.** Say the creator moves a
  gate while an agent is tuning how far it opens. The agent can find the
  gate by ID, read the latest values and change just the opening angle.
  The creator can play it, tune the same property in the Inspector, or
  continue alone. Shared edits belong in the ordinary project and follow
  its usual Undo and save rules. A fresh agent can inspect what exists
  even when it has no previous conversation.
- **Make the work visible.** For each feature, expose what a developer
  would look at to make a decision. That may be a selection, a reference
  and its uses, a live value, a rendered frame, a script diagnostic, a
  performance measurement or a build receipt. Identify which scene,
  revision or run produced it. Give a small answer first and let clients
  request detail. When evidence is unavailable, say why and identify any
  way to obtain it.
- **Keep advice optional.** State engine constraints precisely. Offer a
  suggestion when the current state gives it a reason, such as checking a
  silhouette from the side before reusing a mesh. A creator's style,
  genre, project layout and choice of implementation remain theirs.
  Supported alternatives must work even if the agent skips the suggestion.
- **Shorten the next experiment.** A tuning request should end with a
  result the creator can play, see or hear. Use the quickest feedback
  that answers the question. In trials, count the wait from a warm edit
  to that result, the calls it took, and each time the creator had to
  relay information, approve routine work again or rebuild by hand.
  Bring the observed obstruction into the next breadth-first planning pass.

On 2026-12-04 the user asked for a maintained collection of practices and
presets covering choices such as camera framing, movement speed, colliders,
shaders, textures and post-processing. A genre or look should help an agent
find relevant choices while leaving the game its own identity. The proposed
design starts with one editable framing decision and tests contrasting
controller and material outcomes before generalizing.
[Authoring guidance and presets](AUTHORING-PRESETS.md)

### What to try with creators

**The four Linux authoring trials passed independent technical review on
2026-12-13.** They used app-scoped editor input and separate AI-off and
shared projects. Each went through File → Build. All four moved games
opened in their own windows with the optimized player. Headless runs
checked the recorded gameplay. Human walkthroughs, physical controls and
listening tests remain open.

In two fresh Basic 3D games, D moved Cube in view of Gameplay Camera
and Space tried the exit. Both room checks failed because a step of 0.5
fell short. One repair edited the Lua file directly. The other used a stock MCP
client and **Review Lua Change** in AI Connection. Changing the step to
1 in the shared Lua file kept the two Inspector room values, 1 and 2.
With the inputs and expectations intact, both checks entered Terrace
at frame 88. Repeating the inputs in the second room raised Cube to
Y 1.5 and finished the game. A fresh client read the saved override
and repaired source and replayed the route.

In Canopy Crossing, the Inspector and MCP produced identical saved Level 1
scenes with jump height 1.35. Both moved games jumped higher than the
original at the same tick. Start Game and the original 268 inputs reached
the flag and unlocked Fern Ravine. In a separate Fern Ledge exercise,
both an external client and docked Agent read the object before a manual
Y edit. Rot refused each stale write. After a fresh read, changing X,
undoing and redoing it preserved Y. Fresh sessions read the saved positions.
The dock used a test provider with the stock adapter.

**Follow one original project.** Basic 3D starts with ground, a cube, a sun
and a game camera. Watch a creator turn that scene into a small game of
their choice. A crossing with a collectible is enough. Once the mechanic
is playable, ask them to give the goal a distinctive look, reuse one piece
in a second room and hand the build to someone else. Keep the same project
from the first edit through release. Count the steps to the first original
interaction and record any work the creator has to rebuild later.
[Basic 3D source](../crates/rot-editor/src/scene_editor/project_picker/templates.rs) · [Build guide](guide/play-and-build.md#package-the-game-on-linux-or-windows)

**Try a change on an established game.** Canopy Crossing already has a
tunable jump, linked coins and multiple courses. In an editable copy, ask
a creator to design a jump, light its landing, revise the coin across routes
and give another player an updated build. This exercises a real content
library and existing gameplay. Report it separately from starting a game.
[Canopy and its controls](../examples/rot-platformer/README.md)

In an app-scoped Linux trial, docked Codex raised Canopy's first-course
jump from 1.2844 to 1.35 and added a warm point light at Fern Ledge. The
creator removed the light's default mesh in the Inspector. Opening the
shared Coin in Prefab Mode stopped the docked turn. A fresh turn in
Level 1 changed a Coin Mesh tint and applied that one override to the
shared Coin. The Fern Ravine Inspector showed the inherited tint with
AI disabled. All 30 linked coins carried it in the relocated release.
The original 268-frame flag replay passed in the editor and the relocated
build after refreshing the saved check identity. The relocated title
started Level 1, and the flag unlocked Fern Ravine.
[Canopy Crossing](../examples/rot-platformer/README.md)

The Linux Nested Prefabs trial tested a fresh docked Codex turn in
Prefab Mode. It used its own Allow Once approval and changed Lantern
Flame's vertical scale from 0.25 to 0.42 in the draft. File → Save
updated all four linked instances and preserved Blue Stall's tint.
Back to Scene restored the stopped scene turn. One Undo restored the
prefab asset bytes and all four scales. Reopening Lantern started with
an empty conversation. A separate app-scoped 960×900 run verified that
returning to the scene restored its unsent prompt.
[Prefab Mode trial](https://github.com/akilfernando/Rot-Engine/pull/167)

Six matched Basic 3D prompt pairs compared the creation descriptions
with docked Codex and Claude Code Sonnet. Both used the primitive route
for lights and triggers before the change. Three turns removed the
extra cube and one retained it. With the updated descriptions all
four made an empty object and added the requested component. Both
clients still made a regular cube. Across the six pairs, calls fell
from 50 to 41 and refusals from six to four. Native Undo removed the
light component, then its empty object. With AI disabled, the native
Create Empty and Add Component route also saved a point light by itself.
[Light and trigger creation trial](https://github.com/akilfernando/Rot-Engine/pull/168)

In a separate point-light request, docked Codex looked up both creation
schemas and used the advertised empty-object command directly. The
baseline had three refusals in 11 calls. A first candidate returned the
schemas but led to one execution-route retry. With the route in the
description, the same prompt finished in 11 calls with zero refusals.
Native Save kept the requested Light and position. A private stdio
check described all 34 advertised commands before editor connection.
[Detailed command lookup trial](https://github.com/akilfernando/Rot-Engine/pull/169)

In two matched Box Collider trials, docked Codex and Claude Code Sonnet
requested one Collider definition. The reply fell from 147,906 to
3,052 JSON bytes, and both added the sensor on their first Add. The
native saves verified the 2×2×1 box at (2, 1, 0). Sonnet's baseline
needed two Add retries. Its serial candidate repeat completed in five
calls with zero refusals. Both clients reported the role and shape.
The full reference matched its baseline byte for byte.
[Single-component lookup trial](https://github.com/akilfernando/Rot-Engine/pull/170)

With the Add template in the focused Collider reference, fresh docked
Codex and Claude Code Sonnet turns each used that reference and made one
direct Add after Allow Once. Both saved the requested mesh-free 2×2×1
sensor with local offset (0, 1, 0). Codex schema replies fell from 30,782
to 4,176 bytes. Sonnet already used the focused reply on baseline, and
its schema reply grew from 3,052 to 4,176 bytes. Each pair kept the same
call count and had zero tool refusals. The native editor also created
and saved the same sensor with AI disabled.
[Direct Add template trial](https://github.com/akilfernando/Rot-Engine/pull/179)

Try both exercises with creators who prefer the editor alone and creators
who normally use an agent. Use fresh projects and the same creative brief.
Watch where people lose time, abandon an idea or have to redo work between
stages. Ask what they would use Rot for again, then see if they return with
their own project. A recurring obstacle is a candidate for the next
breadth-first pass. These creator trials are proposed. Physical Windows
GPU, controller and audio qualification is still open. [Current status](STATUS.md)

For a public comparison, pick the same bounded job in Rot, Unity and Godot.
Match assets, acceptance criteria, hardware and cache state. Record engine
versions and setup. Compare manual workflows separately from assisted runs,
matching model, reasoning effort and integration versions for the latter.
Report completion, time, interventions and failures across repeated attempts.
A preference for a game's look or feel belongs to the creators who tried it.

### Verification example

Rot Yard’s sliding gate demonstrates what happens when an edit breaks a
known mechanic. At `1f59dc0f` on Linux its saved check passed. Moving Gate
Beacon from X = 3 to X = 2 in a disposable scene file marked the check
stale. Updating only the scene identity and replaying the same inputs gave
expected X = 3 and actual X = 2 at tick 120. Restoring the files passed.
Run `rot-editor --test examples/rot-yard --scene lift.scene.json --json`.
[Rot Yard](../examples/rot-yard/README.md) · [Play Checks](guide/play-and-build.md#run-every-play-check)

The corresponding handoff trial is to make the change through a connected
agent and have the creator find and undo it in the editor. Running that
same saved component check in a relocated development build remains a
shipping candidate. The current player check loads a legacy scene session.
[Editor runner](../crates/rot-editor/src/cli_test.rs) · [Player](../crates/rot-player/src/main.rs)

## Planning authority — 2026-12-03

Agent note under the user-approved [audit follow-up](decisions/2026-12-03-audit-follow-up.md). [PARITY-PLAN](PARITY-PLAN.md) and [BACKLOG](BACKLOG.md) choose the work, as [decided on 2026-11-17](decisions/2026-11-17-parity-plan-and-working-framework.md). [ROADMAP](archive/ROADMAP.md) is superseded. The milestone and delivery-sequence sections below, which call it canonical, and the scope deferrals under Initial audience and scope are kept as history.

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

The original ethos clarification did not itself revise the milestone sequence. The user’s subsequent2026-11-05 request explicitly authorizes the [quality-first roadmap realignment](archive/ROADMAP.md#quality-first-capability-sequence); earlier sequence statements remain historical.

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

The user requested targeted goals after the quality-first roadmap realignment. [V1 opaque textured materials](plans/V1-TEXTURED-MATERIALS.md), [V2a authored diffuse lighting](plans/V2A-AUTHORED-LIGHTING.md) and [V2b Sun shadows](plans/V2B-SUN-SHADOWS.md) are accepted within their respective evidence/limits. V2b stops after final root/Astra quality review and exact editable/application/evidence handoff. Astra/root propose [V3a Surface Study](plans/V3A-SURFACE-STUDY.md), and the user explicitly approves starting2026-11-06. Its bounded direct-lit nonmetallic implementation and exact handoff are accepted after root/Astra quality, creator, recovery, compatibility and cost review; [STATUS](STATUS.md) records the stopping point. The recorded defaults are agent-selected implementation choices, not additional user requirements. No entire capability stage becomes a single goal by implication. The user subsequently approves [V3b Finish Patterns](plans/V3B-FINISH-PATTERNS.md) with “Set goal and start work”; explicit linear roughness-image authoring, ordinary/MCP/recovery/current runtime/resource qualification and exact handoff now pass root/Astra final acceptance2026-11-07. V3b is complete within its recorded limits. At the user’s next planning request, root/Astra propose [C1a Assembly Study](plans/C1A-ASSEMBLY-STUDY.md), a nested assembly-Group workflow. The user then challenges prioritization; root/Astra retain C1a as a candidate and favor investigating one creator-authored interactive application/input workflow for the broader ambition. The [priority reassessment](archive/ROADMAP-REVIEW.md#c1a-priority-challenged-and-reassessed--2026-11-07) records assumptions and alternatives. Root/Astra now define [I1a Creator Input Actions](plans/I1A-CREATOR-INPUT.md) as the selected recommendation: one creator-authored keyboard-controlled application, with real script/runtime parity and bounded focus/tick semantics. The user approves “Set it and go ahead”2026-11-07; I1a subsequently completes its bounded creator/runtime/cost/handoff scope with root/Astra acceptance2026-11-07. Root/Astra recommend [P2a Spatial Queries / Clearance Bench](plans/P2A-SPATIAL-QUERIES.md) at the next planning request. The user approves P2a with “Set the goal and proceed”2026-11-07; it subsequently completes its bounded contract2026-11-08. The accepted scope and retained engineering defaults are recorded in0038 and STATUS. The2026-11-09 reliability milestones also complete their separately accepted contracts. The next capability is under customer-readiness assessment, without an activated implementation goal.

The [canonical capability sequence](archive/ROADMAP.md#quality-first-capability-sequence) explicitly allocates lighting, deeper material/shader work, scene composition, interaction/audio/physics/animation, runtime state, pipeline/scale and later ray tracing. These stages are not one long-horizon session goal. The former finish-M9-first/stop-after-handoff schedule is superseded by this user-authorized realignment. Preserve M9 human/platform/resource gates as a separate qualification track and define an explicit capability contract before a future creator-ready alpha; passing the historical matrix alone is insufficient.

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

The canonical phase definitions, deliverables, scope limits and acceptance gates are in [ROADMAP.md](archive/ROADMAP.md). M0–M3 now provide the local seed, saved-scenario workflow, first Vulkan schematic view and visual authoring. M4 now provides the bounded native editor-owned MCP proof; M5 now supplies bounded neutral scenes and shared procedural3D; M6 now supplies the bounded OBJ/cache/WGSL iteration route; M7 now provides the standalone application kit and delivery challenge; M8 independent reuse and the allocated editor authoring/tooling slices are complete within their recorded Linux development scope; M9 prototype qualification remains incomplete alongside the new2026-11-05 capability sequence. The accepted post-M3 revision separates shared scene/3D foundations, content iteration, standalone application kit, independent reuse proof and public alpha (M5–M9).

A dependency-free prototype is a temporary scope choice, not a ban on libraries. Authoring undo restores authored changes; simulation reset/replay is distinct from runtime rollback.

## Early experience acceptance

- A clean checkout has documented prerequisites and a short command to a successful visible or textual result.
- Invalid inputs fail clearly, return nonzero status, and preserve state where mutation was attempted.
- Repeating a documented scenario produces the expected result within its stated determinism contract.
- A later editor or MCP client uses the same validated operations; failures are explainable without reading engine source.
- Runtime builds do not require editor or MCP services.

Market demand and comparative workflow advantage remain unvalidated. [Market research](MARKET-OPPORTUNITIES.md) supplies hypotheses, not proof. Source licensing is MIT OR Apache-2.0 under decision0007. Hardware floor and supported binary/alpha release commitments remain unresolved; new3D rendering follows decision0006.
