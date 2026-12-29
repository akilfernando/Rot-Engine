-- Walks from one side of the hole to the other and back.
local stops = { { 15, 0, -4 }, { 0, 0, -4 } }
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
