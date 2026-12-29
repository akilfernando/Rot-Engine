-- Slides the platform to and fro in the host's game. Net Sync shows it in
-- the others a moment later, so there it is at another place: a player who
-- walks against it may be corrected by the host.
local time = 0

return {
    properties = { reach = 4.0, seconds = 8.0 },

    on_update = function(transform, props, dt, host)
        if host.net.is_owner(host.self) then
            time = time + dt
            transform.translation[1] = props.reach * math.sin(2 * math.pi * time / props.seconds)
        end
    end,
}
