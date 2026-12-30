-- One script for the Dropdown that picks the language and for the name box.
-- strings.csv holds the words. Nothing here is about direction: the Canvas
-- has Mirror for Right-to-Left on, so choosing Arabic or Hebrew turns the
-- menu round, and each string puts its own values in the right place.
local languages = { "en", "ar", "he" }

local function show(host)
    local name = host.find("name"):component("UiInputField").text
    host.find("welcome"):component("UiText"):set_values({ name = name })
    host.find("coins"):component("UiText"):set_values({ count = 1250 })
end

return {
    on_start = function(_, _, host)
        local list = host.self:component("UiDropdown")
        if list then
            -- A fresh game may start in the player's own language.
            for index, language in ipairs(languages) do
                if host.locale.language() == language then
                    list:set_value(index)
                end
            end
        end
        show(host)
    end,
    on_value_changed = function(_, _, host)
        local list = host.self:component("UiDropdown")
        if list then
            host.locale.set(languages[list.value])
        end
        show(host)
    end,
}
