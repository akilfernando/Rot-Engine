# Loading Screen

Open `loading.scene.json` as a project and press **Play**. The **Loader**
script starts loading the Level with `host.load_scene_async` and asks it to
wait. The bar fills and the text counts up while the screen keeps running,
then the text says **Ready**. Choose **Continue**, or press Enter or the
controller's south button, to switch. Pressing it earlier switches as soon as
the Level is ready. The Level shows how many ticks the loading screen ran,
read from `host.globals` at the switch.

In the editor and in a headless run, the Level is ready six ticks after the
call. A built game prepares it on another thread, so the bar moves as each
stage finishes and how long that takes depends on the machine.
