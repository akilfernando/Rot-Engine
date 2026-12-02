# Signal Run

Open [Signal Run](signal-run.scene.json). An amber service cart carries a
parcel past a mint signal. The 6.5-second sequence uses built-in meshes and
plays as soon as the scene starts in Play or a build.

Select **Director** and choose **Open in Timeline** in the Inspector. Scrub the
ruler to see the directed shot in **Game**. Keep **Scene** open to frame the
set and select either camera while the Timeline stays on the Director.

| Sequence time | Shot |
| ---: | --- |
| 0.50 s | Wide view of the platform and cart |
| 2.00 s | Tracking shot beside the cab after the hard cut at 1.25 s |
| 4.00 s | Halfway from the moving Tracking Camera to the Wide Camera |
| 5.25 s | Wide view of the cart approaching the service booth |

The blend starts at 3.25 s and lasts 1.5 s. Drag that diamond earlier in the
**Camera Cuts** row to bring the wide view back sooner. Undo restores the
original time. Save the scene and choose **Play** or **Build and Run** to
watch the edited sequence.

For a connected client, use `rot_tools` to describe
`scene_timeline_shot_inspect`. Inspect `director` and `arrival-timeline` at
any time to get the camera IDs, blend weight and pose. Use the ordinary
`scene_components_edit` replacement to change a cut.
