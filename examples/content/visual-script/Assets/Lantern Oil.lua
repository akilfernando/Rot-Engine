-- The oil left in the lantern. Lantern.vscript burns some with
-- Call Script Function and keeps what burn_oil returns.
return {
    properties = { oil = 100 },
    functions = {
        burn_oil = function(properties, host, amount)
            properties.oil = math.max(properties.oil - amount, 0)
            return properties.oil
        end,
    },
}
