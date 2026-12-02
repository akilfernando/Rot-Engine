# Bridge Delivery

Open `loading-docks.scene.json` as a project and press Play. Click **Call
Carrier** or press **Space** (south on a gamepad). The carrier leaves
Dispatch, jumps the missing span and delivers its parcel at Receiving.
The parcel appears on the receiving stand under a green beacon.

Click **Send Back** or press **R** (east on a gamepad) after delivery.
The bridge initially allows travel only from Dispatch to Receiving. Stop,
select **Broken Bridge Link**, and enable **Bidirectional** in its
**Navigation Link** component. In the next Play session, make a delivery
and send the carrier back to reload at Dispatch. The carrier’s status light
turns red when it has no route.

The carrier uses the ordinary Lua `NavAgent:set_destination` API for
both trips. The endpoints are 4 m apart, the agent moves at 2 m/s, and
the arc rises 1 m above the endpoints. From takeoff at X = −2 m, the
carrier should reach X = −1 m after half a second, the apex at X = 0 m
after one second, and land at X = 2 m after two seconds.
