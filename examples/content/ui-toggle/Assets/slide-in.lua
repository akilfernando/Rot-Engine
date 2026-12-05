-- Slides the panel up from 60 below its place and fades it in over half a
-- second of game time.
return {
    on_start = function(_, _, host)
        local rect = host.self:component("UiRect")
        local at = rect.position
        rect:set_position(at.x, at.y - 60)
        rect:set_opacity(0)
        rect:move_to(at.x, at.y, 0.5, "smooth")
        rect:fade_to(1, 0.5)
    end,
}
