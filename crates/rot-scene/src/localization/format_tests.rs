use super::*;

fn values(pairs: &[(&str, FormatValue)]) -> FormatValues {
    pairs
        .iter()
        .map(|(name, value)| ((*name).to_owned(), value.clone()))
        .collect()
}

fn text(value: &str) -> FormatValue {
    FormatValue::Text(value.into())
}

fn en<'a>(template: &'a str, given: &FormatValues) -> Formatted<'a> {
    format(template, given, "en")
}

#[test]
fn places_are_filled_by_name() {
    let given = values(&[
        ("name", text("Ada")),
        ("count", FormatValue::Integer(3)),
        ("ratio", FormatValue::Number(0.5)),
        ("whole", FormatValue::Number(2.0)),
    ]);
    let done = en("{name} has {count} coins, {ratio} {whole} { name }", &given);
    assert_eq!(done.text, "Ada has 3 coins, 0.5 2 Ada");
    assert!(done.problems.is_empty());
    let plain = en("No places here", &given);
    assert!(matches!(plain.text, Cow::Borrowed("No places here")));
    assert_eq!(en("{a.b_1}", &values(&[("a.b_1", text("x"))])).text, "x");
}

#[test]
fn braces_and_backslashes_are_escaped() {
    let given = values(&[("n", FormatValue::Integer(1))]);
    let done = en(r"\{n\} is {n}, a \\ and a \q, a # and \#", &given);
    assert_eq!(done.text, r"{n} is 1, a \ and a \q, a # and #");
    assert!(done.problems.is_empty());
    assert_eq!(en(r"end\", &given).text, r"end\");
}

#[test]
fn a_missing_value_is_shown_as_written_and_reported() {
    let done = en("Hello {name}, {count}", &values(&[("count", text("2"))]));
    assert_eq!(done.text, "Hello {name}, 2");
    assert_eq!(done.problems, ["no value for {name}"]);
}

#[test]
fn malformed_strings_are_shown_as_written_with_one_problem() {
    let given = values(&[("name", text("Ada")), ("n", FormatValue::Integer(1))]);
    for (source, problem) in [
        ("Hello {name", "a { is not closed"),
        ("Hello {", "a { is not closed"),
        ("Hello }", "a } has no matching {"),
        ("Hello {}", "a place needs a name such as {count}"),
        ("Hello {na me}", "{na must be closed with }"),
        ("Hello {n-1}", "{n must be closed with }"),
        ("Hello {日本}", "a place needs a name such as {count}"),
        (
            "{n, select, a {x} other {y}}",
            "write {n, plural, one {# item} other {# items}}",
        ),
        ("{n, plural one {x}}", "write {n, plural, one {# item} other {# items}}"),
        ("{n, plural, one {x}}", "{n, plural} needs an other form"),
        (
            "{n, plural, lots {x} other {y}}",
            "lots is not a plural form; use zero, one, two, few, many, other or =N",
        ),
        ("{n, plural, =x {x} other {y}}", "= is not a whole number"),
        ("{n, plural, one x other {y}}", "{n: each plural form needs its text in braces"),
        ("{n, plural, one {x} other {y}", "a { is not closed"),
        ("{n, plural, one {x", "a { is not closed"),
        (
            "{n, plural, other {{n, plural, other {{n, plural, other {{n, plural, other {{n, plural, other {#}}}}}}}}}}",
            "plural places can be nested at most 4 deep",
        ),
    ] {
        let done = en(source, &given);
        assert_eq!(done.text, source);
        assert_eq!(done.problems, [problem], "{source}");
        assert_eq!(check(source), Err(problem.to_owned()));
    }
    assert_eq!(check("ok {name} \\{"), Ok(()));
}

#[test]
fn the_result_is_bounded() {
    let long = "x".repeat(MAX_OUTPUT_BYTES);
    let given = values(&[("v", text(&long))]);
    let done = en("é{v}{v}{v}", &given);
    assert!(done.text.len() <= MAX_OUTPUT_BYTES);
    assert!(done.text.starts_with('é'));
    assert_eq!(done.problems.len(), 1);
    assert!(done.problems[0].contains("cut"));
    let wide = "é".repeat(MAX_OUTPUT_BYTES / 2);
    let done = en("x{v}", &values(&[("v", text(&wide))]));
    assert!(done.text.len() <= MAX_OUTPUT_BYTES);
    // A plural form repeated by nesting stays bounded too.
    let nested = "{v, plural, other {#{v, plural, other {##{v, plural, other {###}}}}}}";
    let done = en(nested, &given);
    assert!(done.text.len() <= MAX_OUTPUT_BYTES);
}

#[test]
fn no_input_panics() {
    let given = values(&[("a", FormatValue::Number(f64::NAN))]);
    for junk in [
        "{",
        "}",
        "{{",
        "}}",
        "\\",
        "{a",
        "{a}",
        "{ a ",
        "\\{",
        "{\\}",
        "é{a}é",
        "{a,",
        "{a, plural,",
        "{a, plural, =",
        "{a, plural, =- {",
        "{a, plural, other {#}}",
        "{a, plural, =99999999999999999999 {x} other {y}}",
        "#",
    ] {
        let _ = en(junk, &given);
        let _ = check(junk);
    }
}

const ITEMS: &str = "{count, plural, =0 {No items} one {# item} other {# items}}";

#[test]
fn plural_forms_follow_the_language() {
    let say = |language: &str, template: &str, count: i64| {
        let done = format(
            template,
            &values(&[("count", FormatValue::Integer(count))]),
            language,
        );
        assert!(done.problems.is_empty(), "{:?}", done.problems);
        done.text.into_owned()
    };
    assert_eq!(say("en", ITEMS, 0), "No items");
    assert_eq!(say("en", ITEMS, 1), "1 item");
    assert_eq!(say("en", ITEMS, 2), "2 items");
    assert_eq!(say("en", ITEMS, -1), "-1 item");
    // French puts 0 and 1 in one; =0 still wins.
    let fr = "{count, plural, one {# pièce} many {# de pièces} other {# pièces}}";
    assert_eq!(say("fr", fr, 0), "0 pièce");
    assert_eq!(say("fr", fr, 1), "1 pièce");
    assert_eq!(say("fr", fr, 2), "2 pièces");
    assert_eq!(say("fr", fr, 1_000_000), "1000000 de pièces");
    let ru = "{count, plural, one {# монета} few {# монеты} many {# монет} other {# монеты}}";
    assert_eq!(say("ru", ru, 1), "1 монета");
    assert_eq!(say("ru", ru, 3), "3 монеты");
    assert_eq!(say("ru", ru, 5), "5 монет");
    assert_eq!(say("ru", ru, 11), "11 монет");
    assert_eq!(say("ru", ru, 21), "21 монета");
    // A form the language does not use falls to other.
    let ja = "{count, plural, one {#個 (one)} other {#個}}";
    assert_eq!(say("ja", ja, 1), "1個");
    assert_eq!(say("English", ITEMS, 1), "1 items");
    // Places and nested plurals inside forms.
    let both = "{who} has {count, plural, one {# coin from {who}} other {# coins, {n, plural, one {# bag} other {# bags}}}}";
    let done = format(
        both,
        &values(&[
            ("who", text("Ada")),
            ("count", FormatValue::Integer(4)),
            ("n", FormatValue::Integer(1)),
        ]),
        "en",
    );
    assert_eq!(done.text, "Ada has 4 coins, 1 bag");
    assert_eq!(
        say("en", "{count, plural, other {\\# #, {count}}}", 7),
        "# 7, 7"
    );
}

#[test]
fn a_plural_value_that_is_missing_or_not_whole_uses_other() {
    let done = en(ITEMS, &FormatValues::new());
    assert_eq!(done.text, "{count} items");
    assert_eq!(done.problems, ["no value for {count}"]);
    let done = en(ITEMS, &values(&[("count", FormatValue::Number(1.5))]));
    assert_eq!(done.text, "1.5 items");
    assert_eq!(done.problems, ["{count} is not a whole number"]);
    let done = en(ITEMS, &values(&[("count", FormatValue::Number(1.0))]));
    assert_eq!(done.text, "1 item");
    assert!(done.problems.is_empty());
    let done = en(ITEMS, &values(&[("count", text(" 1 "))]));
    assert_eq!(done.text, " 1  item");
    let done = en(ITEMS, &values(&[("count", text("many"))]));
    assert_eq!(done.text, "many items");
    assert_eq!(done.problems, ["{count} is not a whole number"]);
}

#[test]
fn a_styled_place_writes_the_number_for_the_language() {
    let say = |template: &str, value: FormatValue, language: &str| {
        let done = format(template, &values(&[("v", value)]), language);
        (done.text.into_owned(), done.problems)
    };
    let ok = |text: &str| (text.to_owned(), Vec::<String>::new());
    let nb = |text: &str| ok(&text.replace(' ', "\u{a0}"));
    assert_eq!(
        say("{v, number}", FormatValue::Number(1234.5), "en"),
        ok("1,234.5")
    );
    assert_eq!(
        say("{ v , number }", FormatValue::Number(1234.5), "fr"),
        nb("1 234,5")
    );
    assert_eq!(
        say("{v, number}", FormatValue::Integer(-1234567), "de"),
        ok("-1.234.567")
    );
    assert_eq!(say("{v, number}", text(" 1234 "), "pl"), ok("1234"));
    assert_eq!(say("{v, number}", text("12345.5"), "pl"), nb("12 345,5"));
    assert_eq!(
        say("{v, percent}", FormatValue::Number(0.45), "fr"),
        nb("45 %")
    );
    assert_eq!(
        say("{v, duration}", FormatValue::Integer(65), "en"),
        ok("1:05")
    );
    // Inside a plural form, beside `#`, which stays plain.
    let coins = "{v, plural, one {{v, number} coin} other {{v, number} coins (#)}}";
    assert_eq!(
        say(coins, FormatValue::Integer(1234), "en"),
        ok("1,234 coins (1234)")
    );
    assert_eq!(say(coins, FormatValue::Integer(1), "en"), ok("1 coin"));
    // A plain place prints as before.
    assert_eq!(say("{v}", FormatValue::Number(1234.5), "fr"), ok("1234.5"));
    // A value that is not a number, a missing one, and a style typo.
    assert_eq!(
        say("{v, number}", text("many"), "en"),
        ("many".to_owned(), vec!["{v} is not a number".to_owned()])
    );
    let done = format("{w, percent}", &FormatValues::new(), "en");
    assert_eq!(done.text, "{w}");
    assert_eq!(done.problems, ["no value for {w}"]);
    for typo in ["{v, numbr}", "{v, Number}", "{v, percent, 2}"] {
        let done = format(typo, &values(&[("v", FormatValue::Integer(1))]), "en");
        assert_eq!(done.text, typo);
        assert_eq!(done.problems.len(), 1, "{typo}");
    }
    assert_eq!(
        check("{v, numbr}"),
        Err("numbr is not a style; use number, percent, duration, date or currency".to_owned())
    );
    assert_eq!(
        check("{v, plural}"),
        Err("write {v, plural, one {# item} other {# items}}".to_owned())
    );
}

#[test]
fn dates_and_money_are_written_for_the_language() {
    let say = |template: &str, value: FormatValue, language: &str| {
        let done = format(template, &values(&[("v", value)]), language);
        (done.text.into_owned(), done.problems)
    };
    let ok = |text: &str| (text.to_owned(), Vec::new());
    let at = FormatValue::Integer(1_796_828_759); // 2026-12-09 15:05:59
    assert_eq!(say("{v, date}", at.clone(), "de"), ok("9.12.2026"));
    assert_eq!(say("{v,date,short}", at.clone(), "de"), ok("9.12.2026"));
    assert_eq!(
        say("{ v , date , long }!", at.clone(), "en"),
        ok("December 9, 2026!")
    );
    assert_eq!(say("{v, date, time}", at.clone(), "fr"), ok("15:05"));
    assert_eq!(
        say("{v, date, date and time}", at.clone(), "fr"),
        ok("09/12/2026 15:05")
    );
    // Seconds before 1970, a fraction, and digits given as text.
    assert_eq!(
        say("{v, date}", FormatValue::Number(-0.5), "en"),
        ok("12/31/1969")
    );
    assert_eq!(
        say("{v, date}", FormatValue::Text("0".into()), "en"),
        ok("1/1/1970")
    );
    let parts = FormatValue::Moment(Moment::new([2024, 2, 29], [7, 0, 0]).unwrap());
    assert_eq!(
        say("{v, date, long}", parts.clone(), "fr"),
        ok("29 février 2024")
    );
    assert_eq!(say("{v}", parts.clone(), "fr"), ok("2024-02-29 07:00:00"));
    assert_eq!(
        say("{v, number}", parts, "fr"),
        (
            "2024-02-29 07:00:00".into(),
            vec!["{v} is not a number".into()]
        )
    );
    assert_eq!(
        say("{v, currency, EUR}", FormatValue::Number(-1234.5), "nl"),
        ok("€\u{a0}-1.234,50")
    );
    // Both work inside a plural form.
    assert_eq!(
        say(
            "{v, plural, other {{v, currency, usd}}}",
            FormatValue::Integer(3),
            "en"
        ),
        ok("$3.00")
    );
    for (value, problem) in [
        (FormatValue::Text("soon".into()), "soon"),
        (FormatValue::Integer(i64::MAX), "9223372036854775807"),
    ] {
        assert_eq!(
            say("{v, date}", value, "en"),
            (problem.to_owned(), vec!["{v} is not a date".to_owned()])
        );
    }
    for (bad, problem) in [
        (
            "{v, date, medium}",
            "medium is not a date style; use short, long, time or date and time",
        ),
        (
            "{v, currency}",
            "write {v, currency, EUR} with a three-letter code",
        ),
        (
            "{v, currency, EURO}",
            "write {v, currency, EUR} with a three-letter code",
        ),
        ("{v, date, long", "{v must be closed with }"),
        ("{v, date long}", "{v must be closed with }"),
        ("{v, currency", "a { is not closed"),
    ] {
        assert_eq!(check(bad), Err(problem.to_owned()), "{bad}");
        assert_eq!(say(bad, at.clone(), "en").0, bad);
    }
}

#[test]
fn values_among_right_to_left_letters_keep_their_own_order() {
    let values: FormatValues = [
        ("n".to_owned(), FormatValue::Integer(-5)),
        ("name".to_owned(), FormatValue::Text("Ali".into())),
        ("who".to_owned(), FormatValue::Text("سلمى".into())),
    ]
    .into();
    let shown = |template: &str, language: &str| {
        let done = format(template, &values, language);
        assert!(done.problems.is_empty(), "{:?}", done.problems);
        done.text.into_owned()
    };
    // Each value between the two isolate marks.
    assert_eq!(
        shown("نقاط {name}: {n, number}", "ar"),
        "نقاط \u{2068}Ali\u{2069}: \u{2068}-5\u{2069}"
    );
    assert_eq!(
        shown("{n, plural, other {# نقطة}}", "ar"),
        // One place, and what it holds has neighbours of its own.
        "\u{2068}-5\u{2069} نقطة"
    );
    // A right-to-left name in a Latin string is kept apart too.
    assert_eq!(
        shown("{who}: {n}", "en"),
        "\u{2068}سلمى\u{2069}: \u{2068}-5\u{2069}"
    );
    // One value alone, and a string with no such letter, get no marks.
    assert_eq!(shown("{who}", "ar"), "سلمى");
    let latin: FormatValues = [("n".to_owned(), FormatValue::Integer(-5))].into();
    assert_eq!(format("{n} points", &latin, "ar").text, "-5 points");
}
