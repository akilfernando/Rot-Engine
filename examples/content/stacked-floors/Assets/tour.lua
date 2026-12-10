-- Crosses the bridge, comes down the far side and climbs the ramp to the
-- upper floor. The height of each stop chooses the floor: Y 3 is the
-- bridge deck and the upper floor, Y 0 is the ground.
local stops = { { 0, 3, 0 }, { 0, 0, 14 }, { 10, 3, 8 } }
local next_stop = 1
return {
    on_start = function(_, _, host)
        host.self:component("NavAgent"):set_destination(stops[next_stop])
    end,
    on_update = function(_, _, _, host)
        local agent = host.self:component("NavAgent")
        if agent.status == "arrived" and next_stop < #stops then
            next_stop = next_stop + 1
            agent:set_destination(stops[next_stop])
        end
    end,
}
