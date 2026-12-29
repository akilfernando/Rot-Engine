//! `host.locale.date`, `date_parts`, `currency` and the places that use
//! them. No test reads this machine's zone.
use super::*;
use crate::SceneSession;
use rot_scene::localization::StringTable;
use rot_support::platform::time_zone::TimeZone;
use std::sync::Arc;

/// 2026-12-09 15:05:59 UTC.
const AT: i64 = 1_796_828_759;

fn session(zone: Option<TimeZone>) -> SceneSession {
    let table = StringTable::parse(
        "key,en,fr,de\n\
         saved,\"Saved {when, date, date and time}\",\"Enregistré {when, date, long}\",\"{when, date}\"\n\
         price,\"{price, currency, EUR}\",\"{price, currency, EUR}\",\"{price, currency, eur}\"\n",
    )
    .unwrap();
    let session = SceneSession::new(Vec::new(), "dates".into()).with_string_table(Arc::new(table));
    match zone {
        Some(zone) => session.with_time_zone(Arc::new(zone)),
        None => session,
    }
}

fn start(code: &str, zone: Option<TimeZone>) -> Result<crate::Runtime, String> {
    let mut scene = empty_component_scene("dates");
    scene.objects.push(simple_object("clock", None));
    let code = format!("return {{ on_start = function(_, _, host)\n{code}\nend }}");
    attach_file_script(
        &mut scene,
        "clock",
        "script",
        "script-file",
        "Assets/Clock.lua",
        &code,
        BTreeMap::new(),
    );
    Engine::new(Limits::default())
        .unwrap()
        .reset_component_with_session(&scene, 0, false, session(zone))
        .map_err(|error| error.to_string())
}

fn logs(code: &str, zone: Option<TimeZone>) -> Vec<String> {
    let runtime = start(code, zone).unwrap();
    let logs = runtime.script_logs();
    logs.iter().map(|log| log.message.clone()).collect()
}

#[test]
fn a_script_writes_dates_in_each_style_and_language() {
    let code = format!(
        r#"local at = {AT}
        host.log(host.locale.date(at))
        host.log(host.locale.date(at + 0.9, "time"))
        host.log(host.locale.date(at, "date and time"))
        host.locale.set("fr")
        host.log(host.locale.date(at, "long"))
        host.log(host.locale.date({{ year = 2024, month = 2, day = 29 }}, "date and time"))
        host.log(host.locale.date({{ year = 2024.0, month = 2, day = 29, hour = 9 }}, "time"))"#
    );
    assert_eq!(
        logs(&code, None),
        [
            "12/9/2026",
            "3:05\u{a0}PM",
            "12/9/2026, 3:05\u{a0}PM",
            "9 décembre 2026",
            "29/02/2024 00:00",
            "09:00",
        ]
    );
}

#[test]
fn a_zone_is_utc_unless_a_script_asks_and_local_is_the_hosts() {
    let code = format!(
        r#"local at = {AT}
        host.log(host.locale.date(at, "time"))
        host.log(host.locale.date(at, "time", "utc"))
        host.log(host.locale.date(at, "time", "local"))
        host.log(host.locale.date(at, "time", -90))
        local parts = host.locale.date_parts(at, "local")
        host.log(parts.year .. " " .. parts.month .. " " .. parts.day .. " " ..
            parts.hour .. " " .. parts.minute .. " " .. parts.second)
        host.log(host.locale.date(parts, "long"))"#
    );
    let zone = TimeZone::fixed(10 * 3600);
    assert_eq!(
        logs(&code, Some(zone)),
        [
            "3:05\u{a0}PM",
            "3:05\u{a0}PM",
            "1:05\u{a0}AM",
            "1:35\u{a0}PM",
            "2026 12 10 1 5 59",
            "December 10, 2026",
        ]
    );
    // A session given no zone, as a Play Check's is, stays in UTC.
    let checked = logs(&code, None);
    assert_eq!(checked[2], "3:05\u{a0}PM");
    assert_eq!(checked[5], "December 9, 2026");
}

#[test]
fn a_script_writes_money_for_the_language() {
    let code = r#"host.log(host.locale.currency(1234.5, "EUR"))
        host.log(host.locale.currency(-3, "usd"))
        host.log(host.locale.currency(500, "JPY"))
        host.locale.set("de")
        host.log(host.locale.currency(1234.5, "EUR"))
        host.log(host.locale.currency(2, "ZZZ"))"#;
    assert_eq!(
        logs(code, None),
        [
            "€1,234.50",
            "-$3.00",
            "¥500",
            "1.234,50\u{a0}€",
            "2,00\u{a0}ZZZ"
        ]
    );
}

#[test]
fn places_in_a_string_take_seconds_or_parts() {
    let code = format!(
        r#"local function both()
            host.log(host.locale.format("saved", {{ when = {AT} }}))
            host.log(host.locale.format("saved", {{ when = {{ year = 9, month = 1, day = 2 }} }}))
            host.log(host.locale.format("price", {{ price = 9.9 }}))
        end
        both()
        host.locale.set("fr") both()
        host.locale.set("de") both()"#
    );
    assert_eq!(
        logs(&code, None),
        [
            "Saved 12/9/2026, 3:05\u{a0}PM",
            "Saved 1/2/9, 12:00\u{a0}AM",
            "€9.90",
            "Enregistré 9 décembre 2026",
            "Enregistré 2 janvier 9",
            "9,90\u{a0}€",
            "9.12.2026",
            "2.1.9",
            "9,90\u{a0}€",
        ]
    );
}

#[test]
fn a_wrong_value_is_the_scripts_error() {
    for (code, error) in [
        (
            "host.locale.date('today')",
            "A date needs a number of seconds",
        ),
        ("host.locale.date(0/0)", "A date needs a number of seconds"),
        (
            "host.locale.date({ year = 2026 })",
            "A date needs a number of seconds",
        ),
        (
            "host.locale.date({ year = 2026, month = 2, day = 30 })",
            "day must be",
        ),
        (
            "host.locale.date({ year = 1.5, month = 2, day = 3 })",
            "year must be a whole",
        ),
        (
            "host.locale.date({ year = 1, week = 2 })",
            "A date's parts are",
        ),
        ("host.locale.date(1e300)", "years 1 to 9999"),
        (
            "host.locale.date(-9223372036854775807 - 1, 'long', -60)",
            "years 1 to 9999",
        ),
        ("host.locale.date(0, 'medium')", "The date style must be"),
        (
            "host.locale.date(0, 'long', 'Europe/Paris')",
            "The zone must be",
        ),
        ("host.locale.date(0, 'long', 1441)", "The zone must be"),
        (
            "host.locale.date({ year = 1, month = 1, day = 1 }, 'long', 'utc')",
            "takes no zone",
        ),
        (
            "host.locale.date_parts({})",
            "A date needs a number of seconds",
        ),
        ("host.locale.currency('5', 'EUR')", "needs a finite number"),
        ("host.locale.currency(1/0, 'EUR')", "needs a finite number"),
        ("host.locale.currency(5, 'euro')", "three letters"),
        (
            "host.locale.format('saved', { when = { year = 1 } })",
            "Value when",
        ),
    ] {
        let failure = start(code, None).map(|_| ()).expect_err(code);
        assert!(failure.contains(error), "{code}: {failure}");
    }
}
