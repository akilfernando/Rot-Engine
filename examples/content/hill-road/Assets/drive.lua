-- Drives the car round the road: steer for a place on the path a little way
-- ahead, and go slower through the bends.
local car, path
return {
    on_start = function(_, _, host)
        car = host.self:component("Vehicle")
        path = host.find("road"):component("Path")
    end,
    on_update = function(_, _, _, host)
        local pose = host.self.transform
        local here = pose.translation
        local ahead = path:position_at(path:nearest_distance(here) + 6)
        local forward = euler.forward(pose.rotation)
        local wanted = math.atan(ahead[1] - here[1], here[3] - ahead[3])
        local turn = wanted - math.atan(forward[1], -forward[3])
        turn = math.atan(math.sin(turn), math.cos(turn))
        car.steer = turn * 1.5
        car.throttle = car.speed < 6 - 3 * math.min(1, math.abs(turn)) and 0.8 or 0
    end,
}
