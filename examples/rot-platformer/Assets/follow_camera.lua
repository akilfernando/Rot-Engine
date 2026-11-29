local player
local pullback = {0, 2.6, 6.2}
local distance = math.sqrt(pullback[2] ^ 2 + pullback[3] ^ 2)
local probe = {type = "sphere", radius = 0.23}
local current_distance = distance

return {
    on_start = function(transform, properties, host)
        player = assert(host.find("player"))
    end,

    on_update = function(transform, properties, dt, host)
        -- Follow from the south so the movement keys stay aligned to the screen.
        local p = player.world_transform.translation
        local origin = {p[1], p[2] + 1.12, p[3]}
        local hit = host.shapecast(probe, origin, pullback, distance, {exclude = player})
        local available = hit and math.max(0, hit.distance - 0.07) or distance
        -- Push in immediately at obstacles. Ease out when the view clears.
        current_distance = math.min(available, current_distance + 7 * dt)
        local fraction = current_distance / distance
        transform.translation = {
            origin[1],
            origin[2] + pullback[2] * fraction,
            origin[3] + pullback[3] * fraction,
        }
        transform.rotation[1] = -math.atan(0.20 + pullback[2] * fraction, 1.05 + pullback[3] * fraction)
    end,
}
