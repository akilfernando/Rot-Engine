# P5B-AGENT-INTERRUPTED-TURN — Continue after Stop

**Outcome.** The creator can stop a docked turn, make a manual edit
and ask a short follow-up that still carries their original constraints.
The fresh turn checks the current scene and asks for project access.

**Observed on `34d76a82`.** In a disposable Cart Course, a provider
probe received a request to preserve field of view and camera collision.
Stop left that request on screen. The creator changed Arm Distance
from 4.5 to 4.0 in the Inspector and saved. The next prompt reached
the provider with an empty `recent` list.

**Facts checked.** `agent_panel.rs` keeps up to eight visible turns and
passes the latest three completed turns to the next provider.
`connection/panel.rs` retires the owned peer on Stop and requests
fresh project access on a new turn. Both providers use ephemeral turns.

**Do, in order.**

1. Include stopped turns in the same bounded, chronological context
   window. Give a stopped entry its bounded creator request and a stopped
   status. Leave partial provider prose out of that entry. Keep completed
   replies. Use stopped requests as reference data and resume their work
   only when the new creator request asks for it.
2. Cover ordering, the three-entry limit, stopped and completed content,
   and failed or unfinished turns. Keep the Stop path, document boundary
   and approval flow.
3. Repeat the Cart Course probe with app-scoped native input. Confirm
   the follow-up supplies the stopped constraints and omits partial prose.
   In a real docked turn, stop at the native approval prompt, adjust Arm
   Distance then send a short read-only follow-up. Confirm a fresh
   one-time approval and have it report the updated distance and original
   constraints. Update the Agent guide.

**Done when.** Stop leaves the creator in control. A follow-up carries
the stopped request and the app can report the 4.0 Arm Distance after
creator Save. The scene and the 55-degree field of view survive the
follow-up. The real trial uses its ordinary one-time approval.
