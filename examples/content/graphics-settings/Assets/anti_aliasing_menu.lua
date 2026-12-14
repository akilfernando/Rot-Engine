-- The anti-aliasing button of the graphics settings menu. Each click moves
-- to the next choice with host.post.set; the label names the choice the
-- game draws with now. The choice lasts until Play stops or the scene is
-- left: post-processing a script sets is not saved.
local choices = { "msaa4x", "msaa2x", "fxaa", "taa", "off" }
local names = {
    msaa4x = "MSAA 4x",
    msaa2x = "MSAA 2x",
    fxaa = "FXAA",
    taa = "TAA",
    off = "Off",
}

local function show(host)
    local now = host.post.get().anti_aliasing
    host.self:component("UiText"):set_text("Anti-Aliasing: " .. names[now])
end

return {
    on_start = function(_, _, host)
        show(host)
    end,
    on_click = function(_, _, host)
        local now = host.post.get().anti_aliasing
        for index, choice in ipairs(choices) do
            if choice == now then
                host.post.set({ anti_aliasing = choices[index % #choices + 1] })
                break
            end
        end
        show(host)
    end,
}
