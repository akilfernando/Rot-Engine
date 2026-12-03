# Belt Crossing

Open `loading-bay.scene.json` and press Play. Drive the courier from Dispatch across the two conveyors to the green receiving pad using WASD, the arrow keys or the left gamepad stick.

Both conveyor materials are node graphs. On the westbound belt, UV U sets the stripe position across the belt, Time scrolls it, and Step switches between charcoal and amber. The eastbound belt feeds the same scrolled UV U into a **Sample Texture** node. That node reads `Assets/Arrow.png` from the material's Texture A slot and mixes the arrows over charcoal by their alpha. The same mix over black drives the Output's **Emission**, so the arrows glow on the lit belt. In the material editor, open **Edit Graph** to inspect or rewire either graph. Change the **speed** shader parameter between 1 and −1 to reverse a belt's visual cue.
