-- Say how hard the hit was that broke this crate.
return {
    on_break = function(_, _, contact, host)
        if contact then
            host.log(string.format("%s broke: hit with %.0f", host.self.name, contact.impulse))
        end
    end,
}
