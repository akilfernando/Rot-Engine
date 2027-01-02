# Contacts over a physics rebuild, and characters on flat floors

2027-01-02, agent, P5B-325. The brief left the first to the agent; the
second came out of its step 5.

**The kind of a pair.** A touching pair is kept by the IDs of its two
components and by whether the contact is a trigger's. When either side turned
between solid and trigger, the pair exits as the old kind and then enters as
the new one, in that order.

**Contacts found before a pause.** They name objects by row. A destroy while
the time scale is 0 moves the rows, so they are moved along. An object that
went takes its untold contacts with it.

**Characters.** Rapier 0.36.1 can miss a floor that a character stands a
hair too close to, and can take a flat floor for a slope and drop the
sideways move. Rot puts both right around its own call, in
`physics_character_move.rs`, and does not patch Rapier: the repair is small,
and a patched copy would have to be kept up. When Rapier is updated, run that
file's tests with the repair off. If they pass, delete it.

The repair leaves a move alone once something moving has had a part in it.
Rapier adds a platform's motion to what is left of the move and tells nobody,
so a walk that a platform cancels out looks the same as one that was lost.
