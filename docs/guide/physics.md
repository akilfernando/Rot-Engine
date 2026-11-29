# Add physics

Use the **Basic 3D** project from [Getting started](getting-started.md).

## Make a solid ground and a falling object

1. Select **Ground** in the **Hierarchy**. Choose **Add Component →
   Collider**. Leave **Role** as **Blocker** and **Shape** as **Box**.
2. Select **Cube**, add a **Collider**, and click **Fit to Mesh** on
   its Collider. This sets **Center** and **Size** to match its mesh.
3. On **Cube**, choose **Add Component → Rigid Body** and leave **Body
   Type** at **Dynamic**. Use **Mass** and **Gravity Scale** to tune it.
4. Click **Play** to test how the cube responds to gravity and the
   ground. Click **Stop** before changing the setup.

The Collider gives an object its collision shape. The Rigid Body
determines how it moves. A solid floor can use a Collider by itself.

## Constrain a body

1. On the cube with a **Dynamic** Rigid Body, choose **Add Component →
   Joint**.
2. Use **Joint Type → Fixed** and leave **Connected Body** on
   **World Anchor** to hold the body in place. **Anchor** is on the cube,
   and **Connected Anchor** is the point it connects to.
3. Use the **Connected Body** dropdown to join it to another body in the
   scene instead. Press **Play** again to test the connection.

## Set up a character or a sensor

1. For a character, select an object without a Rigid Body and choose
   **Add Component → Character Controller**. Adjust **Radius** and
   **Height** to fit the character. **Step Height**, **Slope Limit**,
   and **Snap To Ground** control how it follows the ground.
2. For an overlap area, add a **Collider** and set **Role → Sensor**.
   **Blocker** is for solid contact, while **Sensor** reports overlaps.
3. Attach a [Lua script](scripting.md) to respond to physics. The
   [Lua API](../LUA-API.md#script-lifecycle) lists collision and trigger
   callbacks and the [Controller API](../LUA-API.md#charactercontroller) shows movement calls.

## Control which layers collide

1. Open **Edit → Project Settings → Physics** and name the layers you need.
   **Default** is available in every project.
2. Select an object and choose its **Layer** in the Inspector. For a pickup,
   assign **Pickup** to its sensor object and **Player** to the character.
3. In the **Collision Matrix**, leave **Pickup** and **Player** checked.
   Clear the other Pickup pairs, including Pickup with itself. The change
   applies to the current Play session and is saved with the project.

The matrix controls physical contacts, trigger callbacks, and Character
Controller movement. Set `layers = {"Ground"}` in a Lua query's options
to check only Ground. Explicit query filters work independently of which
layer pairs collide.

Deleting a named layer moves its assigned objects to Default. The editor
shows the number of affected assignments before confirming. Use Undo to
restore the layer and its assignments.

Next, [animate a model](animation.md).
