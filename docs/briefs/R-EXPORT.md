# Ship a self-contained editable Motion Lab kit

**Outcome.** A developer can extract Motion Lab to a fresh directory, compile it and run its headless demo with the exported lock file.

**Facts at `4feeb7c3`.** [new_app.py](../../scripts/new_app.py) emits the wgpu-hal patch. The [root manifest](../../Cargo.toml) also patches egui-winit. [rot-app](../../crates/rot-app/src/native_actions.rs) uses Rot-specific APIs absent from the registry crate chosen by an exported, normalized lock. Exported tests reference omitted files including docs/LUA-API.md, tone.ogg and sample scenes. [The distribution guide](../DISTRIBUTION.md) still names Yard as the default.

1. Fix the generated manifest and copied files together. Include the patched source, required compile-time fixtures and applicable redistribution texts. Use the existing curated export boundary.
2. Add a normal lock-normalized export regression. Use offline Cargo metadata to verify that egui-winit resolves inside the extracted kit. Ensure runtime and test includes resolve after relocation. Correct the documented default and commands.
3. From the extracted directory with the original checkout unavailable, run locked Cargo check for rot-motion-lab, compile workspace tests, and run the documented generic headless demo for ten ticks. Run the existing packaging tests and gate. Record which checks run in CI.

**Sample.** The exported Motion Lab itself is the acceptance project. Preserve ordinary game-folder export.
