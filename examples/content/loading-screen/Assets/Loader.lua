-- Loads the Level behind this screen and shows how far it has got. The
-- Level waits for Continue (the button, Enter or the south button).
return {
    on_start = function(_, _, host)
        host.load_scene_async("level", { activate = false })
    end,
    on_update = function(_, _, _, host)
        local progress = host.scene_load_progress()
        host.find("bar"):component("UiImage"):set_fill(progress)
        local status = host.find("status"):component("UiText")
        if host.scene_load_ready() then
            status:set_text("Ready")
        else
            status:set_text(string.format("Loading %d%%", math.floor(progress * 100 + 0.5)))
        end
        if host.button("continue").pressed then
            host.activate_scene()
        end
        host.globals.waited = host.frame()
    end,
}
