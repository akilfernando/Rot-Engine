# Snow Storm

Open `storm.scene.json` and press **Play**. Snow fills the air around a lamp
among pines. After eight seconds 360,000 flakes are falling at once.

Select **Snow Storm**. In its **Particle System**, open **Main**:

- **Simulate on GPU** is on, so the graphics card moves the flakes and the
  game only counts them. The Inspector names each setting it leaves out.
- **Max Particles** is 400,000. A flake counts toward it for its whole
  **Start Lifetime**.

`Assets/storm.lua` makes the storm: each tick it emits
**flakes_a_second** times the length of the tick. The flakes drift in the
scene's **Wind** and in the system's own **Noise**.

`make_storm.py` writes the scene.
