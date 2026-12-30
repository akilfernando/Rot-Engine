# Paper Scout

Open [Scout](scout.scene.json) as a project and select **Play**. Move with
A and D or the arrow keys.

**Scout** is one picture. Its Sprite Renderer has a **2D Rig**,
`Assets/scout.rig2d`, and its child objects are the rig's bones. An
**Animator** turns them with the **Idle** and **Walk** clips of
`Assets/Scout.glb`, a model of the bones alone. The **Lantern** is a child of
**Near Forearm**, so the hand carries it.

Select **Scout** and **Edit Rig…** to see the bones, the mesh and the
weights.

`make_scout.py` draws the pictures and writes the clips and the scene. The
engine makes the rig's mesh from the picture; the script says how.
