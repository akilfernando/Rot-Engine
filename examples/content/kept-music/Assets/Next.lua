-- Loads the Second Room when the button is clicked or Next is pressed.
return {
    on_click = function(_, _, host)
        host.load_scene("second")
    end,
    on_update = function(_, _, _, host)
        if host.button("next").pressed then
            host.load_scene("second")
        end
    end,
}
