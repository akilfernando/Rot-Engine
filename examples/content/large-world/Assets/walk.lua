-- Walks along the road and back, at Speed, on whatever ground is there.
local direction = 1
local coins = 0

return {
    properties = { speed = 8.0, first = -10.0, last = 450.0 },
    on_start = function(_, _, host)
        host.on("coin", function(_, host)
            coins = coins + 1
            host.find("Coins"):component("UiText"):set_text("Coins " .. coins)
            -- A part that comes back has its coins as they are saved here.
            host.save.objects("coins", "coin")
        end)
    end,
    on_update = function(transform, props, dt, host)
        local x = transform.translation[1]
        if x > props.last then direction = -1 end
        if x < props.first then direction = 1 end
        local body = host.self:component("CharacterController")
        body:move({ direction * props.speed * dt, -1.0 * dt, 0 })
        if transform.translation[2] < -5 then
            host.log("no ground at " .. math.floor(x))
            host.quit()
        end
    end,
}
