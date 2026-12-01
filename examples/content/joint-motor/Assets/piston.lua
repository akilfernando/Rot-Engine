-- Reverses the piston's motor at each end of its travel.
return {
    on_update = function(o, _, _, host)
        local joint = host.self:component("Joint")
        local x = o.translation[1]
        if x <= 1.2 then
            joint:set_motor_velocity(-1.5)
        elseif x >= 4.8 then
            joint:set_motor_velocity(1.5)
        end
    end,
}
