-- Plays the greeting. A greeting already playing goes on in its language;
-- the next one is in the language shown now.
return {
    on_click = function(_, _, host)
        host.find("greeting"):component("AudioSource"):play()
    end,
}
