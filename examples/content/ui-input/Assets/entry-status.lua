local function show_status(host, action)
    local field = host.self:component("UiInputField")
    local label = field.content_type == "password" and "Password" or "Note"
    host.find("status"):component("UiText"):set_text(label .. " " .. action)
end

return {
    on_value_changed = function(_, _, host)
        show_status(host, "changed")
    end,
    on_submit = function(_, _, host)
        show_status(host, "submitted")
    end,
}
