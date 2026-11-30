local function advance(position, velocity, target, index, frame)
    velocity = (velocity + target + index + frame) % 17
    position = (position + velocity + 1) % 4093
    return position, velocity
end

local function update(index, frame)
    local position, velocity, target = host.read(index)
    position, velocity = advance(position, velocity, target, index, frame)
    host.stage(index, position, velocity)
end

local function dispatch(count, frame)
    for index = 1, count do
        update(index, frame)
    end
end

local function create(count)
    local rows = {}
    for index = 1, count do
        rows[index] = { position = (index * 13) % 4093, velocity = index % 17 }
    end
    return rows
end

local function simulate(rows, count, frame)
    local first = rows[1].position
    for index = 1, count do
        local row = rows[index]
        local target = index == count and first or rows[index + 1].position
        row.position, row.velocity = advance(row.position, row.velocity, target, index, frame)
    end
    return count
end

local function allocate(rows, count, frame)
    local first = rows[1].position
    local queue = {}
    for index = 1, count do
        local old = rows[index]
        local target = index == count and first or rows[index + 1].position
        local position, velocity = advance(old.position, old.velocity, target, index, frame)
        local packet = { index = index, state = { position = position, velocity = velocity } }
        queue[index] = packet
    end
    for index = 1, count do
        local packet = queue[index]
        rows[packet.index] = packet.state
    end
    return #queue
end

return { create = create, simulate = simulate, allocate = allocate, update = update, dispatch = dispatch }
