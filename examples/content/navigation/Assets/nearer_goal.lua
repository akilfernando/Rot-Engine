-- Asks how far each goal is to walk, then goes to the nearer one.
-- The wall makes the east goal the longer walk even though it is closer in
-- a straight line. The mud patch costs more to cross, so the walker goes
-- round it.
local goals = {
    { name = "east", point = { 6, 0, -6 } },
    { name = "north", point = { -6, 0, 7 } },
}
local chosen = nil

return {
    on_update = function(_, _, _, host)
        if chosen then
            return
        end
        -- Path queries need the ground, which is ready from the first tick.
        local here = host.self.transform.translation
        local best, best_length = nil, nil
        for _, goal in ipairs(goals) do
            if host.nav.reachable(here, goal.point) then
                local path = host.nav.path(here, goal.point)
                if path and path.status == "complete"
                    and (best == nil or path.length < best_length) then
                    best, best_length = goal, path.length
                end
            end
        end
        if best then
            chosen = best.name
            host.log(string.format("Walking to %s, %.1f units away", best.name, best_length))
            host.self:component("NavAgent"):set_destination(best.point)
        end
    end,
}
