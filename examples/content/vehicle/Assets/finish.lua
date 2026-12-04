-- Raise the finish banner when the buggy crosses the line.
return {
    on_trigger_enter = function(_, _, other, host)
        if other.id == "buggy" then
            host.find("finish-flag"):set_enabled(true)
            host.log("Finish")
        end
    end,
}
