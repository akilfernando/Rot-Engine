-- Walks to the far side once. A gate slides across the way and back; its
-- Navigation Obstacle takes the ground under it away, so the walker goes
-- round while it is there.
local sent = false
local arrived = false

return {
    on_update = function(_, _, _, host)
        local agent = host.self:component("NavAgent")
        if not sent then
            sent = true
            agent:set_destination({ 6, 0, 0 })
        elseif not arrived and agent.status == "arrived" then
            arrived = true
            host.log(string.format("Arrived at %.1f s", host.time()))
        end
    end,
}
