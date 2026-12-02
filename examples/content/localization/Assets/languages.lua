-- Registers the menu's two languages and switches between them with the toggle.
local strings = {
    en = { ["menu.play"] = "Play", ["menu.quit"] = "Quit", ["menu.french"] = "French" },
    fr = { ["menu.play"] = "Jouer", ["menu.quit"] = "Quitter", ["menu.french"] = "Français" },
}

local function choose(host)
    local french = host.self:component("UiToggle").is_on
    host.locale.set(french and "fr" or "en")
end

return {
    on_start = function(_, _, host)
        for language, table in pairs(strings) do
            host.locale.add(language, table)
        end
        choose(host)
        host.log("language " .. host.locale.language() .. ": " .. host.locale.text("menu.play"))
    end,
    on_value_changed = function(_, _, host)
        choose(host)
    end,
}
