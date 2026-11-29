local progress = require("Scripts/progress")

local page
local options_return

local function binding_label(host, source)
    local target = assert(host.find("options-binding")):component("UiText")
    local device, control = source:match("^([^:]+):(.+)$")
    if device == "key" then
        target:set_text("Jump  ·  " .. control:upper():gsub("_", " "))
    elseif device == "gamepad" then
        target:set_text("Jump  ·  Gamepad " .. control:upper():gsub("_", " "))
    elseif device == "mouse" then
        target:set_text("Jump  ·  Mouse " .. control)
    end
end

local function show(host, next_page, focus)
    if page then
        assert(host.find(page .. "-canvas")):set_enabled(false)
    end
    page = next_page
    if page then
        assert(host.find(page .. "-canvas")):set_enabled(true)
        host.ui.focus(assert(host.find(focus)))
    end
end

local function toggle_pause(host)
    if page == nil then
        host.set_time_scale(0)
        show(host, "pause", "pause-resume")
    else
        host.set_time_scale(1)
        show(host, nil)
    end
end

return {
    on_start = function(_, _, host)
        local title = host.find("title-canvas") ~= nil
        local click_audio = assert(host.self:component("AudioSource", "menu-click"))
        page = title and "title" or nil
        host.ui.enable_menu(not title)
        if title then
            if progress.highest_unlocked(host) > 1 then
                assert(host.find("title-play-label")):component("UiText"):set_text("Continue")
            end
        else
            host.on("ui_menu", function(_, h) toggle_pause(h) end)
        end
        host.on("binding_changed", function(change, h)
            if change.action == "jump" and change.slot == 1 then
                binding_label(h, change.source)
            end
        end)
        host.on("binding_capture_cancelled", function(_, h)
            binding_label(h, h.bindings("jump")[1])
        end)
        host.on("ui_click", function(target, h)
            click_audio:play_one_shot(1)
            local id = target.id
            if id == "title-play" then
                h.load_scene(progress.course_file(progress.highest_unlocked(h)))
            elseif id == "title-options" or id == "pause-options" then
                options_return = page
                binding_label(h, h.bindings("jump")[1])
                show(h, "options", "options-rebind")
            elseif id == "options-rebind" then
                assert(h.find("options-binding")):component("UiText"):set_text("Press a new control for Jump")
                h.capture_binding("jump", 1)
            elseif id == "options-back" then
                show(h, options_return, options_return .. "-options")
            elseif id == "pause-resume" then
                toggle_pause(h)
            elseif id == "title-quit" or id == "pause-quit" then
                h.quit()
            end
        end)
    end,
}
