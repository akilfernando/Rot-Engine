# Belt Crossing

Open `loading-bay.scene.json` and press Play. Drive the courier from Dispatch across the two conveyors to the green receiving pad using WASD, the arrow keys or the left gamepad stick.

The two conveyor materials use the same node graph. UV U sets the stripe position across the belt, Time scrolls it, and Step switches between charcoal and amber. In the material editor, open **Edit Graph** to inspect or rewire it. Change the **speed** shader parameter from 1 to −1 to reverse the visual cue. Both materials share the compiled program.
