-- Turns the sails.
return {
    on_update = function(transform, _, dt)
        transform.rotation[3] = (transform.rotation[3] + dt) % (2 * math.pi)
    end,
}
