-- Tools → Scatter Copies: place twenty copies of the selection in a ring
-- around it, turned to face along the ring. One Undo removes them all.

local COUNT = 20
local RADIUS = 4
local MAX_SELECTED = 12 -- 20 copies of 12 objects is 240 moves in one call

-- The selected object's local transform, found by its id.
local function transform_of(editor, id)
    local page = editor.call("scene_inspect", { search = id })
    while true do
        for _, object in ipairs(page.objects) do
            if object.id == id then
                return object.transform
            end
        end
        if page.next_offset == nil then
            error("Could not find " .. id .. " in the scene.")
        end
        page = editor.call("scene_inspect", {
            search = id,
            offset = page.next_offset,
            expected_revision = page.revision,
        })
    end
end

return {
    name = "Scatter Copies",
    run = function(editor)
        local selected = editor.selection()
        if #selected == 0 then
            error("Select an object to scatter.")
        end
        if #selected > MAX_SELECTED then
            error(("Select at most %d objects to scatter."):format(MAX_SELECTED))
        end
        local sources = {}
        for _, id in ipairs(selected) do
            sources[id] = transform_of(editor, id)
        end

        local copies, moves = {}, {}
        for n = 1, COUNT do
            local copy = editor.call("scene_duplicate", { object_ids = selected })
            local angle = (n - 1) / COUNT * 2 * math.pi
            local radius = RADIUS + (n % 2) * 1.5
            for _, id in ipairs(selected) do
                local new_id = copy.object_ids[id]
                local t = sources[id]
                moves[#moves + 1] = {
                    object_id = new_id,
                    transform = {
                        translation = {
                            t.translation[1] + math.cos(angle) * radius,
                            t.translation[2],
                            t.translation[3] + math.sin(angle) * radius,
                        },
                        rotation = { t.rotation[1], t.rotation[2] - angle, t.rotation[3] },
                        scale = t.scale,
                    },
                }
                copies[#copies + 1] = new_id
            end
        end
        editor.call("scene_transform_many", { transforms = moves })
        editor.select(copies)
        print(("Placed %d copies."):format(#copies))
    end,
}
