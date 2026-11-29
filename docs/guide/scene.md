# Build a scene

Start with the **Basic 3D** project from [Getting started](getting-started.md).

## Organize objects

1. Select **Cube** in the **Hierarchy**. The **Inspector** shows its
   **Transform** and **Mesh Renderer**.
2. Right-click **Cube** and choose **Create Child → Create Empty**. The
   **Empty Object** appears under the cube. Its transform is relative to
   the cube, so the two move together when you move the parent.
3. Select the parent again. Use **Frame Selected** from its context menu
   to center the Scene view on the assembly.
4. To put a primitive directly in the scene, open **Object → 3D Object**
   and choose a shape. Use the Hierarchy search field to find an object
   by name when the list grows.

## Position the assembly

1. Select an object and choose **Move**, **Rotate**, or **Scale** on the
   toolbar to change the gizmo in the **Scene** view.
2. Use the transform fields in the Inspector for precise edits.
   **Position** and **Scale** are relative to the parent, and
   **Rotation** is in degrees.
3. Open **Snap** and enable **Snap While Dragging**. **Distance** sets
   the move increment, and **Angle** sets the rotate increment. The toolbar
   reads **Snap On** while snapping is enabled.

## Reuse the assembly as a prefab

1. Right-click the assembly's root in **Hierarchy** and choose **Save as
   Prefab**. The file appears in **Assets** and the assembly becomes its
   first linked instance.
2. Select the prefab in **Assets** and choose **Place in Scene** in the
   Inspector to add another instance.
3. Select a linked child. In its **Prefab** section, click **Select
   Prefab Root** to find the instance it belongs to.
4. Use **File → Save** to keep your scene changes. Keep the prefab's
   `.prefab` file and its `.rotmeta` file together.

Next, [work with assets](assets.md).
