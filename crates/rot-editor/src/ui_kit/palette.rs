//! Semantic color roles (UX-STANDARDS §9). Panel code asks for a role such as
//! `surface` or `accent`, never a hex value.
use eframe::egui::Color32;

/// Chrome colors for one theme. `accent` is also used as text, so it must
/// remain readable on every surface. Primary actions have their own fill.
#[derive(Debug, PartialEq)]
pub struct Palette {
    pub background: Color32,
    /// Shelf for toolbar controls and dock tabs.
    pub chrome: Color32,
    pub surface: Color32,
    pub raised: Color32,
    pub hover: Color32,
    pub field: Color32,
    pub divider: Color32,
    pub control_border: Color32,
    pub text: Color32,
    pub secondary: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub primary: Color32,
    pub primary_hover: Color32,
    pub primary_pressed: Color32,
    pub on_primary: Color32,
    pub selection: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub error: Color32,
    pub axis: [Color32; 3],
}

pub(crate) const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

pub const DARK: Palette = Palette {
    background: rgb(0x151314),
    chrome: rgb(0x2c2327),
    surface: rgb(0x201d1e),
    raised: rgb(0x292527),
    hover: rgb(0x382e30),
    field: rgb(0x191617),
    divider: rgb(0x383032),
    control_border: rgb(0x827574),
    text: rgb(0xf1e8e3),
    secondary: rgb(0xb9adaa),
    accent: rgb(0xef9aa2),
    on_accent: rgb(0x151314),
    primary: rgb(0xa35346),
    primary_hover: rgb(0xb05c4d),
    primary_pressed: rgb(0x88453b),
    on_primary: rgb(0xffffff),
    selection: rgb(0x583439),
    success: rgb(0x9bddab),
    warning: rgb(0xffc078),
    error: rgb(0xff8291),
    axis: [rgb(0xffa2a7), rgb(0x9bddab), rgb(0xa7caff)],
};

/// Dark text and accents on pure-black panels; raised controls stay lifted.
pub const OLED_BLACK: Palette = Palette {
    background: rgb(0x000000),
    chrome: rgb(0x140e12),
    surface: rgb(0x000000),
    raised: rgb(0x121820),
    hover: rgb(0x1c242d),
    field: rgb(0x000000),
    divider: rgb(0x222b34),
    control_border: rgb(0x5f7384),
    selection: rgb(0x362127),
    ..DARK
};

/// Light chrome uses graphite text and deep oxide accents.
pub const LIGHT: Palette = Palette {
    background: rgb(0xeee6e1),
    chrome: rgb(0xe9dad7),
    surface: rgb(0xf7efeb),
    raised: rgb(0xffffff),
    hover: rgb(0xece1de),
    field: rgb(0xffffff),
    divider: rgb(0xd9c8c4),
    control_border: rgb(0x7e6967),
    text: rgb(0x151314),
    secondary: rgb(0x634f4d),
    accent: rgb(0x96373e),
    on_accent: rgb(0xffffff),
    primary: DARK.primary,
    primary_hover: DARK.primary_hover,
    primary_pressed: DARK.primary_pressed,
    on_primary: DARK.on_primary,
    selection: rgb(0xf0d9dc),
    success: rgb(0x2f6b3f),
    warning: rgb(0x8a5300),
    error: rgb(0xb3261e),
    axis: [rgb(0xb42318), rgb(0x2b7a0b), rgb(0x1f5fbf)],
};

/// Plain style: a neutral Unity/Unreal-like palette (UX-STANDARDS §9).
pub const PLAIN_DARK: Palette = Palette {
    background: rgb(0x1b1b1c),
    chrome: rgb(0x2d2d2f),
    surface: rgb(0x242425),
    raised: rgb(0x2d2d2f),
    hover: rgb(0x3a3a3d),
    field: rgb(0x161617),
    divider: rgb(0x37373a),
    control_border: rgb(0x7a7a80),
    text: rgb(0xe6e6e8),
    secondary: rgb(0xa9a9ae),
    accent: rgb(0x5aa2ea),
    on_accent: rgb(0x0b1622),
    primary: rgb(0x5aa2ea),
    primary_hover: rgb(0x7ab6ef),
    primary_pressed: rgb(0x4790d8),
    on_primary: rgb(0x0b1622),
    selection: rgb(0x1f3b57),
    success: rgb(0x6cc38a),
    warning: rgb(0xe8b454),
    error: rgb(0xf0736b),
    axis: DARK.axis,
};

/// Plain on pure black for OLED panels.
pub const PLAIN_OLED_BLACK: Palette = Palette {
    background: rgb(0x000000),
    chrome: rgb(0x141416),
    surface: rgb(0x000000),
    raised: rgb(0x141416),
    hover: rgb(0x1f1f22),
    field: rgb(0x000000),
    divider: rgb(0x262629),
    control_border: rgb(0x6c6c72),
    ..PLAIN_DARK
};

pub const PLAIN_LIGHT: Palette = Palette {
    background: rgb(0xececee),
    chrome: rgb(0xe8e8eb),
    surface: rgb(0xf6f6f7),
    raised: rgb(0xffffff),
    hover: rgb(0xe4e4e8),
    field: rgb(0xffffff),
    divider: rgb(0xd5d5d9),
    control_border: rgb(0x85858c),
    text: rgb(0x1a1a1c),
    secondary: rgb(0x55555c),
    // #1F6FCC from the standard fails 4.5:1 on `background`; one step darker.
    accent: rgb(0x1a62b6),
    on_accent: rgb(0xffffff),
    primary: rgb(0x1a62b6),
    primary_hover: rgb(0x1f6fcc),
    primary_pressed: rgb(0x1757a3),
    on_primary: rgb(0xffffff),
    selection: rgb(0xcfe3fa),
    success: rgb(0x1e7a3e),
    warning: rgb(0x8a5a00),
    error: rgb(0xb3261e),
    axis: LIGHT.axis,
};
