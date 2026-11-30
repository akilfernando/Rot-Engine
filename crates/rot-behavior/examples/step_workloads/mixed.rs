//! Four kinds of work in a deterministic trading outpost simulation.

pub(super) const MODULE_PATH: &str = "Assets/Scripts/market.lua";
pub(super) const MODULE: &str = r#"
    local prices = {7, 11, 5, 13}
    return {
        price = function(day)
            return prices[(day - 1) % #prices + 1]
        end,
    }
"#;

pub(super) const SCRIPTS: [(&str, &str); 4] = [
    (
        "hauler",
        r#"
        local market = require("Scripts/market")
        return { on_update = function(t, _, _, h)
            local price = market.price(h.frame())
            t.translation[1] = t.translation[1] + price / 64
        end }
        "#,
    ),
    (
        "exchange",
        r#"
        local market = require("Scripts/market")
        local broadcasts, volume = false, 0
        return {
            on_start = function(_, _, h)
                broadcasts = h.self.id == "o00001"
            end,
            on_update = function(t, _, dt, h)
                local day = h.frame()
                assert(h.dt() == dt and h.time_scale() == 1)
                local price = market.price(day)
                volume = (volume + price * 3) % 997
                t.translation[2] = volume
                if broadcasts and day % 2 == 0 then
                    h.emit("market.price", { day = day, price = price })
                end
            end,
        }
        "#,
    ),
    (
        "warehouse",
        r#"
        local balance = 0
        return {
            on_start = function(_, _, h)
                h.on("market.price", function(quote, listener)
                    assert(quote.day == listener.frame())
                    balance = (balance + quote.price) % 997
                end)
            end,
            on_update = function(t)
                t.translation[2] = balance
            end,
        }
        "#,
    ),
    (
        "workshop",
        r#"
        local finished_batches = 0
        return {
            on_start = function(_, _, h)
                h.start_coroutine(function()
                    while true do
                        h.wait_frames(4)
                        finished_batches = (finished_batches + 1) % 997
                    end
                end)
            end,
            on_update = function(t)
                t.translation[3] = finished_batches
            end,
        }
        "#,
    ),
];

/// The market's four-day cycle books 36 units. Broadcasts carry only the
/// second and fourth prices. Workshop batches finish after the update pass.
pub(super) fn translation(index: usize, frames: u32, seed: f32) -> [f32; 3] {
    let residual_prices = [0, 7, 18, 23];
    let full_cycles = frames / 4;
    let total = full_cycles * 36 + residual_prices[(frames % 4) as usize];
    match index % SCRIPTS.len() {
        0 => [seed + total as f32 / 64.0, 0.0, 0.0],
        1 => [seed, (total * 3 % 997) as f32, 0.0],
        2 => {
            let broadcast_total = full_cycles * 24 + u32::from(frames % 4 >= 2) * 11;
            [seed, (broadcast_total % 997) as f32, 0.0]
        }
        _ => [seed, 0.0, ((frames.saturating_sub(1) / 4) % 997) as f32],
    }
}
