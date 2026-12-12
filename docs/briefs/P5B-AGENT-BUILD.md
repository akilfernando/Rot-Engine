# P5B-AGENT-BUILD — Open a pending Build review from Agent

## Outcome

A creator can open the ordinary Build Application dialog from the Agent
turn that asked for a build. The creator still chooses the destination
and starts the build.

## Facts

- `component_build_review.rs` retains an accepted proposal, authenticated
  app identity, source revision, asset identity and document epoch.
  AI Connection currently opens the existing Build dialog.
- The Build dialog and worker verify the requested startup scene, source
  state and origin before publication. Ordinary adapter closure can leave
  the request pending. Explicit disconnect and document changes withdraw it.
- The Button Counter `--agent-build` smoke exercises fresh approval,
  cancellation, a chosen folder, exact receipt and a relocated player
  but currently opens its builds from AI Connection.

## Do

1. Offer **Review Build Request** in Agent for a current docked proposal.
   Point the request response to that entry and leave external proposals
   in AI Connection. Keep the Agent composer visible in a compact dock.
2. Open the same Build dialog from either review surface. Reuse the current
   eligibility, origin and revision checks and keep cancellation and
   Build publication under the creator's control.
3. Extend the Button Counter smoke on Linux and Windows to open both
   docked requests from Agent after provider completion. Cancel the first,
   publish the second only after choosing the destination and pressing Build,
   and confirm the exact receipt and relocated player. Check that an
   external proposal appears only in AI Connection.
4. Update the creator guide and repeat the route with a signed-in Linux
   Codex turn in a disposable project.

## Done when

Button Counter opens Build from its Agent turn with one-time approval.
Cancel publishes nothing. A second approved proposal keeps the creator's
chosen destination and startup scene. The relocated player starts for
two ticks and the project's authored files match. Linux and Windows
verification pass.

Sample: Ask Agent to prepare a standalone Button Counter build for review.
