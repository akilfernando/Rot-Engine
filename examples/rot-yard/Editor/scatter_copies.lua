-- Tools → Scatter Copies…: place copies of the selection in a ring
-- around it, turned to face along the ring. The dialog asks how many and
-- how far out. Ctrl+Alt+S opens the same dialog. One Undo removes them all.

local MAX_SELECTED = 12
local MAX_COUNT = 50 -- 50 copies of 12 objects is 600 moves in one call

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
    -- Fields of the dialog, with their defaults. The values are remembered
    -- until the editor closes.
    arguments = { count = 20, radius = 4 },
    -- Keys that choose the command, as Tools does. A built-in shortcut on
    -- the same keys wins.
    shortcut = "Ctrl+Alt+S",
    run = function(editor, args)
        local count = math.floor(args.count)
        if count < 1 or count > MAX_COUNT then
            error(("Count must be from 1 to %d."):format(MAX_COUNT))
        end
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
        for n = 1, count do
            local copy = editor.call("scene_duplicate", { object_ids = selected })
            local angle = (n - 1) / count * 2 * math.pi
            local radius = args.radius + (n % 2) * 1.5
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
