# P5B-AI-PLAY-CHECK-REFRESH

## Creator outcome

After saving an edit that makes a Play Check out of date, the creator
can review an app's request to refresh the saved check. Confirming the
refresh keeps its name, recorded inputs and expectations. The app
can then run the same check and report its result.

## Facts

- The stock adapter exposes play_check_inspect, play_check_start and
  play_check_cancel through rot_tools. None refreshes the saved check.
- Play Checks can capture the current saved scene into an editable
  check. The save worker recomputes dependencies and compares the old
  sidecar before publishing the proposed case.
- AI Connection already reviews exact scene and Build requests from an
  approved app. A creator can review after the app finishes its turn.
  Explicit project disconnect or revoked access withdraws the request.
- Start with the current saved single-scene check. Room-load checks
  have separate route and destination pins.

## Steps

1. In a disposable Rot Yard project, show that an ordinary saved
   Inspector edit makes its existing check stale. Record the case name,
   input frames and expectations before changing the scene.
2. Add a discoverable refresh request through rot_tools. Pin the
   approved app, the saved scene and current asset revision, and the
   exact existing sidecar. Prepare the replacement identity through
   the Play Check worker and keep the request read-only until review.
   Reject a busy or edited draft and a room-load case.
3. In AI Connection, show the saved check's name and which identities
   changed. Let the creator confirm or dismiss. Reuse the existing
   guarded save path. Recheck the active request and its pinned inputs
   before starting publication. Give the app the outcome through the
   existing Play Check inspection flow.
4. On Linux and Windows, use the stock adapter to request the refresh,
   dismiss once without writes, then approve and replay. Verify the
   same input frames and expectations, a fresh receipt for the new
   scene, and unchanged authored scene bytes during the refresh.
   Check that an edited sidecar, a changed scene or assets, a dirty
   draft, and explicit project disconnect prevent stale approval.
   Verify that an ordinary end of the app turn keeps the review visible.

## Done when

Both hosted checks and the local gate pass. A native editor and stock
adapter complete the reviewed round trip. The existing manual refresh
continues to work. The advertised tool list remains within its cap.
