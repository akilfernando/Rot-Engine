-- Shows the chosen subtitle size under the Dropdown.
return {
    on_value_changed = function(_, _, host)
        local dropdown = host.self:component("UiDropdown")
        local size = dropdown.options[dropdown.value]
        host.find("size-note"):component("UiText"):set_text("Subtitles are " .. size)
        host.log("subtitle size " .. size)
    end,
}
