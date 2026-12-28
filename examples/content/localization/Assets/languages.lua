-- The languages live in ../strings.csv, which the game loads without a script.
-- This script only follows the toggle: it shows the saved language at start and
-- switches language when the player ticks it. The choice is remembered.
-- It also gives values to two strings: a name, and a count whose plural form
-- each language chooses. The count starts at 1250 and goes up each time the
-- toggle changes. strings.csv writes it as {count, number}, so each language
-- groups its digits: 1,250 in English and 1 250 in French.
local coins = 1250

local function show_values(host)
    host.find("welcome"):component("UiText"):set_values({ name = "Ada" })
    host.find("coins"):component("UiText"):set_values({ count = coins })
end

local function choose(host)
    local french = host.self:component("UiToggle").is_on
    host.locale.set(french and "fr" or "en")
end

return {
    on_start = function(_, _, host)
        host.self:component("UiToggle"):set_on(host.locale.language() == "fr")
        host.log("language " .. host.locale.language() .. ": " .. host.locale.text("menu.play"))
        show_values(host)
    end,
    on_value_changed = function(_, _, host)
        choose(host)
        coins = coins + 1
        show_values(host)
    end,
}
