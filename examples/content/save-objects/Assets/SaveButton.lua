-- Save (click, or press S): saves every object with the "level" tag (the
-- crates, the ball and each Marker) under the key "crates" in the default
-- save slot.
local function save(props, host)
    local count = host.save.objects("crates", "level")
    local line = "Saved " .. count .. " objects"
    props.status:component("UiText"):set_text(line)
    host.log(line)
end

return {
    properties = { status = "object" },

    on_click = function(_, props, host)
        save(props, host)
    end,

    on_update = function(_, props, _, host)
        if host.button("save").pressed then
            save(props, host)
        end
    end,
}
