-- Turn the camera from side to side, fastest as it passes the middle of the
-- hall and still at each end, so motion blur shows and fades.
return {
    properties = { swing = 0.6, speed = 2 },
    on_update = function(transform, properties, _, host)
        transform.rotation[2] = properties.swing * math.sin(host.time() * properties.speed)
        host.self:set_transform(transform)
    end,
}
