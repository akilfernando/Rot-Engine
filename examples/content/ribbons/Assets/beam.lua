-- Ribbons sample: the beam runs from the top of the left post to a point
-- that sweeps between the tops of the two right posts and back.
-- The Line Renderer is in world space, so its points are world positions.
local beam, near, far

local function top(host, id)
    local position = host.find(id).world_transform.translation
    return { position[1], position[2] + 1, position[3] }
end

return {
    properties = { period = 4 },

    on_start = function(_, _, host)
        beam = host.self:component("LineRenderer")
        near = top(host, "right-post")
        far = top(host, "far-post")
        beam:set_point(1, top(host, "left-post"))
    end,

    on_update = function(_, properties, _, host)
        -- 0 at the near post, 1 at the far one, easing in and out.
        local share = 0.5 - 0.5 * math.cos(2 * math.pi * host.time() / properties.period)
        beam:set_point(2, {
            near[1] + (far[1] - near[1]) * share,
            near[2] + (far[2] - near[2]) * share,
            near[3] + (far[3] - near[3]) * share,
        })
    end,
}
