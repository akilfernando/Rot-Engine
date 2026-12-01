-- Walks between two corners of the terrain, around the steep hill.
local stops = { { 22, 0, 22 }, { -24, 0, -20 } }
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
