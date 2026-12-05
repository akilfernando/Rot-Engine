-- Debug Draw sample: a scanner turns and casts a ray each tick. The script
-- draws the ray, a sphere where it hits, the distance beside the hit, and a
-- fading trail of earlier hits, so you can see what the ray finds.
--
-- The shapes show in the Scene and Game views during Play. Turn them off
-- with Debug Draw on the Game view. A built game draws them only when it
-- starts with --debug-draw or ROT_DEBUG_DRAW=1. Drawing never changes the
-- game: the scanner finds the same things either way.
local last_hit

return {
    properties = { range = 8, turn_speed = 0.6 },

    on_update = function(transform, properties, dt, host)
        local origin = host.self.world_transform.translation
        local angle = host.time() * properties.turn_speed
        local direction = { math.sin(angle), 0, -math.cos(angle) }
        transform.rotation[2] = -angle
        local hit = host.raycast(origin, direction, properties.range)
        if hit then
            -- Green up to the hit point, a sphere on it and the distance.
            host.debug.line(origin, hit.point, { color = { 0.2, 1, 0.3 } })
            host.debug.sphere(hit.point, 0.12, { color = { 1, 0.85, 0.2 } })
            host.debug.text(
                { hit.point[1], hit.point[2] + 0.4, hit.point[3] },
                string.format("%s %.1f", hit.object.name, hit.distance)
            )
            -- The trail: small points that stay for a second of game time
            -- and are hidden behind the crates.
            host.debug.box(hit.point, { 0.06, 0.06, 0.06 },
                { color = { 1, 0.5, 0.1 }, duration = 1, depth_test = true })
        else
            -- A miss: the whole ray in red.
            host.debug.ray(origin, {
                direction[1] * properties.range,
                0,
                direction[3] * properties.range,
            }, { color = { 1, 0.25, 0.2 } })
        end
        local hit_name = hit and hit.object.name
        if hit_name ~= last_hit then
            host.log("Scanner now sees " .. (hit_name or "nothing"))
            last_hit = hit_name
        end
    end,
}
