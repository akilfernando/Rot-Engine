use super::*;

/// One copy of a zone file's block: a header, change times `width` bytes
/// wide with their type, and each type's offset.
fn block(version: u8, width: usize, changes: &[(i64, u8)], offsets: &[i32]) -> Vec<u8> {
    let mut bytes = b"TZif".to_vec();
    bytes.push(version);
    bytes.extend([0; 15]);
    for count in [0, 0, 0, changes.len(), offsets.len(), 4] {
        bytes.extend((count as u32).to_be_bytes());
    }
    for (time, _) in changes {
        bytes.extend(&time.to_be_bytes()[8 - width..]);
    }
    bytes.extend(changes.iter().map(|(_, index)| *index));
    for offset in offsets {
        bytes.extend(offset.to_be_bytes());
        bytes.extend([0, 0]);
    }
    bytes.extend(b"ABC\0");
    bytes
}

/// A version 2 file, whose 32-bit copy says something else.
fn file(changes: &[(i64, u8)], offsets: &[i32], rule: &str) -> Vec<u8> {
    let mut bytes = block(b'2', 4, &[(0, 0)], &[1]);
    bytes.extend(block(b'2', 8, changes, offsets));
    bytes.extend(format!("\n{rule}\n").as_bytes());
    bytes
}

const HOUR: i32 = 3600;

#[test]
fn a_file_gives_the_offset_in_force_and_its_rule_the_later_ones() {
    let zone = TimeZone::from_zone_file(&file(
        &[(1000, 1), (5000, 2)],
        &[100, HOUR, 2 * HOUR],
        "CET-1CEST,M3.5.0,M10.5.0/3",
    ))
    .unwrap();
    for (at, offset) in [(i64::MIN, 100), (999, 100), (1000, HOUR), (4999, HOUR)] {
        assert_eq!(zone.offset_at(at), offset, "{at}");
    }
    // 2026-03-29 and 2026-10-25, both at 01:00 UTC.
    for (at, offset) in [
        (1_774_745_999, HOUR),
        (1_774_746_000, 2 * HOUR),
        (1_792_889_999, 2 * HOUR),
        (1_792_890_000, HOUR),
        // 9999-12-31 and 9999-07-01.
        (253_402_214_400, HOUR),
        (253_386_403_200, 2 * HOUR),
    ] {
        assert_eq!(zone.offset_at(at), offset, "{at}");
    }
    // No rule: the last change stays.
    let zone = TimeZone::from_zone_file(&file(&[(1000, 1)], &[0, HOUR], "")).unwrap();
    assert_eq!(zone.offset_at(i64::MAX), HOUR);
    // An old file with 32-bit times only.
    let old = block(0, 4, &[(-1000, 1)], &[0, -HOUR]);
    let zone = TimeZone::from_zone_file(&old).unwrap();
    assert_eq!((zone.offset_at(-1001), zone.offset_at(-1000)), (0, -HOUR));
}

#[test]
fn rules_cover_both_halves_of_the_world_and_day_numbers() {
    let offset = |rule: &str, at: i64| Rule::parse(rule).unwrap().offset_at(at);
    // Summer over the new year: 2026-01-01, 2026-07-01, 2026-12-31.
    let sydney = "AEST-10AEDT,M10.1.0,M4.1.0/3";
    assert_eq!(offset(sydney, 1_767_225_600), 11 * HOUR);
    assert_eq!(offset(sydney, 1_782_864_000), 10 * HOUR);
    assert_eq!(offset(sydney, 1_798_675_200), 11 * HOUR);
    assert_eq!(offset("<+0530>-5:30", 0), 5 * HOUR + 1800);
    assert_eq!(offset("NST3:30", 0), -3 * HOUR - 1800);
    // Day 60 is March 1 with J, and February 29 or March 1 without.
    let days = "AAA0BBB,J60/0,J61/0";
    assert_eq!(offset(days, 1_709_251_200), HOUR); // 2024-03-01
    assert_eq!(offset(days, 1_709_164_800), 0); // 2024-02-29
    let days = "AAA0BBB,59/0,60/0";
    assert_eq!(offset(days, 1_709_164_800), HOUR);
    for bad in [
        "",
        "A",
        "AB1",
        "UTC",
        "UTC25",
        "AAA0BBB",
        "AAA0BBB,M13.1.0,M1.1.0",
        "AAA0BBB,M3.6.0,M1.1.0",
        "AAA0BBB,M3.1.0",
        "UTC0x",
        "<A0",
    ] {
        assert_eq!(Rule::parse(bad), None, "{bad}");
    }
}

#[test]
fn a_damaged_file_is_refused() {
    let whole = file(&[(1000, 1), (5000, 0)], &[0, HOUR], "UTC0");
    assert!(TimeZone::from_zone_file(&whole).is_some());
    for length in 0..whole.len() - "\nUTC0\n".len() {
        assert_eq!(TimeZone::from_zone_file(&whole[..length]), None, "{length}");
    }
    // Times out of order, a type that is not there, and huge counts.
    assert_eq!(
        TimeZone::from_zone_file(&file(&[(5000, 1), (1000, 0)], &[0, HOUR], "")),
        None
    );
    assert_eq!(TimeZone::from_zone_file(&file(&[(1, 7)], &[0], "")), None);
    let mut huge = whole;
    huge[20..44].fill(0xff);
    assert_eq!(TimeZone::from_zone_file(&huge), None);
}

#[test]
fn tz_names_a_file_or_a_rule() {
    let read = |path: &str| {
        let offset = match path {
            "/etc/localtime" => 1,
            "/usr/share/zoneinfo/Europe/Paris" => 2,
            "/own/zone" => 3,
            _ => return None,
        };
        Some(file(&[], &[offset], ""))
    };
    let offset = |name: Option<&str>| zone_from(name, read).map(|zone| zone.offset_at(0));
    assert_eq!(offset(None), Some(1));
    assert_eq!(offset(Some("Europe/Paris")), Some(2));
    assert_eq!(offset(Some(":Europe/Paris")), Some(2));
    assert_eq!(offset(Some("/own/zone")), Some(3));
    assert_eq!(offset(Some("EST5")), Some(-5 * HOUR));
    for utc in ["", "../../etc/localtime", "No/Where"] {
        assert_eq!(offset(Some(utc)), None, "{utc}");
    }
    assert_eq!(TimeZone::default().offset_at(0), 0);
    assert_eq!(TimeZone::fixed(-HOUR).offset_at(i64::MAX), -HOUR);
}

#[cfg(windows)]
#[test]
fn windows_local_offset_is_a_quarter_hour_within_a_day() {
    let offset = crate::platform::local_time::offset_now().expect("Windows gives local time");
    assert_eq!(offset % 900, 0, "{offset}");
    assert!((-12 * HOUR..=14 * HOUR).contains(&offset), "{offset}");
    assert_eq!(read_time_zone().offset_at(0), offset);
}
