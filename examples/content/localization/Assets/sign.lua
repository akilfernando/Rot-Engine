-- Nothing here names a French file. ../localized-assets.csv says which picture
-- and sound French uses, and the Shop Sign and the Greeting follow it.
-- This script follows the toggle and gives two strings a date and a price.
-- 1772352000 is 1 March 2026, 08:00 in UTC, in seconds since 1970.
local opened = 1772352000

local function show_values(host)
    host.find("opened"):component("UiText"):set_values({ when = opened })
    host.find("price"):component("UiText"):set_values({ price = 4.5 })
end

return {
    on_start = function(_, _, host)
        host.self:component("UiToggle"):set_on(host.locale.language() == "fr")
        show_values(host)
        host.log("Open " .. host.locale.date(opened, "date and time") .. ", " ..
            host.locale.currency(4.5, "EUR"))
    end,
    on_value_changed = function(_, _, host)
        local french = host.self:component("UiToggle").is_on
        host.locale.set(french and "fr" or "en")
    end,
}
