return {
    on_start = function(_, _, host)
        host.start_coroutine(function()
            host.wait(0.72)
            host.destroy(host.self)
        end)
    end,
}
