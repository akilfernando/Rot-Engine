-- The languages live in ../strings.csv, which the game loads without a script.
-- This script only follows the toggle: it shows the saved language at start and
-- switches language when the player ticks it. The choice is remembered.
local function choose(host)
    local french = host.self:component("UiToggle").is_on
    host.locale.set(french and "fr" or "en")
end

return {
    on_start = function(_, _, host)
        host.self:component("UiToggle"):set_on(host.locale.language() == "fr")
        host.log("language " .. host.locale.language() .. ": " .. host.locale.text("menu.play"))
    end,
    on_value_changed = function(_, _, host)
        choose(host)
    end,
}
