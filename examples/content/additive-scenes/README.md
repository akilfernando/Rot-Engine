# Additive Scenes

Open `hub.scene.json` as a project and press **Play**. The orange Courier
walks along the street. When it reaches the green **Garden Door**, the
garden scene appears behind the door: a lawn, a planter that turns, a
ball that drops onto the lawn, a **Garden** label at the top of the screen
from the garden's own canvas, and a butterfly its Timeline flies across the
lawn. When the Courier walks back to the teal
**Workshop Door**, the garden is removed and the workshop appears with its
bench and a turning lantern.

Each door is a sensor with `Assets/Door.lua`. Select a door and look at its
Script in the Inspector: **room** names the scene to load and **spot**
names the object it is placed at. The door calls
`host.load_additive(props.room, props.spot.transform)` and keeps the
returned root; another door's arrival makes it call `host.destroy` on it.

`workshop.scene.json` and `garden.scene.json` are ordinary scenes. Open
either to edit it, save, and Play the hub again. The hub keeps its own sky,
light and gravity: the workshop's red background and zero gravity are not
used when it is loaded into the hub.
