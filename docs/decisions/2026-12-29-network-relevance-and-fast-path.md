# Network relevance and the fast path

Built 2026-12-29 for P5B-289. These are the implementer's choices, open to change.

## Send To

The host decides, because only it knows every object and what each game controls. A game that controls nothing gets every Near object: a spectator or a game that has not been given its character yet must not see an empty level. A game that controls several things gets what is near any of them. An object is hidden again only a tenth past its distance, so one at the edge does not flicker.

Hiding uses the object's enabled flag, which already stops drawing, collision, scripts and Animators, rather than a second way to be absent. The flag scripts set is kept beside it, so a script that switches a hidden object off finds it off when it comes back, and saves and `object.enabled` read the script's flag. Destroying the object instead would have lost its script state and its place in the hierarchy.

## UDP beside TCP

Only what is replaced a moment later goes by UDP: poses, an Animator's clock and numbers, and messages a script marks `unreliable`. TCP carries the rest, so nothing needed a second reliable protocol.

- The host offers UDP with the first update rather than in the greeting, so a game that only sends messages exchanges the frames it did before.
- The last state of each object goes by TCP once it rests, and once a second while it moves. Repeating it by UDP would only make a loss less likely.
- A datagram older than the last one taken is dropped, even if it holds other objects. Its poses are replaced within an update, and one number for each connection is simple to check.
- A bad datagram is ignored and drops nobody. By TCP the same mistake ends the connection, but anyone who can read the traffic can forge a datagram, and must not be able to throw a player out with one.
- An address gets no more bytes than it sent until it has returned a number the host gave it, so the port cannot be used to flood a third party.
- Three seconds without an answer close the path, less than the five after which a silent connection is dropped.

Encryption, prediction and home-router traversal were left out; see the Networking rows of [follow-ups](../follow-ups.csv).
