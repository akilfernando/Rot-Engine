-- Continue switches to the Level once it is ready, or as soon as it is.
return {
    on_click = function(_, _, host)
        host.activate_scene()
    end,
}
