-- Turns, and is taken when the walker comes near.
return {
    on_update = function(transform, _, dt, host)
        transform.rotation[2] = (transform.rotation[2] + 2 * dt) % (2 * math.pi)
        local walker = host.find("Walker")
        local here, there = host.self.world_transform, walker.world_transform
        local x = here.translation[1] - there.translation[1]
        local z = here.translation[3] - there.translation[3]
        if x * x + z * z < 1 then
            host.destroy(host.self)
            host.emit("coin")
        end
    end,
}
