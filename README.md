# <img src="crates/rot-editor/assets/rot-mushroom.png" alt="" width="56" align="absmiddle"> Rot Engine

Rot Engine is an open-source game engine written in Rust, with a Vulkan renderer and a native editor. Sculpt a level, give a character movement in Lua, and press **Play** to try it. You own the game logic and can build a standalone game on Linux or Windows.

You can work entirely in the editor or invite an AI app into the same scene. Ask it to add a light, adjust the result by hand, and undo either edit from the same history. [Connect an AI app through MCP](docs/guide/ai.md).

[Quickstart](#quickstart) · [Creator guide](docs/guide/README.md) · [Playable sample](examples/rot-platformer/README.md) · [Development status](docs/STATUS.md)

![Canopy Crossing running in the Rot Engine editor. The Game view shows the runner facing a trail of coins across floating islands, with the player's character controller open in the Inspector.](docs/branding/rot/canopy-crossing-editor.png)

## Quickstart

Install Git, Rust with rustup, a native C toolchain (MSVC on Windows), and a Vulkan driver. On Linux, install the development libraries for your distribution. [Install Rust](https://rust-lang.org/tools/install/) · [Ubuntu build dependencies](.github/workflows/ci.yml)

Build the editor and its matching game player, then launch the project hub.

```sh
git clone https://github.com/akilfernando/Rot-Engine.git
cd Rot-Engine
cargo build --release --locked -p rot-editor -p rot-player
cargo run --release --locked -p rot-editor
```

1. In **Projects**, choose **Open Project…** and select `examples/rot-platformer`. Canopy Crossing opens at its title screen.
2. Press **Play** in the editor toolbar, then choose **Play** on the title screen. Click inside the **Game** view, move with **WASD** or the **arrow keys**, and jump with **Space**. Follow the coins to the summit flag.
3. Press **Stop**, then open `level-1.scene.json` from **File → Open Scene…** to edit the first course. To run the game on its own, choose **File → Build and Run** and pick a new output folder.

To start your own game, choose **New Project… → Basic 3D** in the project hub. For a Linux desktop launcher, run `python3 scripts/install_local.py` from the checkout. [Getting started](docs/guide/getting-started.md) · [Build and distribute a game](docs/guide/play-and-build.md)

## Inside the editor

| What you want to do | Where to start |
| --- | --- |
| Build a world | Sculpt terrain, paint foliage, or lay out a 2D tilemap. Turn an object hierarchy into a prefab and update its instances together. [Scene authoring](docs/guide/scene.md) |
| Set the look | Import glTF or GLB models, edit PBR materials, and light them with an HDR sky or local lights. Bake a room's soft light into Light Probes or a Light Probe Volume so moving objects match it. Open the Rot Yard gallery to see how lights, shadows and fog work together. [Lighting guide](docs/guide/look.md) · [Rot Yard](examples/rot-yard/README.md) |
| Make a scene respond | Attach Lua scripts or wire events to actions in Visual Script. Canopy Crossing's moving ferry, coin pickups and checkpoints are examples you can open and change. [Lua scripting](docs/guide/scripting.md) · [Visual Script](docs/guide/visual-scripts.md) |
| Bring a character to life | Blend animation clips as a runner changes speed, or trigger footsteps when its feet touch the ground. [Animation guide](docs/guide/animation.md) · [Canopy Crossing walkthrough](examples/rot-platformer/README.md#how-the-sample-is-built) |
| Score a scene | Arrange notes and patterns in Music Composer, audition the cue, and export it as MIDI or WAV. [Music Composer](docs/guide/music.md) |

Rot Engine is in active development. Linux has been tested on hardware. Hosted Windows checks cover startup and packaged gameplay. Physical Windows GPU, controller and audio testing is still open. [Current capabilities and known gaps](docs/STATUS.md)

## Contributing

Bug reports, documentation fixes and code contributions are welcome. The contributor guide covers local checks and how to propose a change. [Contributing](CONTRIBUTING.md) · [Architecture](docs/ARCHITECTURE.md) · [Roadmap](docs/PARITY-PLAN.md)

## License

Rot Engine's original code, documentation and examples are available under your choice of the [MIT License](LICENSE-MIT) or the [Apache License 2.0](LICENSE-APACHE). Third-party code and assets retain their own licenses. [Third-party notices](THIRD_PARTY_NOTICES.txt) · [Sample asset credits](examples/rot-platformer/README.md#asset-credits)
