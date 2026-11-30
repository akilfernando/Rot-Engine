# Work with assets

Use the project’s `Assets/` folder for your original mesh, texture,
material and script files. Keep any `.rotmeta` file alongside its asset
when moving or backing up the project.

On Linux and Windows, the editor picks up external changes under
`Assets/`, including new subfolders. When moving an asset in your file
manager, move its `.rotmeta` file to match so scene references keep
working. If an edit fails to import, check the asset's error details.
The last successful import stays available while you fix the source.

## Bring in a model or texture

1. Copy a supported file into `Assets/`. Try a self-contained GLB for
   a model or a PNG, JPEG, TGA or Radiance HDR file for a texture. For glTF
   with external files, keep its buffers and textures in their locations
   relative to the model.
2. Locate the imported file in the **Assets** panel. Select it to see
   its import status and settings in the **Inspector**.
3. For a model, click **Place in Scene** in the Inspector. The model's
   objects appear in the **Hierarchy**.
4. For a color texture, check **Import Settings**. PNG, JPEG and TGA color
   textures use sRGB. HDR textures show **Base Color (Linear HDR)** and
   keep highlights above display white for **Lit** shading with **Surface HDR**.
   To use TGA transparency in a material, export straight alpha and set the
   material's alpha mode to **Mask** or **Blend**.
5. If import fails, select the file and read **Error Details**. Repair or
   replace the source at the same path, then use **Asset Actions →
   Reimport** to retry.

Tab to an asset tile to see its full filename, type and project path. For
an imported model mesh, **Mesh Renderer → Geometry** shows the model file
and node name. Hover over a shortened name to read it in full. **Reveal in
Assets** selects the model file.

## Make and assign a material

1. Choose **Assets → Create → Material…**. Enter a name such as
   **Paint** and click **Create**. Rot saves a `.material.json` file.
2. Select the new material file and click **Edit Material…** in its
   Inspector. In **PBR (Standard)**, use **Base Color Map** to pick
   your imported texture. **Metallic** and **Roughness** set the surface response.
3. Click **Done**. Select **Cube** in **Hierarchy** and choose the new
   material under **Mesh Renderer → Material**. Inspect the result in
   **Lit** shading with [Surface HDR](look.md) enabled.
4. Assign the same file to another renderer to share its appearance.
   Edits to a shared material affect the renderers that use it.
5. Select **File → Save** to save the scene's material assignment.

A compatible GLB can bring in its own materials. Look in **Import Warnings**
when a model's textures or finish differ from the source.

Next, [set the look](look.md).
