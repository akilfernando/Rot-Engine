# The host decides, the player does not wait

Built 2026-12-29 for P5B-295. These are the implementer's choices, open to change.

## A step that can run again

- `on_predict` loads its script anew for every run, in an environment of its own. Checking a script for writes to its locals would need a second Lua reader and miss closures; loading it again makes a kept local harmless. It costs about as much as a short script does.
- `host` in it is a different, small table rather than the ordinary one with refusals, so a function added to `host` later is refused until someone decides it can be repeated.
- A state holds plain values in 32 bits and input is rounded before the player's own game uses it, so both games start each step from the same numbers. Only the state and input travel, never the script's locals.
- Steps go through Dynamic bodies. No two games have them in one place, and a player stuck on a crate that is elsewhere on the host would be corrected without end.
- Kinematic things are met where each game has them in its present tick. Rewinding them for each repeated tick would need their history in the physics world.

## Input and answers

- The host runs one step a tick on its own clock with an allowance of 15. A client's numbers only order its inputs; they never say how much time has passed.
- An input goes out three times instead of being acknowledged. By then a fourth message follows, and nothing has to be sent again.
- An answer carries the whole state, so any one that arrives is enough. Its own fields take at most 500 bytes; its place is not counted, so a push never makes a state too large to answer.
- After a second behind with no allowance left, the host passes over the oldest inputs. Running them faster would break the rule on speed, and keeping them would leave the delay for good.
- Once another game had a part in a state, no error from it ends Play, in either game. An answer whose fields have other types than the script's is not refused as such: a field may well be `false` in one tick and a text in the next.
- A bad input is dropped and its sender stays, also by TCP. Anyone who can read the traffic can forge a datagram.
- Control, shared values and the Animator stay with the player's game. Only the place moves to the host.
- The protocol number stays 8. Nothing that existed changed, and the new frames appear only where a scene has Host Decides, which an older build does not load.

## The picture

The step's place and the shown place are kept apart: a correction moves the first at once and the second over 0.15 seconds. The object's transform is the shown one, so its camera, children and body need no code of their own. Sounds and effects belong in `on_update`, which never runs again.

Predicting Dynamic bodies, riding a moving platform and judging shots by what the shooter saw were left out; see the Networking rows of [follow-ups](../follow-ups.csv).
