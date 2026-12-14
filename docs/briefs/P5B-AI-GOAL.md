# P5B-AI-GOAL — Work until the agreed outcome is verified

## Outcome

The Agent overview shows what is agreed, what has passed and why work stopped. A successful provider exit alone cannot complete a goal.

## Why

A creator should get a playable result without repeatedly telling Agent to continue. They need to know which parts are still unverified when they take over.

## Facts

- At 9d011aba, AgentPanel::poll handles provider completion, connection/panel.rs retires peers and fences document changes, and agent_panel/conversation/persistence.rs stores private text tied to the saved document.
- The AI indicator and AI Connection already provide the entry point and connection controls. Use the approved brief result from P5B-AI-BRIEF.
- File-backed Lua components do not allow binding state_defaults. behavior_runtime_state reads committed binding fields. Runtime::game_variable exposes committed Game Variables, which are absent from the editor worker Frame.
- Start with cargo test -p rot-editor committed_state_pages_pin_the_real_worker_frame_and_reject_continuations.

## Do

1. Add a private, versioned, project and document scoped goal record independent of conversation trimming. Save the submitted brief, milestone, step, checks, evidence, decisions and blockers. Restore inactive, rechecking document identity and revisions. Keep unsaved drafts session-local.
2. Use one clickable AI indicator to open an overview including the existing connection controls, progress, Pause, Resume and Stop. Each pass reports Done, Blocked or unverified, and Suggested next step. Explain stale evidence.
3. Expose typed progress and check operations through rot_tools. Verify assertions against editor receipts or pinned current runtime observations, require creator judgment for subjective checks, and invalidate affected results on change. Provider text never proves completion.
4. Expose a bounded read-only Game Variable page from the committed worker snapshot with run, tick and commit guards. Avoid per-tick serialization. Verify stale and failed steps. Measure any hot-path cost.
5. After retiring a completed turn, continue within the agreed milestone while useful work remains. No fixed turn or goal-time cap. Stop on verified completion, a decision, repeated lack of progress, unknown outcome, interruption, usage exhaustion or manual pause/stop. Never resume silently or launch work outside scope. Keep existing turn and document safeguards.
6. Verify with the provider fixture and a real private client. Update Help and MCP discovery. Run the gate, MCP smoke and app-scoped native checks.

## Done when

A promise alone causes another attempt, a repeated stall reports a concrete blocker, and passing checks stop further dispatch. Manual edits invalidate stale evidence. Stopped, usage-limited and reopened work stays inactive until explicit Resume. Verify keyboard access and the unified overview in both window sizes. Test the private store against a replaced document and corrupted data.

### Independent review conditions

- Capture the exact submitted brief on guarded Start. Bind every follow-up to the same goal, document and provider, checking content and authority again at dispatch. A replacement cannot inherit a running goal. Pause and Stop win over queued work.
- Agree on check targets before execution. Test a current, committed transition with a starting value, an acknowledged input and a changed end value in the same run. Reject a preexisting end value and historical frames after failed reset.
- Retire the old peer before queuing one follow-up. Allow one recovery turn with no new verified progress. Repeated or cyclic outcomes block. Tool traffic, messages and revision changes alone never count as progress.

## Not now

Session grants and global Lua review preference come next, followed by persistent Preview and the complete card game trial. The development session's weekly cutoff does not apply to the product.

## Sample

Prove a seeded Button Counter increment and read it back from a Game Variable. Change the script by hand, then show the stale result and rerun.
