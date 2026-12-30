use super::*;

fn run(text: &str) -> UiRun {
    UiRun {
        text: text.into(),
        color: None,
        bold: false,
        italic: false,
        size: 1.0,
    }
}

#[test]
fn each_tag_styles_its_own_run() {
    assert_eq!(parse("plain").unwrap(), [run("plain")]);
    assert_eq!(
        parse("Press <b>E</b> to open").unwrap(),
        [
            run("Press "),
            UiRun {
                bold: true,
                ..run("E")
            },
            run(" to open"),
        ]
    );
    assert_eq!(
        parse("<i>quiet</i>").unwrap(),
        [UiRun {
            italic: true,
            ..run("quiet")
        }]
    );
    assert_eq!(
        parse("<size=150%>big</size>").unwrap(),
        [UiRun {
            size: 1.5,
            ..run("big")
        }]
    );
    let orange = [1.0, 165.0 / 255.0, 0.0, 1.0];
    for tag in [
        "<color=orange>",
        "<COLOR=Orange>",
        "<color=#ffa500>",
        "<color=#FFA500FF>",
        "<color=\"#ffa500\">",
    ] {
        assert_eq!(
            parse(&format!("{tag}key</color>")).unwrap(),
            [UiRun {
                color: Some(orange),
                ..run("key")
            }],
            "{tag}"
        );
    }
    assert_eq!(
        parse("<color=#f008>x</color>").unwrap()[0].color,
        Some([1.0, 0.0, 0.0, 136.0 / 255.0])
    );
    assert!(color_names().any(|name| name == "yellow"));
}

#[test]
fn tags_nest_and_restore_the_outer_style() {
    assert_eq!(
        parse("<b>a<i>b<size=50%>c</size></i>d</b>e").unwrap(),
        [
            UiRun {
                bold: true,
                ..run("a")
            },
            UiRun {
                bold: true,
                italic: true,
                ..run("b")
            },
            UiRun {
                bold: true,
                italic: true,
                size: 0.5,
                ..run("c")
            },
            UiRun {
                bold: true,
                ..run("d")
            },
            run("e"),
        ]
    );
    // Sizes multiply; an empty pair of tags leaves no run; equal neighbours join.
    assert_eq!(
        parse("<size=200%><size=50%>x</size></size>").unwrap()[0].size,
        1.0
    );
    assert_eq!(parse("a<b></b>b").unwrap(), [run("ab")]);
}

#[test]
fn a_mistake_names_where_it_is() {
    for (text, at) in [
        ("Press <b>E to open", 19),
        ("a < b", 3),
        ("<u>x</u>", 1),
        ("<b>x</i>", 5),
        ("<color=nope>x</color>", 1),
        ("<size=0%>x</size>", 1),
        ("<size=40>x</size>", 1),
        ("<b=1>x</b>", 1),
        ("<color>x</color>", 1),
        ("x</b>", 2),
        ("<b>x</b=1>", 5),
    ] {
        let error = parse(text).unwrap_err();
        assert_eq!(error.at, at, "{text}: {error}");
    }
    let deep = "<b>".repeat(MAX_DEPTH + 1);
    assert!(parse(&deep).is_err());
    assert!(parse(&(("<b>".repeat(MAX_DEPTH)) + &"</b>".repeat(MAX_DEPTH))).is_ok());
}

#[test]
fn a_literal_bracket_and_ampersand() {
    assert_eq!(
        parse("1 &lt; 2 &amp;&amp; 3 &gt; 2 & so on &copy;").unwrap(),
        [run("1 < 2 && 3 > 2 & so on &copy;")]
    );
    assert_eq!(parse("&LT;b>").unwrap(), [run("<b>")]);
    assert_eq!(escape("plain"), Cow::Borrowed("plain"));
    assert_eq!(escape("<b>A&B</b>"), "&lt;b>A&amp;B&lt;/b>");
    // An escaped value always reads back as itself.
    for text in ["<b>", "&lt;", "a<color=red>b", "&&<<>>"] {
        assert_eq!(parse(&escape(text)).unwrap(), [run(text)], "{text}");
    }
}

#[test]
fn a_formatted_value_is_drawn_as_typed_never_read_as_tags() {
    use super::super::{UiDrawPlan, UiFrame, UiOverride, UiText};
    use crate::localization::format::{FormatValue, FormatValues};
    use std::collections::BTreeMap;
    use std::sync::Arc;
    let values: FormatValues = BTreeMap::from([(
        "name".to_owned(),
        FormatValue::Text("<b>Ada</b> & co".into()),
    )]);
    let frame = |rich: Option<bool>| UiFrame {
        plan: Arc::new(UiDrawPlan {
            layers: Vec::new(),
            has_buttons: false,
        }),
        overrides: Arc::new(BTreeMap::from([(
            "greeting".to_owned(),
            UiOverride {
                values: Some(Arc::new(values.clone())),
                rich_text: rich,
                ..Default::default()
            },
        )])),
        strings: Arc::new(BTreeMap::from([(
            "hello".to_owned(),
            "<color=yellow>Hello</color>, {name}".to_owned(),
        )])),
        language: Arc::from("en"),
        prompts: Arc::default(),
        direction: Default::default(),
    };
    let text = UiText {
        key: "hello".into(),
        rich_text: true,
        ..UiText::default()
    };
    let shown = frame(None).text("greeting", &text).into_owned();
    assert_eq!(
        shown,
        "<color=yellow>Hello</color>, &lt;b>Ada&lt;/b> &amp; co"
    );
    // The string's own tags style it; the value is one plain run.
    assert_eq!(
        parse(&shown).unwrap(),
        [
            UiRun {
                color: Some([1.0, 1.0, 0.0, 1.0]),
                ..run("Hello")
            },
            run(", <b>Ada</b> & co"),
        ]
    );
    // With Rich Text off, by its own field or a script, nothing is escaped.
    let plain = UiText {
        rich_text: false,
        ..text.clone()
    };
    let expected = "<color=yellow>Hello</color>, <b>Ada</b> & co";
    assert_eq!(frame(None).text("greeting", &plain), expected);
    assert_eq!(frame(Some(false)).text("greeting", &text), expected);
    assert!(frame(Some(true)).rich_text("greeting", &plain));
}

#[test]
fn markup_len_finds_tags_and_escapes_the_parser_reads() {
    assert_eq!(markup_len("<b>bold"), Some(3));
    assert_eq!(markup_len("</COLOR> after"), Some(8));
    assert_eq!(markup_len("<color=#ffa500>x"), Some(15));
    assert_eq!(markup_len("<size=150%>"), Some(11));
    assert_eq!(markup_len("&lt; and"), Some(4));
    assert_eq!(markup_len("&AMP;"), Some(5));
    // A place can split a tag: the rest of the piece is the tag.
    assert_eq!(markup_len("<color="), Some(7));
    for not_markup in ["<bold>", "< b>", "<>", "&nbsp;", "a<b>", "", "<"] {
        assert_eq!(markup_len(not_markup), None, "{not_markup}");
    }
}
