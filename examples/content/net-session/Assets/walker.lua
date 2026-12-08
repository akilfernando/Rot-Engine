-- The walker paces between two marks behind the capsules. The game that
-- owns it, the host, walks it and sets its Animator's "walking" parameter.
-- Its Net Sync sends where it is, and Sync Animator sends its Animator, so
-- every game shows the same steps without any code here.
--
-- Press G in any game to ask the walker to step aside. The owner sets the
-- Animator's "step_aside" trigger itself; any other game sends the message
-- "step_aside" to this object with host.net.send_to, and the owner's
-- on_net_message sets the trigger. Sync Animator then brings the step to
-- every game, once.
local PACE = 5.0 -- seconds walking one way
local REST = 1.0 -- seconds standing at each mark
local SPEED = 1.2
local LEFT, RIGHT = -3.0, 3.0

local clock = 0

local function step_aside(object)
    object:component("Animator"):set_trigger("step_aside")
end

return {
    on_net_message = function(_, _, message, host)
        if message.name == "step_aside" and host.net.is_owner(message.object) then
            step_aside(message.object)
        end
    end,

    on_update = function(transform, _, dt, host)
        if host.button("step_aside").pressed then
            if host.net.is_owner(host.self) then
                step_aside(host.self)
            else
                host.net.send_to(host.self, "step_aside")
            end
        end
        if not host.net.is_owner(host.self) then
            return
        end
        -- Walk right, rest, walk left, rest.
        clock = (clock + dt) % (2 * (PACE + REST))
        local leg = clock % (PACE + REST)
        local direction = clock < PACE + REST and 1 or -1
        local walking = leg < PACE
        if walking then
            local p = transform.translation
            p[1] = math.max(LEFT, math.min(RIGHT, p[1] + direction * SPEED * dt))
            transform.rotation = {0, direction * math.pi / 2, 0}
        end
        host.self:component("Animator"):set_bool("walking", walking)
    end,
}
