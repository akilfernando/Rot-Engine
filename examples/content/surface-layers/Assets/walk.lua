-- Walks the camera from side to side along the walls. The bricks' height
-- map and the coats' shine both show best while the view moves.
return {
    properties = {
        reach = 1.8,
        seconds = 9,
    },
    on_update = function(transform, props, _, host)
        local turn = host.time() / props.seconds * 2 * math.pi
        transform.translation[1] = props.reach * math.sin(turn)
        host.self:set_transform(transform)
    end,
}
