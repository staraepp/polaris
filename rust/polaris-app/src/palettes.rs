// Generated from the Electron app's `packages/shared/src/themePalettes.ts`.

#[derive(Clone, Copy, Debug)]
#[allow(dead_code)]
pub struct Palette {
    pub canvas: u32,
    pub surface: u32,
    pub surface_raised: u32,
    pub surface_overlay: u32,
    pub text: u32,
    pub text_muted: u32,
    pub muted_foreground: u32,
    pub border: u32,
    pub input: u32,
    pub accent: u32,
    pub accent_foreground: u32,
    pub accent_surface: u32,
    pub message_surface: u32,
    pub message_action: u32,
    pub message_action_foreground: u32,
    pub message_action_hover: u32,
    pub sidebar: u32,
    pub sidebar_foreground: u32,
    pub sidebar_row_hover: u32,
    pub sidebar_row_active: u32,
    pub error: u32,
    pub error_surface: u32,
    pub warning: u32,
    pub update: u32,
}

/// (id, label, light, dark)
pub const THEMES: &[(&str, &str, Palette, Palette)] = &[
    ("t3-chat", "T3 Chat", Palette { canvas: 0xfdf7fd, surface: 0xfaf3fb, surface_raised: 0xfdfafd, surface_overlay: 0xffffff, text: 0x501854, text_muted: 0xac1668, muted_foreground: 0x8d1255, border: 0xeee1ed, input: 0xe7c1dc, accent: 0xdb2777, accent_foreground: 0xffffff, accent_surface: 0xf3e6f5, message_surface: 0xf7def2, message_action: 0xdb2777, message_action_foreground: 0xffffff, message_action_hover: 0xc12269, sidebar: 0xf2e1f4, sidebar_foreground: 0x454554, sidebar_row_hover: 0xf8f8f7, sidebar_row_active: 0xf8f8f7, error: 0xf7086c, error_surface: 0xfde4f1, warning: 0xf59e0b, update: 0xdb2777 }, Palette { canvas: 0x1f1a24, surface: 0x29232d, surface_raised: 0x2c2631, surface_overlay: 0x100a0e, text: 0xf9f8fb, text_muted: 0xe7d0dd, muted_foreground: 0xe7d0dd, border: 0x27242c, input: 0x302029, accent: 0xa3004c, accent_foreground: 0xfbd0e8, accent_surface: 0x463753, message_surface: 0x2b2431, message_action: 0xa3004c, message_action_foreground: 0xfbd0e8, message_action_hover: 0xa2004c, sidebar: 0x171018, sidebar_foreground: 0xf4f4f5, sidebar_row_hover: 0x261922, sidebar_row_active: 0x261922, error: 0x9d174d, error_surface: 0x331a2b, warning: 0xf59e0b, update: 0xa3004c }),
    ("grove", "Grove", Palette { canvas: 0xf3f7f4, surface: 0xf3f7f4, surface_raised: 0xecefed, surface_overlay: 0xe7e9e8, text: 0x241523, text_muted: 0x746c73, muted_foreground: 0x6e696f, border: 0xcbd5d1, input: 0xbecbc5, accent: 0x1b7d50, accent_foreground: 0xfffaff, accent_surface: 0xd5e6dd, message_surface: 0xcce1d7, message_action: 0x8f6410, message_action_foreground: 0xfffaff, message_action_hover: 0x7e580e, sidebar: 0xe2ede7, sidebar_foreground: 0x241523, sidebar_row_hover: 0xcae0d5, sidebar_row_active: 0xbad7c9, error: 0xfb2c36, error_surface: 0xf4e7e5, warning: 0xfe9a00, update: 0x1b7d50 }, Palette { canvas: 0x1b2821, surface: 0x1b2821, surface_raised: 0x36413c, surface_overlay: 0x444d49, text: 0xfffaff, text_muted: 0x919595, muted_foreground: 0x9da5a2, border: 0x415f4f, input: 0x4f725f, accent: 0x69d69a, accent_foreground: 0x241523, accent_surface: 0x325c46, message_surface: 0x37664d, message_action: 0xe3b34e, message_action_foreground: 0x241523, message_action_hover: 0xe6bc63, sidebar: 0x21362b, sidebar_foreground: 0xfffaff, sidebar_row_hover: 0x2a4938, sidebar_row_active: 0x2f5641, error: 0xfb414a, error_surface: 0x3f2c28, warning: 0xfe9a00, update: 0x69d69a }),
    ("ocean", "Ocean", Palette { canvas: 0xf5f7f8, surface: 0xf5f7f8, surface_raised: 0xedeff1, surface_overlay: 0xe8e9eb, text: 0x241523, text_muted: 0x746c75, muted_foreground: 0x6f6873, border: 0xcdd4dc, input: 0xc0c9d4, accent: 0x2672af, accent_foreground: 0xfffaff, accent_surface: 0xd8e4ee, message_surface: 0xd0dfeb, message_action: 0x0a6f75, message_action_foreground: 0xfffaff, message_action_hover: 0x096267, sidebar: 0xe4ecf2, sidebar_foreground: 0x241523, sidebar_row_hover: 0xcdddea, sidebar_row_active: 0xbed4e5, error: 0xfb2c36, error_surface: 0xf5e6e9, warning: 0xfe9a00, update: 0x2672af }, Palette { canvas: 0x17212b, surface: 0x17212b, surface_raised: 0x333b45, surface_overlay: 0x414851, text: 0xfffaff, text_muted: 0x8d8f97, muted_foreground: 0x969ca6, border: 0x405567, input: 0x4f677b, accent: 0x70b9ee, accent_foreground: 0x241523, accent_surface: 0x324e66, message_surface: 0x375871, message_action: 0x5bd0d6, message_action_foreground: 0x241523, message_action_hover: 0x6fd6db, sidebar: 0x1e2d3b, sidebar_foreground: 0xfffaff, sidebar_row_hover: 0x283e50, sidebar_row_active: 0x2f495f, error: 0xfb414a, error_surface: 0x3c2630, warning: 0xfe9a00, update: 0x70b9ee }),
    ("ember", "Ember", Palette { canvas: 0xf9f7f5, surface: 0xf9f7f5, surface_raised: 0xf1efee, surface_overlay: 0xece9e9, text: 0x241523, text_muted: 0x766c74, muted_foreground: 0x74686f, border: 0xddd2ce, input: 0xd4c6c1, accent: 0xae552a, accent_foreground: 0xfffaff, accent_surface: 0xeee0d9, message_surface: 0xebdad1, message_action: 0xb23535, message_action_foreground: 0xfffaff, message_action_hover: 0x9d2f2f, sidebar: 0xf3eae5, sidebar_foreground: 0x241523, sidebar_row_hover: 0xead8cf, sidebar_row_active: 0xe5ccc0, error: 0xfb2c36, error_surface: 0xf9e7e6, warning: 0xfe9a00, update: 0xae552a }, Palette { canvas: 0x291e1a, surface: 0x291e1a, surface_raised: 0x433835, surface_overlay: 0x4f4543, text: 0xfffaff, text_muted: 0x968e8f, muted_foreground: 0xa59996, border: 0x664c3f, input: 0x7a5d4d, accent: 0xf09a64, accent_foreground: 0x241523, accent_surface: 0x644330, message_surface: 0x704b34, message_action: 0xf78a7a, message_action_foreground: 0x241523, message_action_hover: 0xf8988a, sidebar: 0x39281f, sidebar_foreground: 0xfffaff, sidebar_row_hover: 0x4f3528, sidebar_row_active: 0x5d3f2d, error: 0xfb414a, error_surface: 0x4a2321, warning: 0xfe9a00, update: 0xf09a64 }),
    ("iris", "Iris", Palette { canvas: 0xf8f7f9, surface: 0xf8f7f9, surface_raised: 0xf0eff2, surface_overlay: 0xebe9ed, text: 0x241523, text_muted: 0x766c76, muted_foreground: 0x726874, border: 0xd6d1de, input: 0xccc5d6, accent: 0x7253b9, accent_foreground: 0xfffaff, accent_surface: 0xe5e0f0, message_surface: 0xe0d9ee, message_action: 0xa82c87, message_action_foreground: 0xfffaff, message_action_hover: 0x942777, sidebar: 0xedeaf4, sidebar_foreground: 0x241523, sidebar_row_hover: 0xded8ed, sidebar_row_active: 0xd4cce8, error: 0xfb2c36, error_surface: 0xf8e6ea, warning: 0xfe9a00, update: 0x7253b9 }, Palette { canvas: 0x1d1929, surface: 0x1d1929, surface_raised: 0x383443, surface_overlay: 0x454250, text: 0xfffaff, text_muted: 0x8e8a95, muted_foreground: 0x9690a1, border: 0x4d4366, input: 0x5d527b, accent: 0x9d7df2, accent_foreground: 0x241523, accent_surface: 0x433765, message_surface: 0x4b3d72, message_action: 0xf099d8, message_action_foreground: 0x241523, message_action_hover: 0xf2a5dd, sidebar: 0x272139, sidebar_foreground: 0xfffaff, sidebar_row_hover: 0x352c4f, sidebar_row_active: 0x3f345e, error: 0xfb414a, error_surface: 0x40202e, warning: 0xfe9a00, update: 0x9d7df2 }),
];
