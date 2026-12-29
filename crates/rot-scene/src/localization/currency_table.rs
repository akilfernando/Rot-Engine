//! How each language writes an amount of money, copied from Unicode CLDR 49
//! (cldr-json 49.0.0, `cldr-numbers-full/main/<language>/numbers.json` and
//! `currencies.json`, and `cldr-core/supplemental/currencyData.json`) under
//! the Unicode license in `packaging/licenses`. Nobody who reads these
//! languages has reviewed the rows here.
//!
//! - `positive` and `negative`: `currencyFormats-numberSystem-latn.standard`,
//!   where `#` is the grouped amount and `\u{a4}` the symbol. Without a
//!   negative pattern of its own, a language puts `-` first.
//! - `symbols`: the `symbol` of each currency in use somewhere, where it is
//!   not the ISO code itself.
//! - [`DIGITS`]: `fractions`, the currencies in use without 2 decimals.
//!
//! A narrow no-break space (U+202F) is a no-break space here, as in
//! [`super::number`].

pub(super) struct MoneyRow {
    pub(super) language: &'static str,
    pub(super) positive: &'static str,
    pub(super) negative: &'static str,
    /// Sorted by code.
    pub(super) symbols: &'static [(&'static str, &'static str)],
}

/// Decimals by code, sorted. Every other currency has 2.
#[rustfmt::skip]
pub(super) const DIGITS: [(&str, u8); 37] = [
    ("AFN", 0), ("ALL", 0), ("BHD", 3), ("BIF", 0), ("CLP", 0), ("COP", 0), ("DJF", 0), ("GNF", 0),
    ("HUF", 0), ("IDR", 0), ("IQD", 0), ("IRR", 0), ("ISK", 0), ("JOD", 3), ("JPY", 0), ("KMF", 0),
    ("KPW", 0), ("KRW", 0), ("KWD", 3), ("LAK", 0), ("LBP", 0), ("LYD", 3), ("MGA", 0), ("MMK", 0),
    ("OMR", 3), ("PYG", 0), ("RWF", 0), ("SOS", 0), ("SYP", 0), ("TND", 3), ("UGX", 0), ("VND", 0),
    ("VUV", 0), ("XAF", 0), ("XOF", 0), ("XPF", 0), ("YER", 0),
];

#[rustfmt::skip]
pub(super) const MONEY_ROWS: [MoneyRow; 23] = [
    MoneyRow {
        language: "ar",
        positive: "\u{200f}#\u{a0}¤",
        negative: "\u{200f}-#\u{a0}¤",
        symbols: &[
            ("AED", "د.إ.\u{200f}"), ("AUD", "AU$"), ("BHD", "د.ب.\u{200f}"), ("BRL", "R$"), ("CAD", "CA$"), ("CNY", "CN¥"),
            ("DZD", "د.ج.\u{200f}"), ("EGP", "ج.م.\u{200f}"), ("EUR", "€"), ("GBP", "UK£"), ("HKD", "HK$"), ("ILS", "₪"),
            ("INR", "₹"), ("IQD", "د.ع.\u{200f}"), ("IRR", "ر.إ."), ("JOD", "د.أ.\u{200f}"), ("JPY", "JP¥"), ("KRW", "₩"),
            ("KWD", "د.ك.\u{200f}"), ("LBP", "ل.ل.\u{200f}"), ("LYD", "د.ل.\u{200f}"), ("MAD", "د.م.\u{200f}"), ("MRU", "أ.م."), ("MXN", "MX$"),
            ("NZD", "NZ$"), ("OMR", "ر.ع.\u{200f}"), ("QAR", "ر.ق.\u{200f}"), ("SAR", "ر.س.\u{200f}"), ("SDG", "ج.س."), ("SYP", "ل.س.\u{200f}"),
            ("THB", "฿"), ("TND", "د.ت.\u{200f}"), ("TWD", "NT$"), ("USD", "US$"), ("VND", "₫"), ("XAF", "FCFA"),
            ("XCD", "EC$"), ("XCG", "Cg."), ("XOF", "F\u{a0}CFA"), ("XPF", "CFPF"), ("YER", "ر.ي.\u{200f}"),
        ],
    },
    MoneyRow {
        language: "cs",
        positive: "#\u{a0}¤",
        negative: "-#\u{a0}¤",
        symbols: &[
            ("AUD", "AU$"), ("BRL", "R$"), ("CAD", "CA$"), ("CNY", "CN¥"), ("CZK", "Kč"), ("EUR", "€"),
            ("GBP", "£"), ("HKD", "HK$"), ("JPY", "JP¥"), ("KRW", "₩"), ("MXN", "MX$"), ("NZD", "NZ$"),
            ("TWD", "NT$"), ("USD", "US$"), ("XAF", "FCFA"), ("XCD", "EC$"), ("XCG", "Cg."), ("XOF", "F\u{a0}CFA"),
            ("XPF", "CFPF"),
        ],
    },
    MoneyRow {
        language: "de",
        positive: "#\u{a0}¤",
        negative: "-#\u{a0}¤",
        symbols: &[
            ("AUD", "AU$"), ("BRL", "R$"), ("CAD", "CA$"), ("CNY", "CN¥"), ("EUR", "€"), ("GBP", "£"),
            ("HKD", "HK$"), ("ILS", "₪"), ("INR", "₹"), ("JPY", "¥"), ("KRW", "₩"), ("MXN", "MX$"),
            ("NZD", "NZ$"), ("THB", "฿"), ("TWD", "NT$"), ("USD", "$"), ("VND", "₫"), ("XAF", "FCFA"),
            ("XCD", "EC$"), ("XCG", "Cg."), ("XOF", "F\u{a0}CFA"), ("XPF", "CFPF"),
        ],
    },
    MoneyRow {
        language: "en",
        positive: "¤#",
        negative: "-¤#",
        symbols: &[
            ("AUD", "A$"), ("BRL", "R$"), ("CAD", "CA$"), ("CNY", "CN¥"), ("EUR", "€"), ("GBP", "£"),
            ("HKD", "HK$"), ("ILS", "₪"), ("INR", "₹"), ("JPY", "¥"), ("KRW", "₩"), ("MXN", "MX$"),
            ("NZD", "NZ$"), ("PHP", "₱"), ("TWD", "NT$"), ("USD", "$"), ("VND", "₫"), ("XAF", "FCFA"),
            ("XCD", "EC$"), ("XCG", "Cg."), ("XOF", "F\u{a0}CFA"), ("XPF", "CFPF"),
        ],
    },
    MoneyRow {
        language: "es",
        positive: "#\u{a0}¤",
        negative: "-#\u{a0}¤",
        symbols: &[
            ("EUR", "€"), ("THB", "฿"), ("USD", "US$"), ("VND", "₫"), ("XCG", "Cg."), ("XPF", "CFPF"),
        ],
    },
    MoneyRow {
        language: "fi",
        positive: "#\u{a0}¤",
        negative: "-#\u{a0}¤",
        symbols: &[
            ("EUR", "€"), ("GBP", "£"), ("JPY", "¥"), ("USD", "$"), ("XAF", "FCFA"), ("XCG", "Cg."),
            ("XOF", "F\u{a0}CFA"),
        ],
    },
    MoneyRow {
        language: "fr",
        positive: "#\u{a0}¤",
        negative: "-#\u{a0}¤",
        symbols: &[
            ("ARS", "$AR"), ("AUD", "$AU"), ("BMD", "$BM"), ("BND", "$BN"), ("BRL", "R$"), ("BZD", "$BZ"),
            ("CAD", "$CA"), ("CLP", "$CL"), ("COP", "$CO"), ("EUR", "€"), ("FJD", "$FJ"), ("FKP", "£FK"),
            ("GBP", "£GB"), ("GIP", "£GI"), ("ILS", "₪"), ("INR", "₹"), ("KRW", "₩"), ("LBP", "£LB"),
            ("MXN", "$MX"), ("NAD", "$NA"), ("NZD", "$NZ"), ("SBD", "$SB"), ("SGD", "$SG"), ("SRD", "$SR"),
            ("TTD", "$TT"), ("USD", "$US"), ("UYU", "$UY"), ("VND", "₫"), ("WST", "$WS"), ("XAF", "FCFA"),
            ("XCG", "Cg."), ("XOF", "F\u{a0}CFA"), ("XPF", "FCFP"),
        ],
    },
    MoneyRow {
        language: "id",
        positive: "¤#",
        negative: "-¤#",
        symbols: &[
            ("AUD", "AU$"), ("BRL", "R$"), ("CAD", "CA$"), ("CNY", "CN¥"), ("EUR", "€"), ("GBP", "£"),
            ("HKD", "HK$"), ("IDR", "Rp"), ("ILS", "₪"), ("INR", "Rs"), ("JPY", "JP¥"), ("KRW", "₩"),
            ("MXN", "MX$"), ("NZD", "NZ$"), ("THB", "฿"), ("TWD", "NT$"), ("USD", "US$"), ("VND", "₫"),
            ("XAF", "FCFA"), ("XCD", "EC$"), ("XCG", "Cg."), ("XOF", "F\u{a0}CFA"), ("XPF", "CFPF"),
        ],
    },
    MoneyRow {
        language: "it",
        positive: "#\u{a0}¤",
        negative: "-#\u{a0}¤",
        symbols: &[
            ("AUD", "A$"), ("CAD", "CA$"), ("CNY", "CN¥"), ("EUR", "€"), ("GBP", "£"), ("ILS", "₪"),
            ("NZD", "NZ$"), ("PHP", "₱"), ("THB", "฿"), ("XAF", "FCFA"), ("XCD", "EC$"), ("XCG", "Cf"),
            ("XOF", "F\u{a0}CFA"), ("XPF", "CFPF"),
        ],
    },
    MoneyRow {
        language: "ja",
        positive: "¤#",
        negative: "-¤#",
        symbols: &[
            ("AUD", "A$"), ("BRL", "R$"), ("CAD", "CA$"), ("CNY", "元"), ("EUR", "€"), ("GBP", "£"),
            ("HKD", "HK$"), ("ILS", "₪"), ("INR", "₹"), ("JPY", "￥"), ("KRW", "₩"), ("MXN", "MX$"),
            ("NZD", "NZ$"), ("TWD", "NT$"), ("USD", "$"), ("VND", "₫"), ("XAF", "FCFA"), ("XCD", "EC$"),
            ("XCG", "Cg"), ("XOF", "F\u{a0}CFA"), ("XPF", "CFPF"),
        ],
    },
    MoneyRow {
        language: "ko",
        positive: "¤#",
        negative: "-¤#",
        symbols: &[
            ("AUD", "AU$"), ("BRL", "R$"), ("CAD", "CA$"), ("CNY", "CN¥"), ("EUR", "€"), ("GBP", "£"),
            ("HKD", "HK$"), ("ILS", "₪"), ("INR", "₹"), ("JPY", "JP¥"), ("KRW", "₩"), ("MXN", "MX$"),
            ("NZD", "NZ$"), ("TWD", "NT$"), ("USD", "US$"), ("VND", "₫"), ("XAF", "FCFA"), ("XCD", "EC$"),
            ("XCG", "Cg."), ("XOF", "F\u{a0}CFA"), ("XPF", "CFPF"),
        ],
    },
    MoneyRow {
        language: "nl",
        positive: "¤\u{a0}#",
        negative: "¤\u{a0}-#",
        symbols: &[
            ("AUD", "AU$"), ("BRL", "R$"), ("CAD", "C$"), ("CNY", "CN¥"), ("EUR", "€"), ("FJD", "FJ$"),
            ("GBP", "£"), ("HKD", "HK$"), ("ILS", "₪"), ("INR", "₹"), ("JPY", "JP¥"), ("KRW", "₩"),
            ("MXN", "MX$"), ("NZD", "NZ$"), ("SBD", "SI$"), ("THB", "฿"), ("TWD", "NT$"), ("USD", "US$"),
            ("VND", "₫"), ("XAF", "FCFA"), ("XCD", "EC$"), ("XCG", "Cg."), ("XOF", "F\u{a0}CFA"), ("ZWG", "ZiG"),
        ],
    },
    MoneyRow {
        language: "pl",
        positive: "#\u{a0}¤",
        negative: "-#\u{a0}¤",
        symbols: &[
            ("BRL", "R$"), ("EUR", "€"), ("PLN", "zł"), ("XAF", "FCFA"), ("XCD", "EC$"), ("XOF", "F\u{a0}CFA"),
            ("XPF", "CFPF"),
        ],
    },
    MoneyRow {
        language: "pt",
        positive: "¤\u{a0}#",
        negative: "-¤\u{a0}#",
        symbols: &[
            ("AUD", "AU$"), ("BRL", "R$"), ("CAD", "CA$"), ("CNY", "CN¥"), ("EUR", "€"), ("GBP", "£"),
            ("HKD", "HK$"), ("ILS", "₪"), ("INR", "₹"), ("JPY", "JP¥"), ("KRW", "₩"), ("MXN", "MX$"),
            ("NZD", "NZ$"), ("THB", "฿"), ("TWD", "NT$"), ("USD", "US$"), ("VND", "₫"), ("XAF", "FCFA"),
            ("XCD", "EC$"), ("XCG", "Cg."), ("XOF", "F\u{a0}CFA"), ("XPF", "CFPF"),
        ],
    },
    MoneyRow {
        language: "pt-PT",
        positive: "#\u{a0}¤",
        negative: "-#\u{a0}¤",
        symbols: &[
            ("AUD", "AU$"), ("BRL", "R$"), ("CAD", "CA$"), ("CNY", "CN¥"), ("EUR", "€"), ("GBP", "£"),
            ("HKD", "HK$"), ("ILS", "₪"), ("INR", "₹"), ("JPY", "JP¥"), ("KRW", "₩"), ("MXN", "MX$"),
            ("NZD", "NZ$"), ("THB", "฿"), ("TWD", "NT$"), ("USD", "US$"), ("VND", "₫"), ("XAF", "FCFA"),
            ("XCD", "EC$"), ("XCG", "Cg."), ("XOF", "F\u{a0}CFA"), ("XPF", "CFPF"),
        ],
    },
    MoneyRow {
        language: "ru",
        positive: "#\u{a0}¤",
        negative: "-#\u{a0}¤",
        symbols: &[
            ("AUD", "A$"), ("BRL", "R$"), ("CAD", "CA$"), ("CNY", "CN¥"), ("EUR", "€"), ("GBP", "£"),
            ("HKD", "HK$"), ("ILS", "₪"), ("INR", "₹"), ("JPY", "¥"), ("KRW", "₩"), ("MXN", "MX$"),
            ("NZD", "NZ$"), ("RUB", "₽"), ("THB", "฿"), ("TMT", "ТМТ"), ("TWD", "NT$"), ("UAH", "₴"),
            ("USD", "$"), ("VND", "₫"), ("XAF", "FCFA"), ("XCD", "EC$"), ("XCG", "Cg"), ("XOF", "F\u{a0}CFA"),
            ("XPF", "CFPF"),
        ],
    },
    MoneyRow {
        language: "sk",
        positive: "#\u{a0}¤",
        negative: "-#\u{a0}¤",
        symbols: &[
            ("EUR", "€"), ("ILS", "NIS"), ("MXN", "MX$"), ("XAF", "FCFA"), ("XCD", "EC$"), ("XCG", "Cg"),
            ("XOF", "F\u{a0}CFA"), ("XPF", "CFPF"),
        ],
    },
    MoneyRow {
        language: "sv",
        positive: "#\u{a0}¤",
        negative: "-#\u{a0}¤",
        symbols: &[
            ("BBD", "Bds$"), ("BMD", "BM$"), ("BRL", "BR$"), ("BSD", "BS$"), ("BZD", "BZ$"), ("CAD", "CA$"),
            ("DKK", "Dkr"), ("DOP", "RD$"), ("EGP", "EG£"), ("EUR", "€"), ("ILS", "₪"), ("ISK", "Ikr"),
            ("JMD", "JM$"), ("MXN", "MX$"), ("NOK", "Nkr"), ("SEK", "kr"), ("USD", "US$"), ("XAF", "FCFA"),
            ("XCD", "EC$"), ("XOF", "F\u{a0}CFA"), ("XPF", "CFPF"),
        ],
    },
    MoneyRow {
        language: "th",
        positive: "¤#",
        negative: "-¤#",
        symbols: &[
            ("AUD", "AU$"), ("BRL", "R$"), ("CAD", "CA$"), ("CNY", "CN¥"), ("EUR", "€"), ("GBP", "£"),
            ("HKD", "HK$"), ("ILS", "₪"), ("INR", "₹"), ("JPY", "¥"), ("KRW", "₩"), ("MXN", "MX$"),
            ("NZD", "NZ$"), ("THB", "฿"), ("TWD", "NT$"), ("USD", "US$"), ("VND", "₫"), ("XAF", "FCFA"),
            ("XCD", "EC$"), ("XCG", "Cg."), ("XOF", "F\u{a0}CFA"), ("XPF", "CFPF"),
        ],
    },
    MoneyRow {
        language: "tr",
        positive: "¤#",
        negative: "-¤#",
        symbols: &[
            ("AUD", "AU$"), ("BRL", "R$"), ("CAD", "CA$"), ("CNY", "CN¥"), ("EUR", "€"), ("GBP", "£"),
            ("HKD", "HK$"), ("ILS", "₪"), ("INR", "₹"), ("JPY", "¥"), ("KRW", "₩"), ("MXN", "MX$"),
            ("NZD", "NZ$"), ("THB", "฿"), ("TRY", "₺"), ("TWD", "NT$"), ("USD", "$"), ("VND", "₫"),
            ("XAF", "FCFA"), ("XCD", "EC$"), ("XCG", "Cg."), ("XOF", "F\u{a0}CFA"), ("XPF", "CFPF"),
        ],
    },
    MoneyRow {
        language: "uk",
        positive: "#\u{a0}¤",
        negative: "-#\u{a0}¤",
        symbols: &[
            ("JPY", "¥"), ("UAH", "₴"), ("XAF", "FCFA"), ("XCG", "Cg."), ("XOF", "F\u{a0}CFA"), ("XPF", "CFPF"),
        ],
    },
    MoneyRow {
        language: "vi",
        positive: "#\u{a0}¤",
        negative: "-#\u{a0}¤",
        symbols: &[
            ("AUD", "AU$"), ("BRL", "R$"), ("CAD", "CA$"), ("CNY", "CN¥"), ("EUR", "€"), ("GBP", "£"),
            ("HKD", "HK$"), ("ILS", "₪"), ("INR", "₹"), ("JPY", "¥"), ("KRW", "₩"), ("MXN", "MX$"),
            ("NZD", "NZ$"), ("THB", "฿"), ("TWD", "NT$"), ("USD", "US$"), ("VND", "₫"), ("XAF", "FCFA"),
            ("XCD", "EC$"), ("XCG", "Cg."), ("XOF", "F\u{a0}CFA"), ("XPF", "CFPF"),
        ],
    },
    MoneyRow {
        language: "zh",
        positive: "¤#",
        negative: "-¤#",
        symbols: &[
            ("AUD", "AU$"), ("BRL", "R$"), ("CAD", "CA$"), ("CNY", "¥"), ("EUR", "€"), ("GBP", "£"),
            ("HKD", "HK$"), ("ILS", "₪"), ("INR", "₹"), ("JPY", "JP¥"), ("KRW", "₩"), ("MXN", "MX$"),
            ("NZD", "NZ$"), ("TWD", "NT$"), ("USD", "US$"), ("VND", "₫"), ("XAF", "FCFA"), ("XCD", "EC$"),
            ("XCG", "Cg."), ("XOF", "F\u{a0}CFA"), ("XPF", "CFPF"),
        ],
    },
];
