# Standalone application and development distribution

Updated 2026-12-03. Creator-owned saved scenes use the [shared editor/MCP creator workflow](guide/play-and-build.md), with a once-prepared runtime template and no per-creation Cargo; that is the ordinary game-folder export.

This page covers the bounded Linux x86_64 development workflow for exporting the Motion Lab example as an editable source workspace and packaging a built copy. It is not a public binary release or supported OS/GPU matrix. The shared kit is `crates/rot-app`. Motion Lab is the only exportable example and the default `--app motion-lab`; the former Yard example and its `--app yard` selector no longer exist.
Motion Lab owns its scene and UI. The kit supplies bounded ticking, lifecycle,
read-only resource access and the shared Vulkan host. Editor and MCP are
independent authoring tools, not runtime prerequisites.

A creator's game can also be built without the editor window:
`rot-editor --build <project folder> --out <destination> [--format
folder|archive] [--json]` runs the Build dialog's capture, staging and
publication on the project's saved files, prints what it made, and exits 0 on
success, 2 on bad arguments, 3 when the project or a scene can't be read, 4
when the destination exists or can't be written, and 5 when `rot-player` is
missing beside the editor. See
[Build from the command line](guide/play-and-build.md#build-from-the-command-line).

## Export Motion Lab as an editable workspace

From a checkout with the pinned Rust toolchain and cached registry dependencies:

```sh
python3 scripts/new_app.py ~/my-motion-lab
cd ~/my-motion-lab
cargo check --locked --offline -p rot-motion-lab
cargo run --locked --offline -p rot-motion-lab -- --generic-demo --headless --ticks 10
cargo test --locked --offline --workspace --no-run
cargo run --locked --offline -p rot-motion-lab -- --generic-demo
```

The headless demo prints JSON for ten fixed ticks and opens no window; the
last command opens the native viewer. Choose a new directory outside the
checkout (the checkout's ignored `target/` directory is also accepted, for
checks); an existing destination is never overwritten. Edit
`examples/motion-lab/src`, then rebuild.

The export contains Motion Lab, the shared kit crates (`rot-app`,
`rot-assets`, `rot-scene`, `rot-render`, `rot-support`) and the Lua backend
`rot-behavior`, with their source and tests; the pinned toolchain; a
normalized lockfile; the patched vendored crates Rot's root manifest
overrides (`third_party/wgpu-hal` and `third_party/egui-winit`, each with its
licences and `ROT-PATCH.md`) and the reviewed mlua source/patch; the owned
resource `generic.scene.json`; the binary packager and its dependency-notice
helper; Rot's licences, the full third-party notice bundle and the checked-in
licence supplements. `rot-app` calls Rot-only egui-winit input and cursor
functions, so the kit patches egui-winit exactly as the checkout does; the
registry crate would not compile.

The kit's test targets embed some files from outside those crates with
`include_str!`/`include_bytes!` (sample scenes, glTF and audio fixtures, the
Tony McMapface LUT with its MIT licence, Kenney CC0 platformer assets with
their credits README, and `docs/LUA-API.md`). `scripts/new_app.py` lists each
one in `TEST_INPUTS` and copies them at their original relative paths. The
export refuses to publish a kit in which any compile-time include or
`#[path]` module does not resolve inside the kit. Fourteen tests read
whole example projects or generated docs at run time and are not
self-contained in a kit: three `rot-assets` visual-script tests
(`examples/content/visual-script`, `docs/VISUAL-SCRIPT.md`), five
`rot-assets` `music_composer` tests (Harbor Bell), two `rot-behavior`
`nav_preview` tests and `canopy_animation` (content and platformer
projects), and three `rot-render` tests (Rot Yard gallery, Belt Crossing,
SDR fixtures). Those projects are not exported, so `cargo test` in a kit
reports those 14 failures while every test target compiles and the rest
pass (checked 2026-12-03).

The export uses explicit file lists and source extensions; it does not copy
repository history, editor/MCP/player crates, `.env`, build output, authored
caches/locks, user configuration or arbitrary project files. Symlinks are
rejected. Staging occurs beside the destination; Linux
`renameat2(RENAME_NOREPLACE)` publishes the complete tree atomically and
refuses overwrite races. A failure leaves no partial project. The source
manifest records export-time hashes, excluding itself; creator edits
intentionally invalidate those original hashes. This is a deliberate export
allowlist, not a universal secret detector for arbitrary source edits.

All engine path dependencies and `[patch.crates-io]` overrides are relative
inside the generated workspace; there is no dependency on the original
checkout. Registry dependencies are **not** vendored. A fresh machine needs
registry access to fetch the locked packages and to install the pinned
toolchain; `--offline` works with those prerequisites already cached. Cargo
metadata runs offline during generation to reduce the copied lockfile to this
workspace without updating selected versions. An unavailable cached
dependency fails the export visibly. Lua is bundled at build time; a C
compiler/linker is needed, but system Lua is not. Native desktop/GPU
requirements still apply.

mlua's ignored development `Cargo.lock` is not exported or required; the
exported workspace's root lock controls selected dependency versions. The
generic mode reads Scene snapshots, leaving source/history authoring to the
generic editor. `--app` is an explicit known-example selector, not an
arbitrary filesystem/package upload. Source manifests identify the selected
application; binary manifests and archive roots use the same identity.

## Package the built application

Build with local Rust and bundled-C compiler paths remapped before creating an
archive, then run the packaged copy from an unrelated directory:

```sh
CFLAGS="-ffile-prefix-map=$PWD=/rot-source -ffile-prefix-map=$HOME=/rot-build" RUSTFLAGS="--remap-path-prefix=$PWD=/rot-source --remap-path-prefix=$HOME=/rot-build -C debuginfo=0" cargo build --locked --offline --release -p rot-motion-lab
python3 scripts/package_app.py --output ~/rot-motion-lab-linux-x86_64.tar.gz
mkdir ~/relocated-motion-lab
tar -xzf ~/rot-motion-lab-linux-x86_64.tar.gz -C ~/relocated-motion-lab
cd ~
~/relocated-motion-lab/rot-motion-lab/rot-motion-lab --generic-demo --headless --ticks 10
```

Its payload contains the owned `resources/generic.scene.json`, the
application-specific README and active backend notices. Use `--generic-demo`
or `--scene resources/generic.scene.json`; no checkout/editor is a runtime
prerequisite. The original no-argument/`--script`/`--project` modes remain the
separate legacy experiment.

`--binary PATH` selects a different built executable. The packager requires a
regular executable Linux x86_64 ELF, rejects binary bytes containing the current
checkout/home prefix and rejects ELF RPATH/RUNPATH pending explicit review.
This catches the current developer-path leakage; it does not claim to scan all
possible credentials or compile paths. The remapped prefix is a diagnostic
source label, not a filesystem runtime dependency. Release builds retain Rust
panic/error behavior while omitting compiler debuginfo.

The archive contains only the executable, the owned resource, a runtime
README, original Rot Engine licenses, readable dependency notices and
supplemental provenance, and a JSON manifest. The resource is read-only; no
project cache, editor or MCP is required.

The manifest records SHA-256/lengths of all other payload files, application,
target, selected normal/build dependency inventory, ELF `DT_NEEDED` libraries,
interpreter and required GLIBC symbol versions. Build dependencies and
procedural macros are conservatively retained in the notice inventory; it is
not a claim that every listed package is linked into the executable. Selection
uses `cargo tree -p rot-yard --target x86_64-unknown-linux-gnu --edges
normal,build` joined to locked metadata, avoiding feature unification with
unrelated workspace members. Metadata/cache paths are never serialized.

The destination archive is never overwritten, including dangling symlinks.
The tar payload uses regular files, safe relative names, fixed modes and
normalized member ownership/timestamps. A complete temporary archive is
published by an atomic no-replace hard link on the destination filesystem;
failure removes staging. The gzip wrapper is not promised byte-reproducible.

## System prerequisites and limits

The emitted manifest is authoritative for that executable's ELF requirements.
The compatible Linux x86_64 loader, GLIBC and shared libraries must already be
installed, including for headless execution because ELF loading occurs before
`main`. Native mode additionally needs a working Wayland or X11 session,
Vulkan loader and Vulkan-capable GPU/driver. Dynamically loaded desktop/GPU
components are not fully described by `DT_NEEDED`; no system libraries or GPU
drivers are bundled. `readelf` inspection plus relocated execution establishes
the tested host's requirements, not a minimum distribution version or portable
Linux ABI guarantee. Windows, macOS, other Linux distributions and another GPU
class remain unverified.

The actual2026-11-04 release artifact requires interpreter
`/lib64/ld-linux-x86-64.so.2`, `ld-linux-x86-64.so.2`, `libc.so.6`,
`libgcc_s.so.1` and `libm.so.6`. Its highest required GLIBC symbol version is
**2.44**, matching the tested host's GNU libc2.44; an older GLIBC runtime cannot
be assumed compatible. `ldd` resolved all listed dependencies on this host.
Building against an older supported baseline and testing its native libraries
is future distribution work, rather than a property of this artifact.

## Notices and source provenance

Original engine/example source and owned resources use MIT OR Apache-2.0.
Dependencies retain their own terms. `THIRD_PARTY_NOTICES.txt` preserves the
full locked-workspace texts, including optional/platform-specific packages.
That inventory's missing-readable-text count is not itself a redistribution
pass. The binary packager independently requires a readable source license or
checked supplemental text for every selected Linux normal/build dependency;
missing coverage fails packaging. The extra `SUPPLEMENTAL_NOTICES.txt` also
includes the actual selected dependency source texts to avoid relying on a
stale all-workspace file. Source exports preserve both the original full bundle
and checked-in supplements; this does not resolve all other-platform gaps.

[`packaging/license-sources.json`](../packaging/license-sources.json) records
upstream URLs, versions, access date2026-11-04 and SHA-256 for preserved files
under `packaging/licenses/`. On 2026-12-03 the Motion Lab binary packager
still refuses two selected dependencies with no readable licence text in
the published crate or a checked supplement: gilrs-core 0.6.8 and
rapier3d-f64 0.36.1. Their texts must be retrieved from the recorded
upstream commits before Motion Lab can be packaged.
Supplemental coverage: AccessKit0.25.2 and its
Linux common/consumer/unix/winit versions, egui family0.37.0, profiling and
profiling-procmacros1.0.18 (same upstream commit),
and spirv0.4.0+sdk-1.4.341.0. Sources use the package's published VCS commit
when available. The egui-family published commit7c0b404 could not be retrieved;
those texts use the exact upstream0.37.0 release tag, peeled commit841a328.
eframe's published commit3c6eb826 is available and preserved independently.
This source distinction is recorded rather than asserting unavailable commit
verification. AccessKit's Chromium attribution is retained alongside both
licenses. The full HAL source and both original licenses remain in source
exports; the binary notice bundle includes its source notices.

## Verification and handoff

`python3 -m unittest discover -s scripts/tests -p test_package_app.py -v`
passed5 boundary tests in0.132s on2026-11-04. Unique risks covered: real ELF
archive/executable relocation and hashes; source allowlist/private-file
exclusion with relative engine/patch paths; overwrite/symlink/failure atomicity;
missing/corrupt readable notices; and dev-only dependency exclusion. The real
ELF fixture uses the host's `true`, so it proves packaging mechanics, not Yard
behavior or GPU rendering. Actual source export to
`/tmp/rot-m7-template-ready` succeeded with136files and offline Cargo metadata
(four unused GLES source shaders were appended after the initial132-file export
to preserve complete HAL source; Vulkan build inputs were unchanged);
the reduced lockfile contains no editor/MCP/viewer/CLI workspace packages.

The initial remapped release package was created in3.08s at
`/tmp/rot-m7-evidence/rot-yard-linux-x86_64.tar.gz` (about8.1MiB compressed,
25MiB executable); SHA-256
`e7a1c239d4e03dc975fd45d06769991bcc69f904ef8499695d1230705c04609f`.
It includes8payload files plus the manifest and248external normal/build
dependency versions. All selected readable notices and supplemental checksums
passed; no checkout/home prefix was found by the packager's binary check.

After extraction under `/tmp/rot-m7-relocated`, eight real release checks
passed from unrelated cwd `/tmp`, with display/runtime environment variables
removed: default headless20delivered at tick10; capacity3 gives24at tick8;
zero ticks; invalid capacity; unknown option; missing-resource error; resource
restoration; and subsequent default-resource recovery. Resources were0444 in
a0555directory; all package file hashes/paths stayed unchanged, with no cache
created. `readelf`/`ldd` prerequisites above came from this exact executable.
Raw captures are local `/tmp/rot-m7-evidence/{packaging-headless.json,ldd.txt,elf-*.txt}`.

The final keyboard-focus verification and production `Host::route_keyboard`
extraction changed kit source after that artifact. A fresh136-file source export
at `/tmp/rot-m7-source-final` and final remapped executable package were
created together in3.01s. The current artifact is
`/tmp/rot-m7-evidence/rot-yard-linux-x86_64-final.tar.gz`,8,456,509bytes
compressed with a26,037,888-byte executable; SHA-256
`0438291f9f591d2506bfa865f87d67201efa254183e2b311f91bcaac9ea3c708`.
It supersedes the initial package for final-state acceptance and preserves the
same8payload files plus manifest and248external normal/build notice versions.

All eight relocation/headless/error/recovery checks above were rerun against
`/tmp/rot-m7-relocated-final/rot-yard/rot-yard` from `/tmp`, again with
desktop/runtime environment variables removed and resources0444 in a0555
directory. They passed, including20at tick10,24at tick8 with capacity3,
missing-resource failure and subsequent restoration; package hashes/paths
remained unchanged. All nine archive members were regular safe relative files,
with no current checkout/home prefix in any payload. Fresh `readelf`/`ldd`
results confirmed the same GLIBC2.44/interpreter/library requirements.
Final raw captures are
`/tmp/rot-m7-evidence/{packaging-headless-final.json,ldd-final.txt,elf-*-final.txt}`.
Unchanged distribution-script fixture evidence above was reused.

Independent creator edit/rebuild and native release validation belong in the
M7 evidence/status handoff. The package mechanics/source export alone do not
establish GPU or experienced-human usability acceptance. No public binary release
was published.

## Motion Lab notice supplement

The first independent Motion Lab package attempt correctly refused missing readable `rhai_codegen3.3.0` license text. Its registry metadata declares MIT OR Apache-2.0 and records upstream commit `aaf90906bfa7eae090fc236b8572a67528cab3ed` with `dirty=true`. The exact upstream [MIT](https://raw.githubusercontent.com/rhaiscript/rhai/aaf90906bfa7eae090fc236b8572a67528cab3ed/LICENSE-MIT.txt) and [Apache](https://raw.githubusercontent.com/rhaiscript/rhai/aaf90906bfa7eae090fc236b8572a67528cab3ed/LICENSE-APACHE.txt) payloads were retained in packaging supplements on2026-11-04, with hashes and that provenance caveat. The cached Rhai1.27.0 at the same commit has matching text with CRLF endings; the initial raw-byte equality check failed on those line endings, then normalized-text comparison passed while the stored upstream payloads remained unchanged. No clean codegen publication tree is inferred. The actual missing-package notice check now passes; package relocation acceptance remains separately recorded.

### Kinematic move-and-slide capability

An export containing Lua API7 requires a kit advertising
`kinematic_move_and_slide`. This includes API7 sources retained only in
Undo/Redo. The exporter refuses an older kit before staging. Scenes
without API7 retain their existing kit requirements, including the
separate `repeatable_play_checks` capability when a saved case is present.
The capability adds no resources and retains Descriptor5.

### One-shot WAV export

Sound-bearing scenes use Descriptor6 and a kit with `one_shot_audio`.
The exported WAV closure includes sound IDs retained by authored Undo
or Redo. The editor and copied helper check compatibility before
publication. Packages without Sound properties keep the existing
descriptor selection. Old kits can still package their compatible
no-audio content.

The Linux audio-enabled editor and Motion Lab build use ALSA development
headers, as listed in the Linux CI prerequisites. The compiled runtime
links `libasound.so.2`. Playback was qualified on PipeWire through
PulseAudio using float PCM; isolated headless replay and saved checks
leave the device closed. `ROT_AUDIO_DEVICE` optionally selects an
exact PulseAudio output description for the launched process.
