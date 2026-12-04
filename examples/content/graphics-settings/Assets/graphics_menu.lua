-- A graphics settings menu. Each Low, Medium and High button names its level
-- in the `level` property; the slider has none and sets the render scale.
-- The choice is saved with the game's settings and shown at the next launch.
local function show(host)
    local quality = host.quality.get()
    -- Default leaves anti-aliasing and shadows to the scene and its lights.
    local samples = quality.anti_aliasing and (quality.anti_aliasing .. "x AA") or "Scene AA"
    local shadows = quality.shadow_resolution and tostring(quality.shadow_resolution) or "Light"
    host.find("status"):component("UiText"):set_text(string.format(
        "%s  |  Scale %d%%  |  %s  |  Shadows %s  |  LOD %.2f",
        quality.level,
        math.floor(quality.render_scale * 100 + 0.5),
        samples,
        shadows,
        quality.lod_bias
    ))
    host.find("scale"):component("UiSlider"):set_value(quality.render_scale)
end

return {
    properties = { level = "" },
    on_start = function(_, properties, host)
        if properties.level == "" then
            show(host)
        end
    end,
    on_click = function(_, properties, host)
        host.quality.set(properties.level)
        show(host)
    end,
    on_value_changed = function(_, _, host)
        local value = host.self:component("UiSlider").value
        host.quality.set_render_scale(math.floor(value * 20 + 0.5) / 20)
        show(host)
    end,
}
