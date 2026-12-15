-- Drive the buggy: W or the right trigger for throttle, S or the left
-- trigger to reverse, A and D or the left stick to steer, Space or the
-- south button to brake, Left Shift or the east button for the handbrake.
-- The engine sound's pitch follows the revs.
local car
local sound
return {
    on_start = function(_, _, host)
        car = assert(host.self:component("Vehicle"))
        sound = host.self:component("AudioSource")
    end,
    on_update = function(_, _, _, host)
        car.throttle = host.axis("throttle") - host.axis("reverse")
        car.steer = host.axis("steer")
        car.brake = host.button("brake").held and 1 or 0
        car.handbrake = host.button("handbrake").held
        if sound then
            sound:set_pitch(0.6 + car.rpm / 6500 * 1.4)
        end
    end,
}
