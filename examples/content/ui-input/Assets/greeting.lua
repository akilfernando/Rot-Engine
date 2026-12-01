-- Greets whoever types a name, and welcomes them on Enter.
return {
    on_value_changed = function(_, _, host)
        local name = host.self:component("UiInputField").text
        local greeting = host.find("greeting"):component("UiText")
        if name == "" then
            greeting:set_text("Who is there?")
        else
            greeting:set_text("Hello, " .. name)
        end
        host.log("typed " .. name)
    end,
    on_submit = function(_, _, host)
        local name = host.self:component("UiInputField").text
        host.find("greeting"):component("UiText"):set_text("Welcome, " .. name .. "!")
        host.log("submitted " .. name)
    end,
}
