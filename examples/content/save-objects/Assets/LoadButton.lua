-- Load (click, or press L): puts the saved objects back. Crates return to
-- where they were, Markers thrown since the save go, and Markers since
-- removed come back.
local function load(props, host)
    local line = "Nothing saved yet"
    if host.save.restore("crates") then
        line = "Loaded the save"
    end
    props.status:component("UiText"):set_text(line)
    host.log(line)
end

return {
    properties = { status = "object" },

    on_click = function(_, props, host)
        load(props, host)
    end,

    on_update = function(_, props, _, host)
        if host.button("load").pressed then
            load(props, host)
        end
    end,
}
