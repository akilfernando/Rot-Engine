local create = coroutine.create
local resume = coroutine.resume
local status = coroutine.status
local yield_event = coroutine.yield

-- Keep one suspended event continuation per active object, with one live
-- continuation spanning two events. The return values encode event order.
local function handler(index, first)
    local second = yield_event(index + first)
    return (index + first) * 3 + second
end

local function install(rows)
    local pending = {}
    return function(count, frame)
        local events = 0
        local created = 0
        for index = (frame - 1) % 8 + 1, count, 8 do
            local row = rows[index]
            local thread = pending[index]
            if thread == nil then
                thread = create(handler)
                created = created + 1
                local ok, value = resume(thread, index, frame)
                assert(ok, value)
                assert(status(thread) == "suspended")
                row.position = (row.position + value) % 4093
                pending[index] = thread
            else
                local ok, value = resume(thread, frame)
                assert(ok, value)
                assert(status(thread) == "dead")
                row.position = (row.position + value) % 4093
                pending[index] = nil
            end
            row.velocity = (row.velocity + 1) % 17
            events = events + 1
        end
        return events, created
    end
end

return install
