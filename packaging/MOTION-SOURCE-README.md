# Your standalone Motion Lab workspace

Run the commands from the root of the exported folder. It includes
the application, shared engine crates, patches, licenses and packaging tools.
On a fresh machine, install the Rust version in `rust-toolchain.toml` and a
C compiler and linker for the bundled Lua runtime. Run `cargo fetch --locked`
once to cache the registry dependencies. The commands below then work offline.

On Ubuntu, the Linux build uses `pkg-config`, `libwayland-dev`,
`libxkbcommon-dev`, `libxcb-shape0-dev`, `libxcb-xfixes0-dev`, `libvulkan-dev`,
`libasound2-dev` and `libudev-dev`. The windowed demo needs a Vulkan driver.

The first command runs ten ticks without opening a window. The second opens
the demo. The third runs the saved scene without a window.

```sh
cargo run --locked --offline -p rot-motion-lab -- --generic-demo --headless --ticks 10
cargo run --locked --offline -p rot-motion-lab -- --generic-demo
cargo run --locked --offline -p rot-motion-lab -- --scene examples/motion-lab/resources/generic.scene.json --headless
```

Check all default targets, compile the tests and run them.

```sh
cargo check --locked --offline --workspace --all-targets
cargo test --locked --offline --workspace --no-run
cargo test --locked --offline --workspace --no-fail-fast
```

The tests load scenes, project settings, models, audio and reference files
from this folder. Keep the directory structure and hidden files intact when
moving it. For example, the chase camera reads its controls from
`examples/content/chase-camera/.rot-project.json`. The other example folders
hold selected test inputs. Motion Lab is the complete application in this kit.

To change the motion, edit the Lua properties in the Rot Engine editor,
save the scene and run the `--scene` command again. The runtime keeps its
own copy of the transforms. To run a packaged creation, pass
`--creation path/to/app.json`. Run `--help` to see the available options.

Use the following commands to build and package with local paths remapped.

```sh
CFLAGS="-ffile-prefix-map=$PWD=/rot-source -ffile-prefix-map=$HOME=/rot-build" RUSTFLAGS="--remap-path-prefix=$PWD=/rot-source --remap-path-prefix=$HOME=/rot-build -C debuginfo=0" cargo build --locked --offline --release -p rot-motion-lab
python3 scripts/package_app.py --app motion-lab --output /tmp/my-motion-lab.tar.gz
```

Choose a fresh output. The binary package includes the owned scene
`generic.scene.json`, active dependency notices and ELF requirements. It is a local Linux
x86_64 development artifact; no broad platform/ABI support is promised. Use `rot-motion-lab --help` for options and review the included licenses.
