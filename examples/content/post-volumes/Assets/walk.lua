-- Walks the camera from the courtyard into the hall: one second still,
-- then three units a second until it stands well inside.
return {
    on_update = function(transform, _, _, host)
        local walked = math.max(0, host.time() - 1) * 3
        transform.translation[3] = math.max(-6, 16 - walked)
    end,
}
