-- Crossfades from the pier's music to the boathouse's when the Walker
-- comes in, and back when it leaves.
local function music(host, name)
    return host.find(name):component("AudioSource")
end
return {
    on_trigger_enter = function(_, _, other, host)
        if other.name ~= "Walker" then return end
        host.audio.crossfade(music(host, "Pier Music"), music(host, "Boathouse Music"), 1.5)
    end,
    on_trigger_exit = function(_, _, other, host)
        if other.name ~= "Walker" then return end
        host.audio.crossfade(music(host, "Boathouse Music"), music(host, "Pier Music"), 1.5)
    end,
}
