# Script layout

Open `drones.scene.json` and press Play. Two drones run the same script,
`Assets/drone.lua`. The orange **Walker** goes four metres to the right at two
metres a second, waits half a second and comes back, over and over. The blue
**Flyer** does the same a metre and a half up, bobbing, and writes "Flyer
turned" to the Console at each end.

The script declares ten properties and a `layout` beside them. Select
**Walker** and look at its **Script** section:

- **Motion** holds `mode`, `speed`, `distance`, `pause` and `face_travel`.
  Hover a name to see its tip. A note under `mode` gives the units, and
  `speed` and `distance` sit side by side; each is still its own Undo step.
- **Debug** starts folded. Click its heading, or Tab to it and press Space.
- **Flying** is not there: it has `show_if = { mode = "fly" }`. Choose **fly**
  for `mode` and it appears at once. Undo puts both back.

- In **Debug**, `label` is greyed out: it is read-only in the Inspector.
- Under the fields, **Drone Path** draws the path from the side, from
  `Editor/drone_path.lua`. Change `distance` and it follows.

Select **Flyer**: its saved `mode` is `fly`, so **Flying** shows `fly_height`
and, side by side, `bob_height` and `bob_rate`. Its path is drawn raised,
with a band for the bob.
