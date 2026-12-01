local progress = require("Scripts/progress")

local page, options_return, next_course
local default_focus = {
    title = "title-play",
    pause = "pause-resume",
    options = "options-music",
    game_over = "game-over-retry",
    complete = "complete-continue",
}
local buses = {music = "Music", effects = "SFX"}

local function label(host, id, value)
    assert(host.find(id)):component("UiText"):set_text(value)
end

local function canvas(host, name)
    if name ~= "gameplay" then
        return assert(host.find(name:gsub("_", "-") .. "-canvas"))
    end
end

local function show(host, next_page, focus)
    local old_canvas = canvas(host, page)
    if old_canvas then old_canvas:set_enabled(false) end
    page = next_page
    local new_canvas = canvas(host, page)
    if new_canvas then
        new_canvas:set_enabled(true)
        host.ui.focus(assert(host.find(focus or default_focus[page])))
    end
end

local function binding_label(host, source)
    local device, control = source:match("^([^:]+):(.+)$")
    local prefixes = {key = "", gamepad = "Gamepad ", mouse = "Mouse "}
    label(host, "options-binding", "Jump  ·  " .. prefixes[device] .. control:upper():gsub("_", " "))
end

local function volume_label(host, control, gain)
    label(host, "options-" .. control .. "-value", string.format("%d%%", math.floor(gain * 100 + 0.5)))
end

local function slider(host, control)
    return assert(host.find("options-" .. control)):component("UiSlider")
end

-- Show a bus volume on its Slider and its percentage label.
local function show_volume(host, control, gain)
    slider(host, control):set_value(gain)
    volume_label(host, control, gain)
end

local function open_options(host)
    options_return = page
    binding_label(host, host.bindings("jump")[1])
    for control, bus in pairs(buses) do
        show_volume(host, control, host.audio.bus_volume(bus))
    end
    show(host, "options")
end

local function close_options(host)
    show(host, options_return, options_return .. "-options")
end

local function resume(host)
    host.ui.pause(false)
    show(host, "gameplay")
end

local function return_to_title(host)
    host.ui.pause(false)
    host.set_time_scale(1)
    host.load_scene("title.scene.json")
end

return {
    on_start = function(_, _, host)
        local title = host.find("title-canvas") ~= nil
        local click_audio = assert(host.self:component("AudioSource", "menu-click"))
        page = title and "title" or "gameplay"
        host.ui.enable_menu(true)
        if title then
            if progress.highest_unlocked(host) > 1 then
                label(host, "title-play-label", "Continue")
            end
            host.ui.focus(assert(host.find(default_focus.title)))
        end
        host.on("ui_menu", function(_, h)
            if page == "gameplay" then
                h.ui.pause(true)
                show(h, "pause")
            elseif page == "pause" then
                resume(h)
            elseif page == "options" then
                close_options(h)
            end
        end)
        host.on("binding_changed", function(change, h)
            if change.action == "jump" and change.slot == 1 and page == "options" then
                binding_label(h, change.source)
            end
        end)
        host.on("binding_capture_cancelled", function(_, h)
            if page == "options" then
                binding_label(h, h.bindings("jump")[1])
            end
        end)
        host.on("music_changed", function(gain, h)
            if page == "options" then show_volume(h, "music", gain) end
        end)
        host.on("ui_value_changed", function(target, h)
            local control = target.id:match("^options%-(%a+)$")
            local bus = buses[control]
            if bus then
                local gain = target:component("UiSlider").value
                h.audio.set_bus_volume(bus, gain)
                volume_label(h, control, gain)
            end
        end)
        host.on("game_over", function(_, h)
            h.ui.pause(true)
            show(h, "game_over")
        end)
        host.on("course_complete", function(result, h)
            next_course = result.next_course
            label(h, "complete-coins", string.format("Course coins  %d / %d", result.coins, result.total))
            label(h, "complete-time", string.format("Time  %.2f s   ·   Best  %.2f s", result.time, result.best))
            show(h, "complete")
            -- Keep the fixed clock running through the one-second camera blend.
            h.start_coroutine(function()
                h.wait(1.05)
                if page == "complete" then h.ui.pause(true) end
            end)
        end)
        host.on("ui_click", function(target, h)
            click_audio:play_one_shot(1)
            local id = target.id
            if id == "title-play" then
                h.globals.stage, h.globals.stage_base, h.globals.score = nil, nil, nil
                h.set_time_scale(1)
                h.load_scene(progress.course_file(progress.highest_unlocked(h)))
            elseif id == "title-options" or id == "pause-options" then
                open_options(h)
            elseif id == "options-rebind" then
                label(h, "options-binding", "Press a key or button for Jump")
                h.capture_binding("jump", 1)
            elseif id == "options-back" then
                close_options(h)
            elseif id == "pause-resume" then
                resume(h)
            elseif id == "game-over-retry" then
                h.ui.pause(false)
                h.set_time_scale(1)
                h.reload_scene()
            elseif id == "game-over-title" then
                return_to_title(h)
            elseif id == "complete-continue" then
                if next_course == "" then
                    return_to_title(h)
                else
                    h.ui.pause(false)
                    h.set_time_scale(1)
                    h.load_scene(next_course)
                end
            elseif id == "title-quit" or id == "pause-quit" then
                h.quit()
            end
        end)
    end,
}
