local level = 0
local labels = {"Wave  ·  Off", "Wave  ·  Half", "Wave  ·  Full"}

local function cycle(host)
    level = (level + 1) % 3
    host.find("runner-rig"):component("Animator"):set_float("wave", level / 2)
    host.find("wave-label"):component("UiText"):set_text(labels[level + 1])
end

return {
    on_click = function(_, _, host)
        cycle(host)
    end,
    on_update = function(_, _, _, host)
        if host.button("wave").pressed then cycle(host) end
    end,
}
