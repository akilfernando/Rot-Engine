-- Shows the Slider's value and applies it to the Music bus.
return {
    on_value_changed = function(_, _, host)
        local slider = host.self:component("UiSlider")
        local percent = math.floor(slider.value / slider.max_value * 100 + 0.5)
        host.find("volume-label"):component("UiText"):set_text("Music " .. percent .. "%")
        host.audio.set_bus_volume("Music", slider.value / slider.max_value)
    end
}
