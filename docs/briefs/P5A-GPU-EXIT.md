# P5A-GPU-EXIT · Close while shaders are compiling

Lane Renderer · Size M

**Outcome.** A creator can open a game or scene and close it straight away, even when Rot has just started compiling a material. Keep compilation off the frame path while a view is in use.

**Why.** The release renderer closed with signal 11 after reporting a correct frame. The debugger showed `rot-surface-sha` in the NVIDIA SPIR-V compiler as the main thread unloaded driver code in `dlclose`. The same issue can affect a game someone has already built. In an isolated Linux desktop the exported Material Instances game exited 139 on its second short run with NVIDIA. The application wrote its frame summary first. Intel passed five runs. This failure also occurs on the parent of the draw grouping change.

**Facts.** At `5b3b55d8`, `crates/rot-render/src/material_shader.rs::SurfaceBanks::ensure` and `shadow_gpu.rs::MaskBanks::ensure` drop the new thread handle. The pending slots and the bank limits cannot prove all jobs have stopped. A job can be finishing a repaint or releasing handles after publishing, or its slot can already be gone. The private render cache in `probe_capture.rs` also uses these banks. The standalone Refresh Screen Color in `main.rs` and `screen_color.rs::ScreenColorCache` launch workers holding a full render state, which can keep the renderer itself alive. The scoped Naga compiler is already joined. In `crates/rot-editor/src/scene_editor/component_probe_bake.rs`, retiring the probe worker drops its sender, and the worker still owns the device, queue and cache. The host, editor and native preview use the returning eframe event loop.

**Do.**

1. Reproduce with a disposable copy of `examples/content/material-instances`: release `rot-render --benchmark --scene <copy>/instances.scene.json --frames 5`, no display. Check the process exit status as well as the frame report. The failure depends on timing. A private experiment waiting for just the surface jobs on destruction ran 20 times without the fault.
2. Give each detached GPU worker an owner through its actual completion. Include retired and evicted jobs, results already sent and errors. Close queues and cancel active capture before joining. Check teardown order and all renderer replacements. Avoid waiting on a thread while holding any lock it needs, joining the current thread, retaining a renderer cycle, or losing handles on a disconnected channel. No sleeps, global driver workarounds, or synchronous shader compilation in the ordinary frame path. Preserve fallback on spawn failure and the repaint path. Reap completed handles in long sessions without detaching them just because is_finished is true. Separate dropping replaced callback resources from holding the renderer write guard. Keep the test-only result promotion helper distinct from thread termination. Avoid making scene changes or Return to Hub wait for a running probe or shader.
3. Prove the lifetime with deterministic tests using channels. Exercise a worker still releasing resources after sending a result, retirement of a pending shader and shutdown of a probe worker. Keep cancellation, failed compilation, screen-color refresh, renderer replacement and probe reuse working. Run the ordinary gate and all GPU probes. Obtain independent review of the threading and GPU lifetime invariants.
4. Replay the short benchmark at least twenty times and check exit status. Repeat on Intel. Run the same exported game with the matched release player on an isolated desktop, including immediate shutdown. Check a longer run, unchanged content and a normal build. Exercise the editor through the standard silent route and test a document change and Return to Hub during a running job. Recheck Windows CI. Distinguish the player's exit from the compositor's own exit.

**Done when.** No detached thread can still be using these driver resources when the owner finishes shutdown. Shutdown succeeds under repeated short runs. Capture, shader fallback, normal drawing, and existing project behavior remain intact. Record observed close time and any remaining hardware gaps.

**Sample.** Material Instances and the existing shadow, screen-color and reflection probe tests.

**Not now.** Changing shader output, rendering quality, authored data, the graphics backend or the public project format.
