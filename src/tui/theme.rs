use ratatui::{
    style::{Color, Modifier, Style},
    text::Span,
};

pub const AVAILABLE_THEMES: [&str; 10] = [
    "Mocha",
    "Latte",
    "Macchiato",
    "Frappe",
    "Nord",
    "TokyoNight",
    "Dracula",
    "Gruvbox",
    "RosePine",
    "HighContrast",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeKind {
    Mocha,
    Latte,
    Macchiato,
    Frappe,
    Nord,
    TokyoNight,
    Dracula,
    Gruvbox,
    RosePine,
    HighContrast,
}

impl ThemeKind {
    pub const ALL: [Self; 10] = [
        Self::Mocha,
        Self::Latte,
        Self::Macchiato,
        Self::Frappe,
        Self::Nord,
        Self::TokyoNight,
        Self::Dracula,
        Self::Gruvbox,
        Self::RosePine,
        Self::HighContrast,
    ];

    pub fn parse(s: &str) -> Self {
        let normalized = s.to_ascii_lowercase().replace(['-', '_'], "");
        match normalized.as_str() {
            "latte" | "light" => ThemeKind::Latte,
            "macchiato" => ThemeKind::Macchiato,
            "frappe" => ThemeKind::Frappe,
            "nord" => ThemeKind::Nord,
            "tokyonight" => ThemeKind::TokyoNight,
            "dracula" => ThemeKind::Dracula,
            "gruvbox" | "gruvboxdark" => ThemeKind::Gruvbox,
            "rosepine" => ThemeKind::RosePine,
            "highcontrast" | "hc" => ThemeKind::HighContrast,
            "catppuccin" | "mocha" => ThemeKind::Mocha,
            _ => {
                if !normalized.is_empty() {
                    log::warn!("unknown theme '{s}', falling back to Mocha");
                }
                ThemeKind::Mocha
            }
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            ThemeKind::Mocha => "Mocha",
            ThemeKind::Latte => "Latte",
            ThemeKind::Macchiato => "Macchiato",
            ThemeKind::Frappe => "Frappe",
            ThemeKind::Nord => "Nord",
            ThemeKind::TokyoNight => "TokyoNight",
            ThemeKind::Dracula => "Dracula",
            ThemeKind::Gruvbox => "Gruvbox",
            ThemeKind::RosePine => "RosePine",
            ThemeKind::HighContrast => "HighContrast",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Theme {
    pub border: Style,
    pub border_focus: Style,
    pub text: Style,
    pub text_dim: Style,
    pub title: Style,
    pub highlight: Style,
    pub header: Style,
    pub error: Style,
    pub success: Style,
    pub shortcut: Style,
    pub overlay: Style,
    pub rating: Style,
    pub accent: Style,
    pub muted: Style,
    pub teal: Style,
    pub lavender: Style,
    pub sapphire: Style,
    pub subtext1: Style,
    pub base: Color,
    pub rosewater: Style,
    pub surface0: Style,
    pub surface1: Style,
    pub surface2: Style,
    pub overlay0: Style,
    pub overlay1: Style,
    pub is_light: bool,
}

impl Default for Theme {
    fn default() -> Self {
        Self::mocha()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorSupport {
    NoColor,
    Truecolor,
    Color256,
    Basic,
}
impl ColorSupport {
    pub fn current() -> Self {
        static CACHED: std::sync::LazyLock<ColorSupport> = std::sync::LazyLock::new(|| {
            if std::env::var("NO_COLOR").is_ok_and(|v| !v.is_empty()) {
                return ColorSupport::NoColor;
            }
            if std::env::var("WT_SESSION").is_ok()
                || std::env::var("WEZTERM_EXECUTABLE").is_ok()
                || std::env::var("ALACRITTY_WINDOW_ID").is_ok()
                || std::env::var("ALACRITTY_SOCKET").is_ok()
                || std::env::var("TILIX_ID").is_ok()
                || std::env::var("TERMUX_VERSION").is_ok()
                || std::env::var("KONSOLE_VERSION").is_ok()
                || std::env::var("VTE_VERSION")
                    .ok()
                    .is_some_and(|v| is_vte_version_truecolor(&v))
            {
                return ColorSupport::Truecolor;
            }
            let colorterm = std::env::var("COLORTERM").unwrap_or_default();
            let term = std::env::var("TERM").unwrap_or_default();
            let term_program = std::env::var("TERM_PROGRAM").unwrap_or_default();
            classify_terminal(&colorterm, &term, &term_program)
        });
        *CACHED
    }
    pub fn label(&self) -> &'static str {
        match self {
            ColorSupport::Truecolor => "TrueColor (24-bit RGB)",
            ColorSupport::Color256 => "256 Colors (8-bit ANSI)",
            ColorSupport::Basic => "Basic (16 Colors)",
            ColorSupport::NoColor => "No Color (Monochrome)",
        }
    }
}

pub(crate) fn is_vte_version_truecolor(vte_version: &str) -> bool {
    vte_version.parse::<u32>().ok().is_some_and(|v| v >= 3600)
}

pub(crate) fn classify_terminal(colorterm: &str, term: &str, term_program: &str) -> ColorSupport {
    let colorterm = colorterm.to_lowercase();
    let term = term.to_lowercase();
    let term_program = term_program.to_lowercase();
    let truecolor = colorterm == "truecolor"
        || colorterm == "24bit"
        || term.contains("truecolor")
        || term.contains("kitty")
        || term.contains("ghostty")
        || term.starts_with("foot")
        || term.contains("alacritty")
        || term_program == "iterm.app"
        || term_program == "hyper"
        || term_program == "tabby"
        || term_program == "wezterm"
        || term_program == "warpterminal"
        || term_program == "warp"
        || term_program == "vscode"
        || term_program == "ghostty"
        || term_program == "konsole"
        || term_program == "xfce4-terminal";
    let basic =
        term == "dumb" || term == "linux" || term.contains("fbterm") || term.starts_with("vt");
    let apple_term = term.contains("apple") || term_program == "apple_terminal";
    let has_256 = term.contains("256") || term.contains("xterm") || term.contains("screen");
    if basic || (apple_term && !has_256) || (term == "xterm" && !truecolor) {
        ColorSupport::Basic
    } else if truecolor {
        ColorSupport::Truecolor
    } else if has_256 || cfg!(target_os = "windows") {
        ColorSupport::Color256
    } else {
        ColorSupport::Basic
    }
}
pub fn theme_color(style: Style, fallback: Color) -> Color {
    style.fg.unwrap_or(fallback)
}

#[derive(Debug, Clone, Copy)]
struct Palette {
    border: (u8, u8, u8),
    border_focus: (u8, u8, u8),
    text: (u8, u8, u8),
    text_dim: (u8, u8, u8),
    title: (u8, u8, u8),
    highlight: (u8, u8, u8),
    header: (u8, u8, u8),
    error: (u8, u8, u8),
    success: (u8, u8, u8),
    shortcut: (u8, u8, u8),
    overlay: (u8, u8, u8),
    rating: (u8, u8, u8),
    accent: (u8, u8, u8),
    muted: (u8, u8, u8),
    teal: (u8, u8, u8),
    lavender: (u8, u8, u8),
    sapphire: (u8, u8, u8),
    subtext1: (u8, u8, u8),
    base: (u8, u8, u8),
    rosewater: (u8, u8, u8),
    surface0: (u8, u8, u8),
    surface1: (u8, u8, u8),
    surface2: (u8, u8, u8),
    overlay0: (u8, u8, u8),
    overlay1: (u8, u8, u8),
    is_light: bool,
}

const MOCHA_PALETTE: Palette = Palette {
    border: (88, 91, 112),
    border_focus: (137, 180, 250),
    text: (205, 214, 244),
    text_dim: (166, 173, 200),
    title: (203, 166, 247),
    highlight: (137, 180, 250),
    header: (245, 194, 231),
    error: (243, 139, 168),
    success: (166, 227, 161),
    shortcut: (250, 179, 135),
    overlay: (108, 112, 134),
    rating: (249, 226, 175),
    accent: (137, 220, 235),
    muted: (88, 91, 112),
    teal: (148, 226, 213),
    lavender: (180, 190, 254),
    sapphire: (116, 199, 236),
    subtext1: (186, 194, 222),
    base: (30, 30, 46),
    rosewater: (245, 224, 220),
    surface0: (56, 58, 74),
    surface1: (73, 76, 94),
    surface2: (88, 91, 112),
    overlay0: (108, 112, 134),
    overlay1: (127, 132, 156),
    is_light: false,
};

const LATTE_PALETTE: Palette = Palette {
    border: (140, 143, 161),
    border_focus: (20, 80, 200),
    text: (76, 79, 105),
    text_dim: (98, 101, 121),
    title: (136, 57, 239),
    highlight: (20, 80, 200),
    header: (183, 92, 158),
    error: (210, 15, 57),
    success: (42, 120, 28),
    shortcut: (168, 66, 0),
    overlay: (108, 111, 133),
    rating: (140, 85, 0),
    accent: (20, 110, 118),
    muted: (108, 111, 133),
    teal: (20, 110, 118),
    lavender: (60, 80, 210),
    sapphire: (22, 111, 125),
    subtext1: (92, 95, 119),
    base: (239, 241, 245),
    rosewater: (220, 138, 120),
    surface0: (204, 208, 218),
    surface1: (188, 192, 204),
    surface2: (172, 176, 190),
    overlay0: (108, 111, 133),
    overlay1: (92, 95, 119),
    is_light: true,
};

const MACCHIATO_PALETTE: Palette = Palette {
    border: (91, 96, 120),
    border_focus: (138, 173, 244),
    text: (202, 211, 245),
    text_dim: (165, 173, 203),
    title: (198, 160, 246),
    highlight: (138, 173, 244),
    header: (245, 189, 230),
    error: (237, 135, 150),
    success: (166, 218, 149),
    shortcut: (245, 169, 127),
    overlay: (110, 115, 141),
    rating: (238, 212, 159),
    accent: (125, 196, 228),
    muted: (91, 96, 120),
    teal: (139, 213, 202),
    lavender: (183, 189, 248),
    sapphire: (125, 196, 228),
    subtext1: (184, 192, 224),
    base: (36, 39, 58),
    rosewater: (244, 219, 214),
    surface0: (54, 58, 79),
    surface1: (73, 77, 100),
    surface2: (91, 96, 120),
    overlay0: (110, 115, 141),
    overlay1: (128, 135, 162),
    is_light: false,
};

const FRAPPE_PALETTE: Palette = Palette {
    border: (98, 104, 128),
    border_focus: (140, 170, 238),
    text: (198, 208, 245),
    text_dim: (165, 173, 206),
    title: (202, 158, 230),
    highlight: (140, 170, 238),
    header: (244, 184, 228),
    error: (231, 130, 132),
    success: (166, 209, 137),
    shortcut: (239, 159, 118),
    overlay: (115, 121, 148),
    rating: (229, 200, 144),
    accent: (129, 200, 190),
    muted: (98, 104, 128),
    teal: (129, 200, 190),
    lavender: (186, 187, 241),
    sapphire: (133, 193, 220),
    subtext1: (181, 191, 226),
    base: (48, 52, 70),
    rosewater: (242, 213, 207),
    surface0: (65, 69, 89),
    surface1: (81, 87, 109),
    surface2: (98, 104, 128),
    overlay0: (115, 121, 148),
    overlay1: (131, 139, 167),
    is_light: false,
};

const NORD_PALETTE: Palette = Palette {
    border: (67, 76, 94),
    border_focus: (136, 192, 208),
    text: (216, 222, 233),
    text_dim: (155, 162, 173),
    title: (180, 142, 173),
    highlight: (136, 192, 208),
    header: (163, 190, 140),
    error: (191, 97, 106),
    success: (163, 190, 140),
    shortcut: (208, 135, 112),
    overlay: (76, 86, 106),
    rating: (235, 203, 139),
    accent: (143, 188, 187),
    muted: (67, 76, 94),
    teal: (143, 188, 187),
    lavender: (129, 161, 193),
    sapphire: (94, 129, 172),
    subtext1: (229, 233, 240),
    base: (46, 52, 64),
    rosewater: (216, 222, 233),
    surface0: (59, 66, 82),
    surface1: (67, 76, 94),
    surface2: (76, 86, 106),
    overlay0: (94, 106, 131),
    overlay1: (114, 126, 151),
    is_light: false,
};

const TOKYO_NIGHT_PALETTE: Palette = Palette {
    border: (56, 62, 90),
    border_focus: (122, 162, 247),
    text: (192, 202, 245),
    text_dim: (169, 177, 214),
    title: (187, 154, 247),
    highlight: (122, 162, 247),
    header: (255, 158, 100),
    error: (247, 118, 142),
    success: (158, 206, 106),
    shortcut: (255, 158, 100),
    overlay: (86, 95, 137),
    rating: (224, 175, 104),
    accent: (42, 203, 213),
    muted: (56, 62, 90),
    teal: (115, 218, 202),
    lavender: (187, 154, 247),
    sapphire: (125, 207, 255),
    subtext1: (169, 177, 214),
    base: (26, 27, 38),
    rosewater: (224, 175, 104),
    surface0: (31, 35, 53),
    surface1: (41, 46, 66),
    surface2: (65, 72, 104),
    overlay0: (86, 95, 137),
    overlay1: (106, 115, 157),
    is_light: false,
};

const DRACULA_PALETTE: Palette = Palette {
    border: (98, 114, 164),
    border_focus: (189, 147, 249),
    text: (248, 248, 242),
    text_dim: (158, 164, 186),
    title: (189, 147, 249),
    highlight: (139, 233, 253),
    header: (255, 121, 198),
    error: (255, 85, 85),
    success: (80, 250, 123),
    shortcut: (255, 184, 108),
    overlay: (98, 114, 164),
    rating: (241, 250, 140),
    accent: (139, 233, 253),
    muted: (98, 114, 164),
    teal: (139, 233, 253),
    lavender: (189, 147, 249),
    sapphire: (139, 233, 253),
    subtext1: (248, 248, 242),
    base: (40, 42, 54),
    rosewater: (248, 248, 242),
    surface0: (68, 71, 90),
    surface1: (80, 84, 106),
    surface2: (98, 114, 164),
    overlay0: (98, 114, 164),
    overlay1: (110, 126, 176),
    is_light: false,
};

const GRUVBOX_PALETTE: Palette = Palette {
    border: (102, 92, 84),
    border_focus: (250, 189, 47),
    text: (235, 219, 178),
    text_dim: (168, 153, 132),
    title: (211, 134, 155),
    highlight: (142, 192, 124),
    header: (254, 128, 25),
    error: (251, 73, 52),
    success: (184, 187, 38),
    shortcut: (250, 189, 47),
    overlay: (146, 131, 116),
    rating: (250, 189, 47),
    accent: (142, 192, 124),
    muted: (102, 92, 84),
    teal: (142, 192, 124),
    lavender: (211, 134, 155),
    sapphire: (131, 165, 152),
    subtext1: (235, 219, 178),
    base: (40, 40, 40),
    rosewater: (235, 219, 178),
    surface0: (60, 56, 54),
    surface1: (80, 73, 69),
    surface2: (102, 92, 84),
    overlay0: (124, 111, 100),
    overlay1: (146, 131, 116),
    is_light: false,
};

const ROSE_PINE_PALETTE: Palette = Palette {
    border: (110, 106, 134),
    border_focus: (196, 167, 231),
    text: (224, 222, 244),
    text_dim: (144, 140, 170),
    title: (196, 167, 231),
    highlight: (156, 207, 216),
    header: (235, 188, 186),
    error: (235, 111, 146),
    success: (156, 207, 216),
    shortcut: (246, 193, 119),
    overlay: (110, 106, 134),
    rating: (246, 193, 119),
    accent: (49, 116, 143),
    muted: (110, 106, 134),
    teal: (49, 116, 143),
    lavender: (196, 167, 231),
    sapphire: (156, 207, 216),
    subtext1: (224, 222, 244),
    base: (25, 23, 36),
    rosewater: (224, 222, 244),
    surface0: (31, 29, 46),
    surface1: (38, 35, 58),
    surface2: (110, 106, 134),
    overlay0: (110, 106, 134),
    overlay1: (144, 140, 170),
    is_light: false,
};
const HIGH_CONTRAST_PALETTE: Palette = Palette {
    border: (170, 170, 170),
    border_focus: (255, 255, 0),
    text: (255, 255, 255),
    text_dim: (212, 212, 212),
    title: (255, 255, 0),
    highlight: (0, 255, 255),
    header: (255, 255, 255),
    error: (255, 85, 85),
    success: (85, 255, 85),
    shortcut: (255, 255, 0),
    overlay: (170, 170, 170),
    rating: (255, 215, 0),
    accent: (0, 255, 255),
    muted: (170, 170, 170),
    teal: (0, 255, 255),
    lavender: (255, 255, 255),
    sapphire: (85, 170, 255),
    subtext1: (230, 230, 230),
    base: (0, 0, 0),
    rosewater: (255, 255, 255),
    surface0: (17, 17, 17),
    surface1: (34, 34, 34),
    surface2: (51, 51, 51),
    overlay0: (128, 128, 128),
    overlay1: (170, 170, 170),
    is_light: false,
};

impl Theme {
    fn from_palette(p: Palette) -> Self {
        Self {
            border: Style::default().fg(cp(p.border.0, p.border.1, p.border.2)),
            border_focus: Style::default().fg(cp(
                p.border_focus.0,
                p.border_focus.1,
                p.border_focus.2,
            )),
            text: Style::default().fg(cp(p.text.0, p.text.1, p.text.2)),
            text_dim: Style::default().fg(cp(p.text_dim.0, p.text_dim.1, p.text_dim.2)),
            title: Style::default()
                .fg(cp(p.title.0, p.title.1, p.title.2))
                .add_modifier(Modifier::BOLD),
            highlight: Style::default()
                .fg(cp(p.highlight.0, p.highlight.1, p.highlight.2))
                .add_modifier(Modifier::BOLD),
            header: Style::default()
                .fg(cp(p.header.0, p.header.1, p.header.2))
                .add_modifier(Modifier::BOLD),
            error: Style::default().fg(cp(p.error.0, p.error.1, p.error.2)),
            success: Style::default().fg(cp(p.success.0, p.success.1, p.success.2)),
            shortcut: Style::default().fg(cp(p.shortcut.0, p.shortcut.1, p.shortcut.2)),
            overlay: Style::default().fg(cp(p.overlay.0, p.overlay.1, p.overlay.2)),
            rating: Style::default().fg(cp(p.rating.0, p.rating.1, p.rating.2)),
            accent: Style::default()
                .fg(cp(p.accent.0, p.accent.1, p.accent.2))
                .add_modifier(Modifier::BOLD),
            muted: Style::default().fg(cp(p.muted.0, p.muted.1, p.muted.2)),
            teal: Style::default().fg(cp(p.teal.0, p.teal.1, p.teal.2)),
            lavender: Style::default().fg(cp(p.lavender.0, p.lavender.1, p.lavender.2)),
            sapphire: Style::default().fg(cp(p.sapphire.0, p.sapphire.1, p.sapphire.2)),
            subtext1: Style::default().fg(cp(p.subtext1.0, p.subtext1.1, p.subtext1.2)),
            rosewater: Style::default().fg(cp(p.rosewater.0, p.rosewater.1, p.rosewater.2)),
            surface0: Style::default().fg(cp(p.surface0.0, p.surface0.1, p.surface0.2)),
            surface1: Style::default().fg(cp(p.surface1.0, p.surface1.1, p.surface1.2)),
            surface2: Style::default().fg(cp(p.surface2.0, p.surface2.1, p.surface2.2)),
            overlay0: Style::default().fg(cp(p.overlay0.0, p.overlay0.1, p.overlay0.2)),
            overlay1: Style::default().fg(cp(p.overlay1.0, p.overlay1.1, p.overlay1.2)),
            base: cp(p.base.0, p.base.1, p.base.2),
            is_light: p.is_light,
        }
    }

    pub fn mocha() -> Self {
        Self::from_palette(MOCHA_PALETTE)
    }

    pub fn latte() -> Self {
        Self::from_palette(LATTE_PALETTE)
    }

    pub fn from_kind(kind: ThemeKind) -> Self {
        let base = match kind {
            ThemeKind::Latte => Self::latte(),
            ThemeKind::Macchiato => Self::macchiato(),
            ThemeKind::Frappe => Self::frappe(),
            ThemeKind::Nord => Self::nord(),
            ThemeKind::TokyoNight => Self::tokyo_night(),
            ThemeKind::Dracula => Self::dracula(),
            ThemeKind::Gruvbox => Self::gruvbox(),
            ThemeKind::RosePine => Self::rose_pine(),
            ThemeKind::HighContrast => Self::high_contrast(),
            ThemeKind::Mocha => Self::mocha(),
        };
        match ColorSupport::current() {
            ColorSupport::NoColor => Self::monochrome(base.is_light),
            ColorSupport::Basic => Self::fallback(base.is_light),
            ColorSupport::Color256 => base.quantized_to_256(),
            ColorSupport::Truecolor => base,
        }
    }
    pub fn palette_swatch_spans(theme_name: &str, basic_terminal: bool) -> Vec<Span<'static>> {
        let kind = ThemeKind::parse(theme_name);
        let sample = Self::from_kind(kind);

        if basic_terminal {
            return vec![Span::styled("* * *", sample.text_dim)];
        }

        let accent_color = sample
            .accent
            .fg
            .or(sample.highlight.fg)
            .unwrap_or(sample.base);
        let surface_color = sample
            .surface0
            .fg
            .or(sample.surface1.fg)
            .unwrap_or(sample.base);
        let base_color = sample.base;

        vec![
            Span::styled("■ ", Style::default().fg(accent_color)),
            Span::styled("■ ", Style::default().fg(surface_color)),
            Span::styled("■", Style::default().fg(base_color)),
        ]
    }
}

impl Theme {
    pub fn detect() -> Self {
        Self::detect_with_light(None)
    }

    pub fn detect_with_light(light: Option<bool>) -> Self {
        let resolved_light = light.unwrap_or_else(crate::tui::terminal::background_is_light);
        if std::env::var("NO_COLOR").is_ok_and(|v| !v.is_empty()) {
            return Self::monochrome(resolved_light);
        }
        Self::detect_from(ColorSupport::current(), resolved_light)
    }

    pub(crate) fn detect_from(support: ColorSupport, is_light: bool) -> Self {
        match support {
            ColorSupport::NoColor => Self::monochrome(is_light),
            ColorSupport::Truecolor => {
                if is_light {
                    Self::latte()
                } else {
                    Self::mocha()
                }
            }
            ColorSupport::Color256 => {
                if is_light {
                    Self::latte().quantized_to_256()
                } else {
                    Self::mocha().quantized_to_256()
                }
            }
            ColorSupport::Basic => Self::fallback(is_light),
        }
    }

    pub fn quantized_to_256(mut self) -> Self {
        self.border = quantize_style(self.border);
        self.border_focus = quantize_style(self.border_focus);
        self.text = quantize_style(self.text);
        self.text_dim = quantize_style(self.text_dim);
        self.title = quantize_style(self.title);
        self.highlight = quantize_style(self.highlight);
        self.header = quantize_style(self.header);
        self.error = quantize_style(self.error);
        self.success = quantize_style(self.success);
        self.shortcut = quantize_style(self.shortcut);
        self.overlay = quantize_style(self.overlay);
        self.rating = quantize_style(self.rating);
        self.accent = quantize_style(self.accent);
        self.muted = quantize_style(self.muted);
        self.teal = quantize_style(self.teal);
        self.lavender = quantize_style(self.lavender);
        self.sapphire = quantize_style(self.sapphire);
        self.subtext1 = quantize_style(self.subtext1);
        self.base = to_indexed_256(self.base);
        self.rosewater = quantize_style(self.rosewater);
        self.surface0 = quantize_style(self.surface0);
        self.surface1 = quantize_style(self.surface1);
        self.surface2 = quantize_style(self.surface2);
        self.overlay0 = quantize_style(self.overlay0);
        self.overlay1 = quantize_style(self.overlay1);
        self
    }

    pub fn monochrome(is_light: bool) -> Self {
        let foreground = if is_light { Color::Black } else { Color::White };

        let dim = if is_light {
            Color::DarkGray
        } else {
            Color::Gray
        };
        Self {
            border: Style::default().fg(Color::DarkGray),
            border_focus: Style::default().fg(foreground).add_modifier(Modifier::BOLD),
            text: Style::default().fg(foreground),
            text_dim: Style::default().fg(dim),
            title: Style::default().fg(foreground).add_modifier(Modifier::BOLD),
            highlight: Style::default().fg(foreground).add_modifier(Modifier::BOLD),
            header: Style::default().fg(foreground).add_modifier(Modifier::BOLD),
            error: Style::default().fg(foreground).add_modifier(Modifier::BOLD),
            success: Style::default().fg(foreground),
            shortcut: Style::default().fg(foreground),
            overlay: Style::default().fg(Color::DarkGray),
            rating: Style::default().fg(foreground),
            accent: Style::default().fg(foreground).add_modifier(Modifier::BOLD),
            muted: Style::default().fg(Color::DarkGray),
            teal: Style::default().fg(foreground),
            lavender: Style::default().fg(foreground),
            sapphire: Style::default().fg(foreground),
            subtext1: Style::default().fg(foreground),
            base: Color::Reset,
            rosewater: Style::default().fg(foreground),
            surface0: Style::default().fg(Color::DarkGray),
            surface1: Style::default().fg(Color::DarkGray),
            surface2: Style::default().fg(Color::DarkGray),
            overlay0: Style::default().fg(Color::DarkGray),
            overlay1: Style::default().fg(dim),
            is_light,
        }
    }

    pub fn fallback(is_light: bool) -> Self {
        if is_light {
            return Self {
                border: Style::default().fg(Color::DarkGray),
                border_focus: Style::default()
                    .fg(Color::Blue)
                    .add_modifier(Modifier::BOLD),
                text: Style::default().fg(Color::Black),
                text_dim: Style::default().fg(Color::DarkGray),
                title: Style::default()
                    .fg(Color::Magenta)
                    .add_modifier(Modifier::BOLD),
                highlight: Style::default()
                    .fg(Color::Blue)
                    .add_modifier(Modifier::BOLD),
                header: Style::default()
                    .fg(Color::Magenta)
                    .add_modifier(Modifier::BOLD),
                error: Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
                success: Style::default().fg(Color::Green),
                shortcut: Style::default().fg(Color::Red),
                overlay: Style::default().fg(Color::DarkGray),
                rating: Style::default().fg(Color::Yellow),
                accent: Style::default()
                    .fg(Color::Blue)
                    .add_modifier(Modifier::BOLD),
                muted: Style::default().fg(Color::DarkGray),
                teal: Style::default().fg(Color::Cyan),
                lavender: Style::default().fg(Color::Blue),
                sapphire: Style::default().fg(Color::Blue),
                subtext1: Style::default().fg(Color::Black),
                base: Color::White,
                rosewater: Style::default().fg(Color::Black),
                surface0: Style::default().fg(Color::DarkGray),
                surface1: Style::default().fg(Color::DarkGray),
                surface2: Style::default().fg(Color::Gray),
                overlay0: Style::default().fg(Color::DarkGray),
                overlay1: Style::default().fg(Color::DarkGray),
                is_light: true,
            };
        }
        Self {
            border: Style::default().fg(Color::DarkGray),
            border_focus: Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
            text: Style::default().fg(Color::White),
            text_dim: Style::default().fg(Color::Gray),
            title: Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
            highlight: Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
            header: Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
            error: Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
            success: Style::default().fg(Color::Green),
            shortcut: Style::default().fg(Color::Yellow),
            overlay: Style::default().fg(Color::DarkGray),
            rating: Style::default().fg(Color::Yellow),
            accent: Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
            muted: Style::default().fg(Color::DarkGray),
            teal: Style::default().fg(Color::Cyan),
            lavender: Style::default().fg(Color::Cyan),
            sapphire: Style::default().fg(Color::Cyan),
            subtext1: Style::default().fg(Color::White),
            base: Color::Black,
            rosewater: Style::default().fg(Color::White),
            surface0: Style::default().fg(Color::DarkGray),
            surface1: Style::default().fg(Color::DarkGray),
            surface2: Style::default().fg(Color::DarkGray),
            overlay0: Style::default().fg(Color::DarkGray),
            overlay1: Style::default().fg(Color::Gray),
            is_light: false,
        }
    }

    pub fn macchiato() -> Self {
        Self::from_palette(MACCHIATO_PALETTE)
    }

    pub fn frappe() -> Self {
        Self::from_palette(FRAPPE_PALETTE)
    }

    pub fn nord() -> Self {
        Self::from_palette(NORD_PALETTE)
    }

    pub fn tokyo_night() -> Self {
        Self::from_palette(TOKYO_NIGHT_PALETTE)
    }

    pub fn dracula() -> Self {
        Self::from_palette(DRACULA_PALETTE)
    }

    pub fn gruvbox() -> Self {
        Self::from_palette(GRUVBOX_PALETTE)
    }

    pub fn high_contrast() -> Self {
        Self::from_palette(HIGH_CONTRAST_PALETTE)
    }

    pub fn rose_pine() -> Self {
        Self::from_palette(ROSE_PINE_PALETTE)
    }
}

impl Theme {
    pub fn surface0_color(&self) -> Color {
        self.surface0.fg.unwrap_or(self.base)
    }

    pub fn surface1_color(&self) -> Color {
        self.surface1.fg.unwrap_or(self.base)
    }

    pub fn surface2_color(&self) -> Color {
        self.surface2.fg.unwrap_or(self.base)
    }

    pub fn crust_color(&self) -> Color {
        match self.base {
            Color::Reset => {
                if self.is_light {
                    Color::White
                } else {
                    Color::Black
                }
            }
            other => other,
        }
    }
}

fn cp(r: u8, g: u8, b: u8) -> Color {
    Color::Rgb(r, g, b)
}

fn quantize_style(style: Style) -> Style {
    let mut quantized = style;
    if let Some(fg) = style.fg {
        quantized.fg = Some(to_indexed_256(fg));
    }
    if let Some(bg) = style.bg {
        quantized.bg = Some(to_indexed_256(bg));
    }
    quantized
}

fn to_indexed_256(color: Color) -> Color {
    match color {
        Color::Rgb(red, green, blue) => Color::Indexed(rgb_to_xterm256(red, green, blue)),
        other => other,
    }
}

const CUBE_LEVELS: [u16; 6] = [0, 95, 135, 175, 215, 255];

fn rgb_to_xterm256(red: u8, green: u8, blue: u8) -> u8 {
    if red == green && green == blue {
        if red < 8 {
            return 16;
        }
        if red > 248 {
            return 231;
        }
        return 232 + ((u16::from(red) - 8) / 10) as u8;
    }

    let nearest_level = |channel: u8| -> u16 {
        let channel = u16::from(channel);
        let mut best_index = 0_u16;
        let mut best_distance = u16::MAX;
        for (index, &level) in CUBE_LEVELS.iter().enumerate() {
            let distance = channel.abs_diff(level);
            if distance < best_distance {
                best_distance = distance;
                best_index = index as u16;
            }
        }
        best_index
    };
    let ri = nearest_level(red);
    let gi = nearest_level(green);
    let bi = nearest_level(blue);
    let cube_index = (16 + 36 * ri + 6 * gi + bi) as u8;
    let cube_r = CUBE_LEVELS[ri as usize] as i32;
    let cube_g = CUBE_LEVELS[gi as usize] as i32;
    let cube_b = CUBE_LEVELS[bi as usize] as i32;
    let cube_dist = (i32::from(red) - cube_r).pow(2)
        + (i32::from(green) - cube_g).pow(2)
        + (i32::from(blue) - cube_b).pow(2);

    let lum =
        (0.2126 * f32::from(red) + 0.7152 * f32::from(green) + 0.0722 * f32::from(blue)) as u8;
    let gray_index = if lum < 8 {
        16u8
    } else if lum > 238 {
        231u8
    } else {
        232 + (u16::from(lum).saturating_sub(8) / 10) as u8
    };
    let gray_v = if gray_index == 16 {
        0i32
    } else if gray_index == 231 {
        255i32
    } else {
        i32::from(8 + (gray_index - 232) * 10)
    };
    let gray_dist = (i32::from(red) - gray_v).pow(2)
        + (i32::from(green) - gray_v).pow(2)
        + (i32::from(blue) - gray_v).pow(2);

    if gray_dist <= cube_dist {
        gray_index
    } else {
        cube_index
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grayscale_maps_to_gray_ramp() {
        assert_eq!(rgb_to_xterm256(0, 0, 0), 16);
        assert_eq!(rgb_to_xterm256(255, 255, 255), 231);
        assert_eq!(rgb_to_xterm256(128, 128, 128), 232 + 12);
    }

    #[test]
    fn pure_colors_map_to_cube() {
        assert_eq!(rgb_to_xterm256(255, 0, 0), 196);
        assert_eq!(rgb_to_xterm256(0, 255, 0), 46);
        assert_eq!(rgb_to_xterm256(0, 0, 255), 21);
    }

    #[test]
    fn dark_low_sat_routes_to_gray_ramp() {
        assert_eq!(rgb_to_xterm256(30, 30, 46), 234);
        assert_eq!(rgb_to_xterm256(46, 52, 64), 236);
        assert_eq!(rgb_to_xterm256(40, 42, 54), 235);
        assert_eq!(rgb_to_xterm256(56, 58, 74), 237);
        assert_eq!(rgb_to_xterm256(73, 76, 94), 238);
        assert_eq!(rgb_to_xterm256(20, 80, 20), 22);
        assert_eq!(rgb_to_xterm256(137, 180, 250), 111);
        assert_eq!(rgb_to_xterm256(0, 0, 0), 16);
        assert_eq!(rgb_to_xterm256(128, 128, 128), 244);
        assert_eq!(rgb_to_xterm256(255, 255, 255), 231);
    }

    #[test]
    fn non_rgb_colors_pass_through() {
        assert_eq!(to_indexed_256(Color::Red), Color::Red);
        assert_eq!(to_indexed_256(Color::Indexed(42)), Color::Indexed(42));
        assert_eq!(to_indexed_256(Color::Rgb(255, 0, 0)), Color::Indexed(196));
    }

    #[test]
    fn monochrome_dark_uses_light_foreground() {
        let mono = Theme::monochrome(false);
        assert_eq!(mono.text.fg, Some(Color::White));
    }

    #[test]
    fn classify_maps_common_terminals() {
        use crate::tui::theme::ColorSupport;
        assert_eq!(
            classify_terminal("truecolor", "xterm-256color", ""),
            ColorSupport::Truecolor
        );
        assert_eq!(
            classify_terminal("truecolor", "xterm", ""),
            ColorSupport::Truecolor
        );
        assert_eq!(
            classify_terminal("", "xterm-kitty", ""),
            ColorSupport::Truecolor
        );
        assert_eq!(
            classify_terminal("", "xterm-ghostty", ""),
            ColorSupport::Truecolor
        );
        assert_eq!(
            classify_terminal("", "xterm-256color", "ghostty"),
            ColorSupport::Truecolor
        );
        assert_eq!(classify_terminal("", "foot", ""), ColorSupport::Truecolor);
        assert_eq!(
            classify_terminal("", "alacritty", ""),
            ColorSupport::Truecolor
        );
        assert_eq!(
            classify_terminal("", "xterm-256color", ""),
            ColorSupport::Color256
        );
        assert_eq!(
            classify_terminal("", "screen.xterm-256color", ""),
            ColorSupport::Color256
        );
        assert_eq!(classify_terminal("", "vt100", ""), ColorSupport::Basic);
        assert_eq!(classify_terminal("", "dumb", ""), ColorSupport::Basic);
        assert_eq!(classify_terminal("", "xterm", ""), ColorSupport::Basic);
        assert_eq!(
            classify_terminal("", "xterm", "Apple_Terminal"),
            ColorSupport::Basic
        );
        assert_eq!(
            classify_terminal("", "", "iterm.app"),
            ColorSupport::Truecolor
        );
        assert_eq!(
            classify_terminal("", "", "wezterm"),
            ColorSupport::Truecolor
        );
        assert_eq!(
            classify_terminal("", "", "warpterminal"),
            ColorSupport::Truecolor
        );
        assert_eq!(classify_terminal("", "", "warp"), ColorSupport::Truecolor);
        #[cfg(target_os = "windows")]
        assert_eq!(classify_terminal("", "", ""), ColorSupport::Color256);
        #[cfg(not(target_os = "windows"))]
        assert_eq!(classify_terminal("", "", ""), ColorSupport::Basic);
    }

    #[test]
    fn vte_version_threshold_respects_truecolor_boundary() {
        assert!(!is_vte_version_truecolor("3599"));
        assert!(is_vte_version_truecolor("3600"));
        assert!(is_vte_version_truecolor("4000"));
        assert!(!is_vte_version_truecolor("invalid"));
    }

    #[test]
    fn detect_from_matches_support_matrix() {
        let quantized = Theme::detect_from(ColorSupport::Color256, false);
        for style in [quantized.border, quantized.accent, quantized.title] {
            assert!(
                style
                    .fg
                    .map(|c| !matches!(c, Color::Rgb(..)))
                    .unwrap_or(true)
            );
        }
        assert!(!Theme::detect_from(ColorSupport::Truecolor, false).is_light);
        assert!(Theme::detect_from(ColorSupport::Truecolor, true).is_light);
        assert!(!Theme::detect_from(ColorSupport::NoColor, false).is_light);
    }

    #[test]
    fn fallback_light_uses_high_contrast_ansi_palette_with_no_rgb() {
        let fallback_light = Theme::fallback(true);
        assert!(fallback_light.is_light);
        assert_eq!(fallback_light.text.fg, Some(Color::Black));
        assert_eq!(fallback_light.base, Color::White);

        for style in [
            fallback_light.border,
            fallback_light.border_focus,
            fallback_light.text,
            fallback_light.text_dim,
            fallback_light.title,
            fallback_light.highlight,
            fallback_light.header,
            fallback_light.error,
            fallback_light.success,
            fallback_light.shortcut,
            fallback_light.accent,
        ] {
            assert!(
                style
                    .fg
                    .map(|c| !matches!(c, Color::Rgb(..)))
                    .unwrap_or(true)
            );
        }
    }
    #[test]
    fn fallback_dark_uses_high_contrast_ansi_palette() {
        let fallback_dark = Theme::fallback(false);
        assert!(!fallback_dark.is_light);
        assert_eq!(fallback_dark.text.fg, Some(Color::White));
        assert_eq!(fallback_dark.base, Color::Black);
        assert_eq!(fallback_dark.border_focus.fg, Some(Color::Cyan));
        assert_eq!(fallback_dark.title.fg, Some(Color::Cyan));
        assert_eq!(fallback_dark.highlight.fg, Some(Color::Cyan));

        for style in [
            fallback_dark.border,
            fallback_dark.border_focus,
            fallback_dark.text,
            fallback_dark.text_dim,
            fallback_dark.title,
            fallback_dark.highlight,
            fallback_dark.header,
            fallback_dark.error,
            fallback_dark.success,
            fallback_dark.shortcut,
            fallback_dark.accent,
        ] {
            assert!(
                style
                    .fg
                    .map(|c| !matches!(c, Color::Rgb(..)))
                    .unwrap_or(true)
            );
        }
    }

    #[test]
    fn test_palette_swatch_spans() {
        let basic_swatches = Theme::palette_swatch_spans("Mocha", true);
        assert_eq!(basic_swatches.len(), 1);
        assert_eq!(basic_swatches[0].content, "* * *");

        if ColorSupport::current() != ColorSupport::NoColor {
            let swatches = Theme::palette_swatch_spans("Mocha", false);
            assert_eq!(swatches.len(), 3);
            assert_eq!(swatches[0].content, "■ ");
            assert_eq!(swatches[1].content, "■ ");
            assert_eq!(swatches[2].content, "■");
        }
    }
    #[test]
    fn test_quantized_to_256_leaves_no_rgb() {
        use ratatui::style::Color;
        for kind in ThemeKind::ALL {
            let t = Theme::from_kind(kind).quantized_to_256();
            let styles = [
                t.border,
                t.border_focus,
                t.text,
                t.text_dim,
                t.title,
                t.highlight,
                t.header,
                t.error,
                t.success,
                t.shortcut,
                t.overlay,
                t.rating,
                t.accent,
                t.muted,
                t.teal,
                t.lavender,
                t.sapphire,
                t.subtext1,
                t.rosewater,
                t.surface0,
                t.surface1,
                t.surface2,
                t.overlay0,
                t.overlay1,
            ];
            for st in styles {
                assert!(
                    !matches!(st.fg, Some(Color::Rgb(..))),
                    "{kind:?} fg not quantized: {:?}",
                    st.fg
                );
                assert!(
                    !matches!(st.bg, Some(Color::Rgb(..))),
                    "{kind:?} bg not quantized: {:?}",
                    st.bg
                );
            }
            assert!(
                !matches!(t.base, Color::Rgb(..)),
                "{kind:?} base not quantized: {:?}",
                t.base
            );
        }
    }

    #[test]
    fn test_theme_text_contrast_meets_aa() {
        fn lum(c: Color) -> Option<f64> {
            match c {
                Color::Rgb(r, g, b) => {
                    let f = |v: u8| {
                        let v = v as f64 / 255.0;
                        if v <= 0.03928 {
                            v / 12.92
                        } else {
                            ((v + 0.055) / 1.055).powf(2.4)
                        }
                    };
                    Some(0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b))
                }
                _ => None,
            }
        }
        fn ratio(a: f64, b: f64) -> f64 {
            let (hi, lo) = if a > b { (a, b) } else { (b, a) };
            (hi + 0.05) / (lo + 0.05)
        }
        for kind in ThemeKind::ALL {
            let theme = Theme::from_kind(kind);
            let Some(base) = lum(theme.base) else {
                continue;
            };
            for (name, style, min) in [
                ("text", theme.text, 4.5),
                ("text_dim", theme.text_dim, 4.5),
                ("header", theme.header, 3.0),
            ] {
                let Some(fg) = style.fg.and_then(lum) else {
                    continue;
                };
                let r = ratio(fg, base);
                assert!(r >= min, "{kind:?} {name} contrast {r:.2} < {min}");
            }
        }
    }

    #[test]
    fn test_classify_terminal_konsole_and_xfce4_are_truecolor() {
        assert_eq!(
            classify_terminal("", "xterm-256color", "Konsole"),
            ColorSupport::Truecolor
        );
        assert_eq!(
            classify_terminal("", "xterm-256color", "xfce4-terminal"),
            ColorSupport::Truecolor
        );
    }
}
