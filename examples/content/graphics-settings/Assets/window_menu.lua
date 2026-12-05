-- Window rows of the graphics settings menu. Each button names what it
-- does in its `action` property: "smaller" and "larger" step through
-- host.window.resolutions(), "mode" switches between Windowed and
-- Borderless, "vsync" turns vertical sync on or off. The object with no
-- action keeps the labels and the status line up to date. The choice is
-- saved with the game's settings and used at the next launch.
local function size_text(width, height)
    return string.format("%d x %d", width, height)
end

-- The size before or after the window's own in the list, which is sorted
-- by width, then height.
local function step(host, direction)
    local now = host.window.get()
    local sizes = host.window.resolutions()
    local function before(size)
        return size.width < now.width or (size.width == now.width and size.height < now.height)
    end
    local function after(size)
        return size.width > now.width or (size.width == now.width and size.height > now.height)
    end
    if direction < 0 then
        for i = #sizes, 1, -1 do
            if before(sizes[i]) then
                return sizes[i]
            end
        end
    else
        for i = 1, #sizes do
            if after(sizes[i]) then
                return sizes[i]
            end
        end
    end
    return nil
end

local function show(host)
    local now = host.window.get()
    host.find("window-mode"):component("UiText"):set_text(now.mode)
    host.find("vsync"):component("UiText"):set_text(now.vsync and "Vertical Sync On" or "Vertical Sync Off")
    host.find("window-status"):component("UiText"):set_text(string.format(
        "%s  |  %s  |  Display %s  |  Vertical Sync %s",
        now.mode,
        size_text(now.width, now.height),
        size_text(now.display_width, now.display_height),
        now.vsync and "On" or "Off"
    ))
end

return {
    properties = { action = "" },
    on_start = function(_, properties, host)
        if properties.action == "" then
            show(host)
        end
    end,
    on_update = function(_, properties, _, host)
        -- The window changes between frames, so read it every tick.
        if properties.action == "" then
            show(host)
        end
    end,
    on_click = function(_, properties, host)
        local action = properties.action
        if action == "smaller" or action == "larger" then
            local size = step(host, action == "smaller" and -1 or 1)
            if size then
                host.window.set({ mode = "Windowed", width = size.width, height = size.height })
            end
        elseif action == "mode" then
            local mode = host.window.get().mode == "Windowed" and "Borderless" or "Windowed"
            host.window.set({ mode = mode })
        elseif action == "vsync" then
            host.window.set({ vsync = not host.window.get().vsync })
        end
    end,
}
