-- Floats on the pond: each tick the buoy takes the height of the waves under it.
local water
return {
    on_start = function(_, _, host)
        water = host.find("pond"):component("Water")
    end,
    on_update = function(transform, _, _, _)
        local at = transform.translation
        at[2] = water:height_at(at[1], at[3])
    end,
}
