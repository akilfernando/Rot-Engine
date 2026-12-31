-- Shows every asset whose address begins with "models/", one after another.
-- The next one is loaded while the last is on the stand, so two are in
-- memory at a time.
local addresses, number
local shown, asset

local function title(address, count)
    return address:match("[^/]+$"):gsub("-", " ") .. "  " .. number .. " / " .. count
end

local function show_next(props, host)
    number = number % #addresses + 1
    host.assets.load(addresses[number], function(next, problem)
        if problem then
            host.log(problem)
        else
            if shown then
                host.destroy(shown)
                asset:release()
            end
            asset = next
            shown = host.spawn(next.prefab, {
                translation = { 0, 1, 0 }, rotation = { 0, 0, 0 }, scale = { 1, 1, 1 },
            }, host.self)
            host.find("Title"):component("UiText"):set_text(title(next.address, #addresses))
        end
        host.wait(props.seconds)
        show_next(props, host)
    end)
end

return {
    properties = { seconds = 1.5, load_everything = false },
    on_start = function(_, props, host)
        addresses = host.assets.list("models/")
        number = 0
        if #addresses == 0 then
            host.log("No asset has an address that begins with models/")
            return
        end
        if props.load_everything then
            -- To compare in the Profiler: all twenty stay in memory.
            for _, address in ipairs(addresses) do
                host.assets.load(address, function(_, problem)
                    if problem then host.log(problem) end
                end)
            end
        end
        show_next(props, host)
    end,
    on_update = function(transform, _, dt)
        transform.rotation[2] = transform.rotation[2] + dt * 0.5
    end,
}
