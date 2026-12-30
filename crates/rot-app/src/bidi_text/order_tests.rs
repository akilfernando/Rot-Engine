//! The Unicode Bidirectional Algorithm's published cases, and how a caret
//! moves through a mixed line.
use super::*;

/// Cases copied as they are from Unicode's `BidiCharacterTest-17.0.0.txt`
/// (Copyright 2025 Unicode, Inc., https://www.unicode.org/terms_of_use.html):
/// the characters; the paragraph's direction (0 left to right, 1 right to
/// left, 2 from its text) and the level found; each character's level, `x`
/// for a mark the algorithm removes; and the characters from left to right.
/// They are the start of the file; the `unicode-bidi` crate's own
/// repository tests the whole of it.
const CASES: &[&str] = &[
    "05D0 05D1 0028 05D2 05D3 005B 0026 0065 0066 005D 002E 0029 0067 0068;0;0;1 1 0 1 1 0 0 0 0 0 0 0 0 0;1 0 2 4 3 5 6 7 8 9 10 11 12 13",
    "05D0 05D1 0028 05D2 05D3 005B 0026 0065 0066 005D 002E 0029 0067 0068;1;1;1 1 1 1 1 1 1 2 2 1 1 1 2 2;12 13 11 10 9 7 8 6 5 4 3 2 1 0",
    "0061 0062 0063 0020 0028 0064 0065 0066 0020 0627 0628 062C 0029 0020 05D0 05D1 05D2;0;0;0 0 0 0 0 0 0 0 0 1 1 1 0 0 1 1 1;0 1 2 3 4 5 6 7 8 11 10 9 12 13 16 15 14",
    "0061 0062 0063 0020 0028 0064 0065 0066 0020 0627 0628 062C 0029 0020 05D0 05D1 05D2;1;1;2 2 2 1 1 2 2 2 1 1 1 1 1 1 1 1 1;16 15 14 13 12 11 10 9 8 5 6 7 4 3 0 1 2",
    "05D0 05D1 05D2 0020 0028 0064 0065 0066 0020 0627 0628 062C 0029 0020 0061 0062 0063;0;0;1 1 1 0 0 0 0 0 0 1 1 1 0 0 0 0 0;2 1 0 3 4 5 6 7 8 11 10 9 12 13 14 15 16",
    "05D0 05D1 05D2 0020 0028 0064 0065 0066 0020 0627 0628 062C 0029 0020 0061 0062 0063;1;1;1 1 1 1 1 2 2 2 1 1 1 1 1 1 2 2 2;14 15 16 13 12 11 10 9 8 5 6 7 4 3 2 1 0",
    "0061 0062 0063 0020 0028 0627 0628 062C 0020 0064 0065 0066 0029 0020 05D0 05D1 05D2;0;0;0 0 0 0 0 1 1 1 0 0 0 0 0 0 1 1 1;0 1 2 3 4 7 6 5 8 9 10 11 12 13 16 15 14",
    "0061 0062 0063 0020 0028 0627 0628 062C 0020 0064 0065 0066 0029 0020 05D0 05D1 05D2;1;1;2 2 2 1 1 1 1 1 1 2 2 2 1 1 1 1 1;16 15 14 13 12 9 10 11 8 7 6 5 4 3 0 1 2",
    "05D0 05D1 05D2 0020 0028 0627 0628 062C 0020 0064 0065 0066 0029 0020 0061 0062 0063;0;0;1 1 1 0 0 1 1 1 0 0 0 0 0 0 0 0 0;2 1 0 3 4 7 6 5 8 9 10 11 12 13 14 15 16",
    "05D0 05D1 05D2 0020 0028 0627 0628 062C 0020 0064 0065 0066 0029 0020 0061 0062 0063;1;1;1 1 1 1 1 1 1 1 1 2 2 2 1 1 2 2 2;14 15 16 13 12 9 10 11 8 7 6 5 4 3 2 1 0",
    "0627 0628 062C 0020 0062 006F 006F 006B 0028 0073 0029;0;0;1 1 1 0 0 0 0 0 0 0 0;2 1 0 3 4 5 6 7 8 9 10",
    "0627 0628 062C 0020 0062 006F 006F 006B 0028 0073 0029;1;1;1 1 1 1 2 2 2 2 2 2 2;4 5 6 7 8 9 10 3 2 1 0",
    "202E 0061 202A 0062 202C 2066 0063 2069 202A 0064 202C 0065 202C;2;0;x 1 x 2 x 1 2 1 x 2 x 1 x;11 9 7 6 5 3 1",
    "202E 0061 202A 0062 202C 2066 0063 2069 202A 0064 202C 0065 202C;1;1;x 3 x 4 x 3 4 3 x 4 x 3 x;11 9 7 6 5 3 1",
    "202D 05D0 202B 05D1 202C 2068 05D2 2069 202B 05D3 202C 05D4 202C;2;1;x 2 x 3 x 2 3 2 x 3 x 2 x;1 3 5 6 7 9 11",
    "202D 0661 202B 0662 202C 2068 0663 2069 202B 0664 202C 0665 202C;0;0;x 2 x 4 x 2 6 2 x 4 x 2 x;1 3 5 6 7 9 11",
    "202A 05D0 0028 05D1 202C 202D 0029;2;1;x 3 3 3 x x 2;3 2 1 6",
    "202A 05D0 0028 05D1 202C 202D 0029 202C;2;1;x 3 3 3 x x 2 x;3 2 1 6",
    "202B 0061 0028 0062 202C 202E 0029;2;0;x 2 2 2 x x 1;6 1 2 3",
    "202B 0061 0028 0062 202C 202E 0029 202C;2;0;x 2 2 2 x x 1 x;6 1 2 3",
    "202A 202E 0061 202C 0028 05D0 202C 202D 0029 202C;2;0;x x 3 x 3 3 x x 2 x;5 4 2 8",
    "202B 202D 05D0 202C 0028 0061 202C 202E 0029 202C;2;1;x x 4 x 4 4 x x 3 x;8 2 4 5",
    "0061 0028 0062 0029 0331;1;1;2 2 2 2 2;0 1 2 3 4",
    "0061 0028 0332 0062 0029 0333;1;1;2 2 2 2 2 2;0 1 2 3 4 5",
    "05D0 0028 05D1 0029 0331;0;0;1 1 1 1 1;4 3 2 1 0",
    "05D0 0028 0332 05D1 0029 0333;0;0;1 1 1 1 1 1;5 4 3 2 1 0",
    "0661 0028 0662 0029 0331;0;0;2 1 2 1 1;4 3 2 1 0",
    "0661 0028 0332 0662 0029 0333;0;0;2 1 1 2 1 1;5 4 3 2 1 0",
    "0041 200F 005B 05D0 005D 200D 20D6;0;0;0 1 1 1 1 x 1;0 6 4 3 2 1",
    "0041 200F 005B 05D0 005D 200D 20D6;1;1;2 1 1 1 1 x 1;6 4 3 2 1 0",
    "0041 200F 005B 200D 20D6 05D0 005D;0;0;0 1 1 x 1 1 1;0 6 5 4 2 1",
    "0041 200F 005B 200D 20D6 05D0 005D;1;1;2 1 1 x 1 1 1;6 5 4 2 1 0",
    "0041 200F 005B 200D 20D6 05D0 005D 200D 20D6;0;0;0 1 1 x 1 1 1 x 1;0 8 6 5 4 2 1",
    "0041 200F 005B 200D 20D6 05D0 005D 200D 20D6;1;1;2 1 1 x 1 1 1 x 1;8 6 5 4 2 1 0",
    "0041 200F 005B 200D 200B 20D6 05D0 005D 200B 200D 20D6;0;0;0 1 1 x x 1 1 1 x x 1;0 10 7 6 5 2 1",
    "0041 200F 005B 200D 200B 20D6 05D0 005D 200B 200D 20D6;1;1;2 1 1 x x 1 1 1 x x 1;10 7 6 5 2 1 0",
    "05D0 2067 202A 0041;1;1;1 1 x 4;3 1 0",
    "062A 0031 002F 0032;2;1;1 2 2 2;1 2 3 0",
    "062A 0031 002F 0032;0;0;1 2 2 2;1 2 3 0",
    "062A 0031 002F 0032;1;1;1 2 2 2;1 2 3 0",
    "05D0 2066 202A 2069 05D1;0;0;1 1 x 1 1;4 3 1 0",
    "05D0 2066 202B 2069 05D1;0;0;1 1 x 1 1;4 3 1 0",
    "05D0 2066 202C 2069 05D1;0;0;1 1 x 1 1;4 3 1 0",
    "05D0 2066 202D 2069 05D1;0;0;1 1 x 1 1;4 3 1 0",
    "05D0 2066 202E 2069 05D1;0;0;1 1 x 1 1;4 3 1 0",
    "05D0 2066 2060 2069 05D1;0;0;1 1 x 1 1;4 3 1 0",
    "0061 2067 202A 2069 0062;1;1;2 2 x 2 2;0 1 3 4",
    "0061 2067 202C 202E 2069 0062;1;1;2 2 x x 2 2;0 1 4 5",
    "05D0 0029 2066 202B 2069 0627;0;0;1 1 1 x 1 1;5 4 2 1 0",
    "0661 002D 0031;0;0;2 0 0;0 1 2",
    "0061 0020 0031 0020 0032 002D 0033;1;1;2 2 2 2 2 2 2;0 1 2 3 4 5 6",
    "05D0 0020 0031 002D 0032;0;0;1 1 2 2 2;2 3 4 1 0",
    "061C 0020 0031 002D 0032;0;0;1 1 2 1 2;4 3 2 1 0",
    "061C 0020 06F1 0020 06F2 002D 06F3;0;0;1 1 2 1 2 1 2;6 5 4 3 2 1 0",
    "0061 202D 002A 202C 0020 0031 0020 0032 002D 0033;1;1;2 x 2 x 2 2 2 2 2 2;0 2 4 5 6 7 8 9",
    "0061 202D 0062 202C 0020 0031 0020 0032 002D 0033;1;1;2 x 2 x 2 2 2 2 2 2;0 2 4 5 6 7 8 9",
    "0061 202D 05D0 202C 0020 0031 0020 0032 002D 0033;1;1;2 x 2 x 2 2 2 2 2 2;0 2 4 5 6 7 8 9",
    "0061 202E 202C 0020 0031 0020 0032 002D 0033;1;1;2 x x 2 2 2 2 2 2;0 3 4 5 6 7 8",
    "0061 202E 002A 202C 0020 0031 0020 0032 002D 0033;1;1;2 x 3 x 1 2 1 2 2 2;7 8 9 6 5 4 0 2",
    "0061 202E 0062 202C 0020 0031 0020 0032 002D 0033;1;1;2 x 3 x 1 2 1 2 2 2;7 8 9 6 5 4 0 2",
    "0061 202E 05D0 202C 0020 0031 0020 0032 002D 0033;1;1;2 x 3 x 1 2 1 2 2 2;7 8 9 6 5 4 0 2",
    "0627 202A 202C 0020 0031 002D 0032;0;0;1 x x 1 2 1 2;6 5 4 3 0",
    "0627 202A 002A 202C 0020 0031 002D 0032;0;0;1 x 2 x 0 0 0 0;2 0 4 5 6 7",
    "0627 202B 202C 0020 0031 002D 0032;0;0;1 x x 1 2 1 2;6 5 4 3 0",
    "0627 202B 002A 202C 0020 0031 002D 0032;0;0;1 x 1 x 1 2 2 2;5 6 7 4 2 0",
    "05D0 202A 0062 202C 0020 0031 0020 0032;0;0;1 x 2 x 0 0 0 0;2 0 4 5 6 7",
    "05D0 202A 05D1 202C 0020 0031 0020 0032;0;0;1 x 3 x 0 0 0 0;2 0 4 5 6 7",
    "05D0 202A 202A 202C 202C 0020 0031 0020 0032;0;0;1 x x x x 1 2 1 2;8 7 6 5 0",
    "05D0 202B 0062 202C 0020 0031 0020 0032;0;0;1 x 2 x 1 2 1 2;7 6 5 4 2 0",
    "05D0 202B 05D1 202C 0020 0031 0020 0032;0;0;1 x 1 x 1 2 1 2;7 6 5 4 2 0",
    "0061 202A 0062 202C 0020 0031 0020 0032;0;0;0 x 2 x 0 0 0 0;0 2 4 5 6 7",
    "0061 202A 05D1 202C 0020 0031 0020 0032;0;0;0 x 3 x 0 0 0 0;0 2 4 5 6 7",
    "0061 202B 0062 202C 0020 0031 0020 0032;0;0;0 x 2 x 1 2 1 2;0 7 6 5 4 2",
    "0061 202B 05D1 202C 0020 0031 0020 0032;0;0;0 x 1 x 1 2 1 2;0 7 6 5 4 2",
    "05D0 202A 0062 202C 0020 0031 0020 0032;1;1;1 x 2 x 2 2 2 2;2 4 5 6 7 0",
    "05D0 202A 05D1 202C 0020 0031 0020 0032;1;1;1 x 3 x 2 2 2 2;2 4 5 6 7 0",
    "05D0 202B 0062 202C 0020 0031 0020 0032;1;1;1 x 4 x 1 2 1 2;7 6 5 4 2 0",
    "05D0 202B 05D1 202C 0020 0031 0020 0032;1;1;1 x 3 x 1 2 1 2;7 6 5 4 2 0",
    "0061 202A 0062 202C 0020 0031 0020 0032;1;1;2 x 2 x 2 2 2 2;0 2 4 5 6 7",
    "0061 202A 05D1 202C 0020 0031 0020 0032;1;1;2 x 3 x 2 2 2 2;0 2 4 5 6 7",
    "0061 202B 0062 202C 0020 0031 0020 0032;1;1;2 x 4 x 1 2 1 2;7 6 5 4 0 2",
    "0061 202B 05D1 202C 0020 0031 0020 0032;1;1;2 x 3 x 1 2 1 2;7 6 5 4 0 2",
    "0061 202B 202B 202C 202C 0020 0031 0020 0032;1;1;2 x x x x 2 2 2 2;0 5 6 7 8",
    "0061 0028 05D0 005B 05D1 005D 0021 0029 0062;0;0;0 0 1 1 1 1 0 0 0;0 1 5 4 3 2 6 7 8",
    "0061 0028 05D0 005B 05D1 005D 0021 0029 0062;1;1;2 1 1 1 1 1 1 1 2;8 7 6 5 4 3 2 1 0",
    "05D0 0028 0061 005B 0062 005D 0021 0029 05D1;0;0;1 0 0 0 0 0 0 0 1;0 1 2 3 4 5 6 7 8",
    "05D0 0028 0061 005B 0062 005D 0021 0029 05D1;1;1;1 1 2 2 2 2 1 1 1;8 7 6 2 3 4 5 1 0",
];

#[test]
fn published_cases_are_ordered_as_unicode_says() {
    for case in CASES {
        let fields: Vec<&str> = case.split(';').collect();
        let chars: Vec<char> = fields[0]
            .split(' ')
            .map(|hex| char::from_u32(u32::from_str_radix(hex, 16).unwrap()).unwrap())
            .collect();
        let text: String = chars.iter().collect();
        let direction = match fields[1] {
            "0" => TextDirection::LeftToRight,
            "1" => TextDirection::RightToLeft,
            _ => TextDirection::Automatic,
        };
        let starts: Vec<usize> = text.char_indices().map(|(at, _)| at).collect();
        let info = ParagraphBidiInfo::new(&text, base_level(direction));
        assert_eq!(
            info.paragraph_level.number().to_string(),
            fields[2],
            "{case}"
        );
        let levels = info.reordered_levels(0..text.len());
        let expected: Vec<&str> = fields[3].split(' ').collect();
        for (at, level) in starts.iter().zip(&expected) {
            if *level != "x" {
                assert_eq!(levels[*at].number().to_string(), *level, "{case}");
            }
        }
        let order = VisualOrder::new(&text, direction);
        assert_eq!(order.right_to_left, fields[2] == "1", "{case}");
        if order.clusters.len() != chars.len() {
            // A mark stays with its letter, which is rule L3 and past what
            // these cases describe.
            continue;
        }
        let shown: Vec<String> = order
            .clusters
            .iter()
            .map(|cluster| starts.binary_search(&cluster.bytes.start).unwrap())
            .filter(|index| expected[*index] != "x")
            .map(|index| index.to_string())
            .collect();
        assert_eq!(shown.join(" "), fields[4], "{case}");
    }
}

/// Every place the caret stops at, as gaps from the left.
fn walk(text: &str, from: Caret, right: bool) -> Vec<usize> {
    let order = VisualOrder::new(text, TextDirection::Automatic);
    let mut caret = from;
    let mut gaps = vec![order.gap(caret)];
    loop {
        let next = order.step(caret, right);
        if next == caret {
            return gaps;
        }
        caret = next;
        gaps.push(order.gap(caret));
    }
}

#[test]
fn left_and_right_go_one_character_that_way_on_screen() {
    for text in ["abc", "שלום", "Hi שלום 25!", "שלום Ali 25", "שָׁלוֹם a"] {
        let order = VisualOrder::new(text, TextDirection::Automatic);
        let count = order.clusters.len();
        let start = Caret::default();
        let end = Caret {
            at: text.len(),
            before: true,
        };
        let (left, right) = if order.right_to_left {
            (end, start)
        } else {
            (start, end)
        };
        assert_eq!((order.gap(left), order.gap(right)), (0, count), "{text}");
        assert_eq!(
            walk(text, left, true),
            (0..=count).collect::<Vec<_>>(),
            "{text}"
        );
        assert_eq!(
            walk(text, right, false),
            (0..=count).rev().collect::<Vec<_>>(),
            "{text}"
        );
    }
}
