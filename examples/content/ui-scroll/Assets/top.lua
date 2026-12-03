-- Shows how far down the save list is, and jumps back to the first save.
return {
    on_start = function(_, _, host)
        host.on("ui_scrolled", function(list, listener)
            local percent = math.floor(list:component("UiLayout").scroll * 100 + 0.5)
            listener.find("hint"):component("UiText"):set_text(percent .. "% down the list")
        end)
    end,
    on_click = function(_, _, host)
        host.find("saves"):component("UiLayout").scroll = 0
        host.find("hint"):component("UiText"):set_text("Drag the list or its bar")
    end,
}
