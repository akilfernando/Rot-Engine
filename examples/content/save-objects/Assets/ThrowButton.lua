-- Throw (click, or press Space): asks the ball to throw itself at the
-- stack.
local function throw(props)
    props.ball:script("Ball"):call("throw")
end

return {
    properties = { ball = "object" },

    on_click = function(_, props)
        throw(props)
    end,

    on_update = function(_, props, _, host)
        if host.button("throw").pressed then
            throw(props)
        end
    end,
}
