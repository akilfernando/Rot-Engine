-- Walks along the path under the bridge and back, forever.
local stops = { { 5, 0, 0 }, { -8, 0, 0 } }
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
