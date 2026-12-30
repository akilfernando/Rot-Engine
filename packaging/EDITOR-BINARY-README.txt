Rot Engine Editor — private Linux x86-64 candidate

Extract the entire archive into a directory you can write to:

  tar -xzf rot-engine-linux-x86_64.tar.gz
  cd rot-engine
  ./rot-editor --scene examples/button-counter/counter.scene.json

You can also launch ./rot-editor, choose Open Project, then use Browse
to select the examples/button-counter folder and click Open. You can
enter the absolute folder path in Location instead. The folder opens
its configured Startup Scene, counter.scene.json. To open a specific
scene directly, use File → Open Scene or enter its absolute file path in
Location. Keep rot-editor, rot-player and rot-mcp side by side. When
launching from another working directory, use absolute paths to the
editor and scene.
You can edit the extracted example in place or copy its entire folder,
including .rot-project.json and Assets, to a new project location.

Requirements

Use Ubuntu 24.04 x86-64 or a compatible system with glibc 2.39 or newer,
the shared libraries in manifest.json and a Wayland or X11 session. The
editor and built games need a Vulkan loader and a working Vulkan driver for
your hardware. On Ubuntu the additional direct libraries are supplied by
libgcc-s1, libasound2t64 and libudev1. The Vulkan loader is in libvulkan1.
Window system libraries and the graphics driver come from your system. You
can edit and build from this archive without a source checkout or Rust
toolchain. Skip AI setup to work independently. To connect an app later,
use Connect an AI App or register the absolute path to the included rot-mcp
as a stdio server and approve its request in Rot.

Keep progress across updates

New projects and examples have a Game ID. Include .rot-project.json
when you copy, move or back up the project. Keep the ID for updates.
For a different game made from a copy, use Edit > Project Settings >
Project > Change Game ID > Create Separate Game ID. Previous saves stay
on disk.

If an older project has no ID, choose Set Game ID before building.
To keep previous saves, enter the exact project folder name used to
build the old game and choose Keep Previous Saves. Games using that
name share saves and settings. Choose Create Separate Game ID for a
fresh start.

Try Button Counter

1. Click Play and press Space three times. Wait for Tally to open. Console
   should show the carried count of 3 and Marker kept at 2.00.
2. Stop Play. Select Marker in the Hierarchy. In Inspector, change Transform
   Position Y from 0.5 to 1.0, press Enter and save with Ctrl+S. Play and
   press Space three times again. The Marker should finish at 2.50 in Tally.
3. Stop Play and choose File → Build. Choose Folder and a new destination,
   then click Build. Both sample scenes are already listed in Scenes in Build.
   Open the finished build folder and run ./application from a terminal.
   Press Space three times again. The player prints script messages and
   the path to the game's log. Move the entire folder to relocate the game.
   The same build is available from the command line:

     ./rot-editor --build examples/button-counter --out ./button-counter-build

See examples/button-counter/README.md for the Visual Scripts and Marker.

License files

Rot Engine source and the sample are available under MIT or Apache-2.0,
at your option. LICENSE-MIT, LICENSE-APACHE, THIRD_PARTY_NOTICES.txt and
SUPPLEMENTAL_NOTICES.txt carry the license and notice texts.
THIRD_PARTY_NOTICES.txt covers the locked workspace. For the dependencies
selected in this Linux kit and components outside Cargo, see
SUPPLEMENTAL_NOTICES.txt and its source index, LICENSE-SOURCES.json.
manifest.json lists the selected dependencies, each executable's ELF
requirements and hashes of the payload files.

Keep LICENSE-MIT, LICENSE-APACHE and THIRD_PARTY_NOTICES.txt in games
you share. Build writes these files even when the editor is offline. The
game's own notice file covers the player on Linux and Windows. Add the
credits and license texts for your game content separately.

Build this archive from source

Use a fresh Ubuntu 24.04 x86-64 build environment and a dedicated build home.
Install the pinned Rust toolchain from rust-toolchain.toml with rustup, plus
Python 3, binutils, build-essential, pkg-config, libwayland-dev,
libxkbcommon-dev, libxcb-shape0-dev, libxcb-xfixes0-dev, libvulkan-dev,
libasound2-dev and libudev-dev. Use a checkout path without spaces and keep
the Cargo and rustup caches under the build home. From the checkout root:

  checkout=$(pwd -P)
  target=x86_64-unknown-linux-gnu
  cargo fetch --locked --target "$target"
  rust_paths=$(printf '%s\037%s' "--remap-path-prefix=$HOME=/rot/home" \
    "--remap-path-prefix=$checkout=/rot/source")
  c_paths="-ffile-prefix-map=$HOME=/rot/home"
  c_paths="$c_paths -ffile-prefix-map=$checkout=/rot/source"
  CARGO_ENCODED_RUSTFLAGS="$rust_paths" CFLAGS="$c_paths" \
  CARGO_PROFILE_RELEASE_DEBUG=0 CARGO_PROFILE_RELEASE_STRIP=debuginfo \
    cargo build --locked --release --target "$target" \
      -p rot-editor -p rot-player -p rot-mcp
  python3 scripts/package_editor.py --release-dir "target/$target/release" \
    --output rot-engine-linux-x86_64.tar.gz

Use the same checkout and Cargo cache for both steps. The release build
uses default features with inspection disabled. The archive path must be new.
