# Shutter Puzzle

Open [Shutter Puzzle](shutter-puzzle.scene.json) and press **Play**. The
yellow test ball falls onto the pressure plate. The three blue shutters
rise left to right, one every quarter second. The orange panel stays put.
Stop and press **Play** again to reset the ball and shutters.

Open **Shutters.vscript** in **Assets** to see the plate's **On Trigger
Enter** event. **For Each Tagged Object** finds the objects with the
`gate` tag. Inside **Actions**, **Wait** pauses for 0.25 seconds and
**Move → Current Object** adds 2.5 to that shutter's local Y. The shutters
begin at Y 1.25 and finish at Y 3.75.

Copy the sample folder to edit or build it. Duplicate a shutter and keep
its `gate` tag to include it on the next Play. The order follows the
scene's object order. The pressure plate's **Script** section exposes the
`gate_tag` text property if you want it to control a different group.
