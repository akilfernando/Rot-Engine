# Modular Kit

Open [Modular Kit](kit.scene.json). A walled market square is built from
432 pieces: floors, walls, pillars, beams, roofs, stairs, crates, barrels
and more. Sixteen different meshes in `Assets/Kit` share one palette
texture and one material, **Kit Palette**, the way a modular kit is used.

Every piece's **Mesh Renderer** has **Static** ticked. Static marks
scenery that does not move. **Tools → Bake Lighting** stores the sun's
bounce at every vertex of the pieces. The square has no sky, so its even
ambient light stays as it is.

Turn on **Stats** in the Scene view to see the draw calls. Each mesh is
one draw however many pieces use it, so the square draws in 16 scene
draws plus its shadow draws.

The scene is a workload for measuring draw calls and frame time. The
benchmark registers the assets in the folder it reads, so run it on a
copy:

    mkdir -p target/tmp && cp -r examples/content/modular-kit target/tmp/
    cargo run --locked --release -p rot-render -- --benchmark --scene target/tmp/modular-kit/kit.scene.json

`make_kit.py` builds the meshes, the palette, their sidecars and the scene
with the Python standard library. Change a piece or the layout there and
run it again.
