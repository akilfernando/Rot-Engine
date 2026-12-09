-- Shows how many ticks the loading screen ran, read from the session's
-- globals at the switch.
return {
    on_start = function(_, _, host)
        local message = string.format("Loaded after %d ticks", host.globals.waited)
        host.find("message"):component("UiText"):set_text(message)
        host.log(message)
    end,
}
