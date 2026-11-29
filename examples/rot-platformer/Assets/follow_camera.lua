local player
local yaw = 0
local elevation = math.atan(2.6, 6.2)
local distance = math.sqrt(2.6 ^ 2 + 6.2 ^ 2)
local current_distance = distance
local probe = {type = "sphere", radius = 0.23}

return {
    on_start = function(transform, properties, host)
        player = assert(host.find("player"))
        host.set_cursor_locked(true)
        host.set_cursor_visible(false)
    end,

    on_update = function(transform, properties, dt, host)
        local orbit_x = host.axis("look_x") + host.axis("look_stick_x") * 2.7 * dt
        local orbit_y = host.axis("look_y") + host.axis("look_stick_y") * 2.0 * dt
        yaw = (yaw - orbit_x + math.pi) % (2 * math.pi) - math.pi
        elevation = math.max(-1.2, math.min(1.3, elevation + orbit_y))
        distance = math.max(2.2, math.min(13, distance - host.axis("zoom")))

        local p = player.world_transform.translation
        local origin = {p[1], p[2] + 1.12, p[3]}
        local horizontal = distance * math.cos(elevation)
        local height = distance * math.sin(elevation)
        local pullback = {horizontal * math.sin(yaw), height, horizontal * math.cos(yaw)}
        local hit = host.shapecast(probe, origin, pullback, distance, {exclude = player, layers = {"Ground"}})
        local available = hit and math.max(0, hit.distance - 0.07) or distance
        -- Push in immediately at obstacles. Ease out when the view clears.
        current_distance = math.min(available, current_distance + 7 * dt)
        local fraction = current_distance / distance
        transform.translation = {
            origin[1] + pullback[1] * fraction,
            origin[2] + height * fraction,
            origin[3] + pullback[3] * fraction,
        }
        -- Obstacles shorten the camera arm without steering the view.
        transform.rotation[1] = -math.atan(0.20 + height, 1.05 + horizontal)
        transform.rotation[2] = yaw
    end,
}
