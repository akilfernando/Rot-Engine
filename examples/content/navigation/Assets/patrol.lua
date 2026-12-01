-- Walks between two points on either side of the walls, forever.
local stops = { { 6, 0, 6 }, { -6, 0, -6 } }
local heading = 1
return {
    on_start = function(_, _, host)
        host.self:component("NavAgent"):set_destination(stops[heading])
    end,
    on_update = function(_, _, _, host)
        local agent = host.self:component("NavAgent")
        if agent.status == "arrived" then
            heading = 3 - heading
            agent:set_destination(stops[heading])
        end
    end,
}
