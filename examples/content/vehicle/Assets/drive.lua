-- Drive the buggy: W or the right trigger for throttle, S or the left
-- trigger to reverse, A and D or the left stick to steer, Space or the
-- south button to brake.
local car
return {
    on_start = function(_, _, host)
        car = assert(host.self:component("Vehicle"))
    end,
    on_update = function(_, _, _, host)
        car.throttle = host.axis("throttle") - host.axis("reverse")
        car.steer = host.axis("steer")
        car.brake = host.button("brake").held and 1 or 0
    end,
}
