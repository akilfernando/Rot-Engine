# Blend Shapes

Open [Blend Shapes](blend-shapes.scene.json). Two copies of one cartoon
face look at the camera. The face has three blend shapes: **Smile**,
**Blink** and **Surprise**.

Press **Play**. **Clip Face**, on the left, plays the model's own
**Greeting** clip through its **Animator**: it blinks, turns, smiles and
is surprised, over and over. **Script Face**, on the right, is moved by
`Assets/Face.lua`: it blinks every three seconds and smiles slowly every
six. Click the Game view and hold **Space** to surprise it.

Stop Play and select **Script Face**. Open **Blend Shapes** in its **Mesh
Renderer** and drag **Smile**: the Scene view follows, and one Undo puts
it back. On **Clip Face** the renderer is on the child object **Face**.

Select `Assets/Face.glb` in **Assets** to try the shapes on the model
itself. **Blend Shapes** there shows the face with a slider for each;
nothing is saved.

`make_sample.py` builds the face, its shapes, its clip and the scene with
the Python standard library, and nothing in it comes from another model.
Change the face there and run it again.
