Rot Engine Motion Lab — Linux x86_64 development package

Extract the complete archive into a fresh directory. Open a terminal in the
rot-motion-lab folder. The sample uses Lua to move two objects at different
speeds. Compare their positions in the running scene.

Run the demo or open the supplied scene
  ./rot-motion-lab --generic-demo --headless --ticks 10
  ./rot-motion-lab --generic-demo
  ./rot-motion-lab --scene resources/generic.scene.json --headless --ticks 10
  ./rot-motion-lab --scene resources/generic.scene.json --headless --speed 2
  ./rot-motion-lab --help

Use --generic-demo for the built-in example or --scene for a saved scene.
The window starts paused. Choose Reset to check the scene, then Run/Pause
or Step to advance it. With --headless, compare the authored and runtime
transforms in the JSON output. A speed override changes only the running
copy. You can edit the Lua properties in Rot Engine, save the scene and
open it again here.

Use --creation PATH to run a packaged creation with its own app.json.
Without an explicit scene or demo, Motion Lab looks for app.json beside
the executable.

This private development build needs the Linux x86_64 loader, glibc and
shared libraries listed in manifest.json. To use the window, you also need
Wayland or X11 and a Vulkan driver. Motion Lab includes its Lua interpreter.

Rot Engine and the sample are available under MIT or Apache-2.0 at your
option. See LICENSE-MIT and LICENSE-APACHE. THIRD_PARTY_NOTICES.txt covers
the locked workspace. SUPPLEMENTAL_NOTICES.txt and LICENSE-SOURCES.json
cover the selected dependencies and component credits. See manifest.json
for the selected packages, ELF requirements and payload hashes.
