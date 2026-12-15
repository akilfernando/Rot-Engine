-- Slide the block from side to side across the hall, fastest as it passes
-- the middle and still at each end, so motion blur shows and fades while
-- the camera holds still.
return {
    properties = { swing = 1.8, speed = 3 },
    on_update = function(transform, properties, _, host)
        transform.translation[1] = properties.swing * math.sin(host.time() * properties.speed)
        host.self:set_transform(transform)
    end,
}
