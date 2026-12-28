-- Camera Tools sample: click the ground to move the marker, a label that
-- stays over the moving cart, a turret camera that aims at the cart with
-- Look At, a dolly camera that rides a curved rail beside the cart, and a
-- camera shake.
--
-- Left click moves the marker to the point of ground under the pointer.
-- Space shakes the main camera. C turns all camera shake off or on again,
-- as an options menu would; the choice is saved with the player settings.
local RADIUS = 4
local SPEED = 0.6 -- radians per second around the circle
local LIFT = 1.1 -- the label sits this far above the cart's centre
local angle = 0

return {
    on_update = function(_, _, _, h)
        -- The cart drives around a circle on the fixed tick.
        angle = angle + SPEED * h.dt()
        local cart = h.find("cart")
        local pose = cart.transform
        local x, z = math.cos(angle) * RADIUS, math.sin(angle) * RADIUS
        pose.translation = { x, 0.4, z }
        pose.rotation = { 0, -angle, 0 }
        cart:set_transform(pose)

        local camera = h.find("view"):component("Camera")

        -- A click casts a ray from the camera through the pointer.
        if h.button("click").pressed then
            local origin, direction = camera:screen_ray(h.mouse_position())
            local hit = origin and h.raycast(origin, direction, 200)
            if hit and hit.object_id == "ground" then
                local marker = h.find("marker")
                local mark = marker.transform
                mark.translation = { hit.point[1], hit.point[2] + 0.2, hit.point[3] }
                marker:set_transform(mark)
            end
        end

        -- The label goes where the point above the cart appears on screen,
        -- and hides when that point is off screen or there is no Game view.
        local label = h.find("label"):component("UiText")
        local sx, sy, _, visible = camera:world_to_screen({ x, 0.4 + LIFT, z })
        if sx and visible then
            label:set_screen_position(sx, sy)
            label:set_color({ 1, 1, 1, 1 })
        else
            label:set_color({ 1, 1, 1, 0 })
        end

        if h.button("shake").pressed then
            camera:shake({ strength = 3, seconds = 0.6 })
        end
        if h.button("comfort").pressed then
            h.set_shake_scale(h.shake_scale() > 0 and 0 or 1)
        end
    end,
}
