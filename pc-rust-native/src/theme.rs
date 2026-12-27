use crate::models::SettingsState;
use egui::{self, Color32, CornerRadius, Shadow, Stroke};

#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub id: &'static str,
    pub label: &'static str,
    pub primary: Color32,
    pub surface: Color32,
    pub card: Color32,
    pub highlight: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_inverse: Color32,
    pub border: Color32,
}

pub fn hex_color(hex: &str) -> Color32 {
    let h = hex.trim().trim_start_matches('#');
    let full = if h.len() == 3 {
        let mut s = String::with_capacity(6);
        for c in h.chars() {
            s.push(c);
            s.push(c);
        }
        s
    } else {
        h.to_string()
    };
    if full.len() < 6 {
        return Color32::WHITE;
    }
    let r = u8::from_str_radix(&full[0..2], 16).unwrap_or(255);
    let g = u8::from_str_radix(&full[2..4], 16).unwrap_or(255);
    let b = u8::from_str_radix(&full[4..6], 16).unwrap_or(255);
    Color32::from_rgb(r, g, b)
}

pub fn with_alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

pub fn blend(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let lerp = |x: u8, y: u8| -> u8 { (x as f32 * (1.0 - t) + y as f32 * t).round() as u8 };
    Color32::from_rgb(lerp(a.r(), b.r()), lerp(a.g(), b.g()), lerp(a.b(), b.b()))
}

pub const THEMES: &[ThemePalette] = &[
    ThemePalette {
        id: "black-white",
        label: "Classic Black",
        primary: Color32::from_rgb(0, 0, 0),
        surface: Color32::from_rgb(10, 10, 10),
        card: Color32::from_rgb(18, 18, 18),
        highlight: Color32::from_rgb(255, 255, 255),
        text_primary: Color32::from_rgb(255, 255, 255),
        text_secondary: Color32::from_rgb(163, 163, 163),
        text_inverse: Color32::from_rgb(0, 0, 0),
        border: Color32::from_rgb(38, 38, 38),
    },
    ThemePalette {
        id: "cyberpunk-neon",
        label: "Cyberpunk Neon",
        primary: Color32::from_rgb(9, 4, 20),
        surface: Color32::from_rgb(20, 9, 43),
        card: Color32::from_rgb(31, 14, 66),
        highlight: Color32::from_rgb(0, 240, 255),
        text_primary: Color32::from_rgb(0, 240, 255),
        text_secondary: Color32::from_rgb(216, 180, 254),
        text_inverse: Color32::from_rgb(9, 4, 20),
        border: Color32::from_rgb(126, 34, 206),
    },
    ThemePalette {
        id: "midnight-blue",
        label: "Midnight Blue",
        primary: Color32::from_rgb(2, 11, 31),
        surface: Color32::from_rgb(7, 23, 56),
        card: Color32::from_rgb(12, 35, 82),
        highlight: Color32::from_rgb(56, 189, 248),
        text_primary: Color32::from_rgb(56, 189, 248),
        text_secondary: Color32::from_rgb(147, 197, 253),
        text_inverse: Color32::from_rgb(2, 11, 31),
        border: Color32::from_rgb(30, 58, 138),
    },
    ThemePalette {
        id: "sunset-crimson",
        label: "Sunset Crimson",
        primary: Color32::from_rgb(24, 4, 10),
        surface: Color32::from_rgb(43, 8, 19),
        card: Color32::from_rgb(63, 13, 28),
        highlight: Color32::from_rgb(251, 113, 133),
        text_primary: Color32::from_rgb(251, 113, 133),
        text_secondary: Color32::from_rgb(252, 165, 165),
        text_inverse: Color32::from_rgb(24, 4, 10),
        border: Color32::from_rgb(136, 19, 55),
    },
    ThemePalette {
        id: "emerald-matrix",
        label: "Emerald Matrix",
        primary: Color32::from_rgb(2, 23, 13),
        surface: Color32::from_rgb(6, 43, 24),
        card: Color32::from_rgb(10, 63, 36),
        highlight: Color32::from_rgb(52, 211, 153),
        text_primary: Color32::from_rgb(52, 211, 153),
        text_secondary: Color32::from_rgb(110, 231, 183),
        text_inverse: Color32::from_rgb(2, 23, 13),
        border: Color32::from_rgb(6, 95, 70),
    },
    ThemePalette {
        id: "violet-aura",
        label: "Violet Aura",
        primary: Color32::from_rgb(19, 4, 38),
        surface: Color32::from_rgb(32, 7, 61),
        card: Color32::from_rgb(49, 11, 91),
        highlight: Color32::from_rgb(192, 132, 252),
        text_primary: Color32::from_rgb(192, 132, 252),
        text_secondary: Color32::from_rgb(233, 213, 255),
        text_inverse: Color32::from_rgb(19, 4, 38),
        border: Color32::from_rgb(107, 33, 168),
    },
    ThemePalette {
        id: "solar-amber",
        label: "Solar Amber",
        primary: Color32::from_rgb(28, 13, 3),
        surface: Color32::from_rgb(48, 23, 5),
        card: Color32::from_rgb(69, 34, 8),
        highlight: Color32::from_rgb(251, 191, 36),
        text_primary: Color32::from_rgb(251, 191, 36),
        text_secondary: Color32::from_rgb(253, 230, 138),
        text_inverse: Color32::from_rgb(28, 13, 3),
        border: Color32::from_rgb(120, 53, 15),
    },
    ThemePalette {
        id: "nordic-frost",
        label: "Nordic Frost",
        primary: Color32::from_rgb(4, 18, 38),
        surface: Color32::from_rgb(9, 33, 64),
        card: Color32::from_rgb(14, 49, 92),
        highlight: Color32::from_rgb(56, 189, 248),
        text_primary: Color32::from_rgb(224, 242, 254),
        text_secondary: Color32::from_rgb(125, 211, 252),
        text_inverse: Color32::from_rgb(4, 18, 38),
        border: Color32::from_rgb(2, 132, 199),
    },
    ThemePalette {
        id: "obsidian-gold",
        label: "Obsidian Gold",
        primary: Color32::from_rgb(11, 10, 7),
        surface: Color32::from_rgb(23, 20, 14),
        card: Color32::from_rgb(36, 32, 22),
        highlight: Color32::from_rgb(251, 191, 36),
        text_primary: Color32::from_rgb(254, 243, 199),
        text_secondary: Color32::from_rgb(253, 230, 138),
        text_inverse: Color32::from_rgb(11, 10, 7),
        border: Color32::from_rgb(180, 83, 9),
    },
    ThemePalette {
        id: "forest-emerald",
        label: "Forest Emerald",
        primary: Color32::from_rgb(2, 28, 16),
        surface: Color32::from_rgb(5, 51, 30),
        card: Color32::from_rgb(10, 79, 46),
        highlight: Color32::from_rgb(16, 185, 129),
        text_primary: Color32::from_rgb(167, 243, 208),
        text_secondary: Color32::from_rgb(110, 231, 183),
        text_inverse: Color32::from_rgb(2, 28, 16),
        border: Color32::from_rgb(4, 120, 87),
    },
    ThemePalette {
        id: "amoled-pitch",
        label: "Amoled Pitch Black",
        primary: Color32::from_rgb(0, 0, 0),
        surface: Color32::from_rgb(5, 5, 5),
        card: Color32::from_rgb(13, 13, 13),
        highlight: Color32::from_rgb(255, 255, 255),
        text_primary: Color32::from_rgb(255, 255, 255),
        text_secondary: Color32::from_rgb(136, 136, 136),
        text_inverse: Color32::from_rgb(0, 0, 0),
        border: Color32::from_rgb(34, 34, 34),
    },
    ThemePalette {
        id: "cherry-blossom",
        label: "Cherry Blossom",
        primary: Color32::from_rgb(26, 6, 16),
        surface: Color32::from_rgb(43, 9, 28),
        card: Color32::from_rgb(66, 15, 43),
        highlight: Color32::from_rgb(244, 63, 94),
        text_primary: Color32::from_rgb(254, 205, 211),
        text_secondary: Color32::from_rgb(253, 164, 175),
        text_inverse: Color32::from_rgb(26, 6, 16),
        border: Color32::from_rgb(190, 18, 60),
    },
    ThemePalette {
        id: "dracula",
        label: "Dracula",
        primary: Color32::from_rgb(40, 42, 54),
        surface: Color32::from_rgb(48, 51, 65),
        card: Color32::from_rgb(59, 63, 81),
        highlight: Color32::from_rgb(189, 147, 249),
        text_primary: Color32::from_rgb(248, 248, 242),
        text_secondary: Color32::from_rgb(169, 176, 208),
        text_inverse: Color32::from_rgb(40, 42, 54),
        border: Color32::from_rgb(68, 71, 90),
    },
    ThemePalette {
        id: "tokyo-night",
        label: "Tokyo Night",
        primary: Color32::from_rgb(26, 27, 38),
        surface: Color32::from_rgb(32, 34, 47),
        card: Color32::from_rgb(41, 45, 62),
        highlight: Color32::from_rgb(122, 162, 247),
        text_primary: Color32::from_rgb(192, 202, 245),
        text_secondary: Color32::from_rgb(139, 147, 184),
        text_inverse: Color32::from_rgb(26, 27, 38),
        border: Color32::from_rgb(59, 66, 97),
    },
    ThemePalette {
        id: "synthwave",
        label: "Synthwave",
        primary: Color32::from_rgb(27, 15, 46),
        surface: Color32::from_rgb(38, 21, 65),
        card: Color32::from_rgb(53, 29, 87),
        highlight: Color32::from_rgb(255, 95, 191),
        text_primary: Color32::from_rgb(255, 227, 246),
        text_secondary: Color32::from_rgb(196, 167, 231),
        text_inverse: Color32::from_rgb(27, 15, 46),
        border: Color32::from_rgb(91, 42, 134),
    },
    ThemePalette {
        id: "ocean-teal",
        label: "Ocean Teal",
        primary: Color32::from_rgb(4, 25, 28),
        surface: Color32::from_rgb(8, 40, 45),
        card: Color32::from_rgb(13, 58, 64),
        highlight: Color32::from_rgb(45, 212, 191),
        text_primary: Color32::from_rgb(213, 251, 245),
        text_secondary: Color32::from_rgb(124, 201, 192),
        text_inverse: Color32::from_rgb(4, 25, 28),
        border: Color32::from_rgb(19, 94, 89),
    },
    ThemePalette {
        id: "rose-gold",
        label: "Rose Gold",
        primary: Color32::from_rgb(28, 18, 20),
        surface: Color32::from_rgb(42, 27, 31),
        card: Color32::from_rgb(58, 38, 43),
        highlight: Color32::from_rgb(232, 180, 162),
        text_primary: Color32::from_rgb(251, 234, 229),
        text_secondary: Color32::from_rgb(201, 162, 154),
        text_inverse: Color32::from_rgb(28, 18, 20),
        border: Color32::from_rgb(107, 74, 79),
    },
    ThemePalette {
        id: "lavender-night",
        label: "Lavender Night",
        primary: Color32::from_rgb(21, 19, 31),
        surface: Color32::from_rgb(31, 28, 46),
        card: Color32::from_rgb(43, 39, 64),
        highlight: Color32::from_rgb(180, 167, 255),
        text_primary: Color32::from_rgb(236, 233, 255),
        text_secondary: Color32::from_rgb(167, 161, 204),
        text_inverse: Color32::from_rgb(21, 19, 31),
        border: Color32::from_rgb(69, 63, 102),
    },
    ThemePalette {
        id: "mocha",
        label: "Mocha Coffee",
        primary: Color32::from_rgb(26, 19, 15),
        surface: Color32::from_rgb(39, 29, 23),
        card: Color32::from_rgb(54, 41, 32),
        highlight: Color32::from_rgb(217, 168, 108),
        text_primary: Color32::from_rgb(244, 230, 216),
        text_secondary: Color32::from_rgb(189, 164, 142),
        text_inverse: Color32::from_rgb(26, 19, 15),
        border: Color32::from_rgb(90, 66, 50),
    },
    ThemePalette {
        id: "blood-moon",
        label: "Blood Moon",
        primary: Color32::from_rgb(15, 3, 3),
        surface: Color32::from_rgb(27, 6, 6),
        card: Color32::from_rgb(42, 11, 11),
        highlight: Color32::from_rgb(239, 68, 68),
        text_primary: Color32::from_rgb(254, 226, 226),
        text_secondary: Color32::from_rgb(201, 138, 138),
        text_inverse: Color32::from_rgb(15, 3, 3),
        border: Color32::from_rgb(95, 22, 22),
    },
    ThemePalette {
        id: "graphite",
        label: "Graphite",
        primary: Color32::from_rgb(22, 24, 27),
        surface: Color32::from_rgb(30, 33, 37),
        card: Color32::from_rgb(41, 45, 50),
        highlight: Color32::from_rgb(154, 180, 208),
        text_primary: Color32::from_rgb(238, 241, 244),
        text_secondary: Color32::from_rgb(154, 163, 173),
        text_inverse: Color32::from_rgb(22, 24, 27),
        border: Color32::from_rgb(58, 64, 72),
    },
    ThemePalette {
        id: "lime-punch",
        label: "Lime Punch",
        primary: Color32::from_rgb(12, 16, 4),
        surface: Color32::from_rgb(21, 28, 8),
        card: Color32::from_rgb(32, 42, 13),
        highlight: Color32::from_rgb(163, 230, 53),
        text_primary: Color32::from_rgb(240, 253, 216),
        text_secondary: Color32::from_rgb(176, 197, 133),
        text_inverse: Color32::from_rgb(12, 16, 4),
        border: Color32::from_rgb(63, 82, 19),
    },
    ThemePalette {
        id: "copper",
        label: "Copper",
        primary: Color32::from_rgb(20, 12, 8),
        surface: Color32::from_rgb(33, 19, 12),
        card: Color32::from_rgb(48, 28, 18),
        highlight: Color32::from_rgb(240, 138, 75),
        text_primary: Color32::from_rgb(255, 232, 218),
        text_secondary: Color32::from_rgb(204, 159, 134),
        text_inverse: Color32::from_rgb(20, 12, 8),
        border: Color32::from_rgb(107, 58, 32),
    },
    ThemePalette {
        id: "ice-mono",
        label: "Ice Mono",
        primary: Color32::from_rgb(13, 15, 18),
        surface: Color32::from_rgb(21, 24, 29),
        card: Color32::from_rgb(31, 36, 43),
        highlight: Color32::from_rgb(226, 232, 240),
        text_primary: Color32::from_rgb(248, 250, 252),
        text_secondary: Color32::from_rgb(148, 163, 184),
        text_inverse: Color32::from_rgb(13, 15, 18),
        border: Color32::from_rgb(47, 55, 66),
    },
    ThemePalette {
        id: "snow-light",
        label: "Snow White",
        primary: Color32::from_rgb(255, 255, 255),
        surface: Color32::from_rgb(244, 245, 247),
        card: Color32::from_rgb(233, 235, 239),
        highlight: Color32::from_rgb(31, 35, 40),
        text_primary: Color32::from_rgb(21, 24, 29),
        text_secondary: Color32::from_rgb(91, 99, 112),
        text_inverse: Color32::from_rgb(255, 255, 255),
        border: Color32::from_rgb(213, 217, 224),
    },
    ThemePalette {
        id: "paper-light",
        label: "Warm Paper",
        primary: Color32::from_rgb(251, 247, 239),
        surface: Color32::from_rgb(243, 236, 222),
        card: Color32::from_rgb(234, 224, 204),
        highlight: Color32::from_rgb(164, 86, 27),
        text_primary: Color32::from_rgb(43, 33, 24),
        text_secondary: Color32::from_rgb(110, 95, 77),
        text_inverse: Color32::from_rgb(251, 247, 239),
        border: Color32::from_rgb(216, 202, 176),
    },
    ThemePalette {
        id: "sky-light",
        label: "Sky Light",
        primary: Color32::from_rgb(245, 250, 255),
        surface: Color32::from_rgb(232, 242, 253),
        card: Color32::from_rgb(218, 233, 250),
        highlight: Color32::from_rgb(11, 99, 197),
        text_primary: Color32::from_rgb(14, 35, 56),
        text_secondary: Color32::from_rgb(77, 101, 128),
        text_inverse: Color32::from_rgb(245, 250, 255),
        border: Color32::from_rgb(191, 214, 238),
    },
    ThemePalette {
        id: "blossom-light",
        label: "Blossom Light",
        primary: Color32::from_rgb(255, 246, 248),
        surface: Color32::from_rgb(253, 234, 239),
        card: Color32::from_rgb(250, 220, 228),
        highlight: Color32::from_rgb(194, 37, 92),
        text_primary: Color32::from_rgb(51, 16, 27),
        text_secondary: Color32::from_rgb(128, 80, 94),
        text_inverse: Color32::from_rgb(255, 246, 248),
        border: Color32::from_rgb(240, 194, 207),
    },
    ThemePalette {
        id: "mint-light",
        label: "Mint Light",
        primary: Color32::from_rgb(244, 251, 247),
        surface: Color32::from_rgb(229, 245, 236),
        card: Color32::from_rgb(213, 238, 224),
        highlight: Color32::from_rgb(15, 122, 79),
        text_primary: Color32::from_rgb(12, 42, 28),
        text_secondary: Color32::from_rgb(70, 107, 88),
        text_inverse: Color32::from_rgb(244, 251, 247),
        border: Color32::from_rgb(183, 221, 200),
    },
    ThemePalette {
        id: "lilac-light",
        label: "Lilac Light",
        primary: Color32::from_rgb(250, 248, 255),
        surface: Color32::from_rgb(240, 236, 252),
        card: Color32::from_rgb(230, 223, 249),
        highlight: Color32::from_rgb(109, 63, 209),
        text_primary: Color32::from_rgb(32, 22, 56),
        text_secondary: Color32::from_rgb(97, 86, 130),
        text_inverse: Color32::from_rgb(250, 248, 255),
        border: Color32::from_rgb(211, 200, 242),
    },
];

impl ThemePalette {
    /// Accent for icons and labels drawn on a dark chip over cover art.
    pub fn on_dark(&self) -> Color32 {
        if self.is_light() {
            Color32::WHITE
        } else {
            self.highlight
        }
    }

    pub fn is_light(&self) -> bool {
        is_light_color(self.primary)
    }

    /// The album-art colour used behind text: the dark shade on dark themes, a pale wash on light ones.
    pub fn art_tint(&self, dark: Color32, rgb: Color32) -> Color32 {
        if self.is_light() {
            blend(rgb, Color32::WHITE, 0.72)
        } else {
            dark
        }
    }

    /// Lifts a colour away from the background: lighter on dark themes, darker on light ones.
    pub fn shade(&self, c: Color32, t: f32) -> Color32 {
        blend(c, if self.is_light() { Color32::BLACK } else { Color32::WHITE }, t)
    }
}

fn is_light_color(c: Color32) -> bool {
    let lum = 0.299 * (c.r() as f32) + 0.587 * (c.g() as f32) + 0.114 * (c.b() as f32);
    lum > 145.0
}

pub fn resolve_palette(settings: &SettingsState, art_accent: Option<Color32>) -> ThemePalette {
    let mut base = THEMES
        .iter()
        .find(|t| t.id == settings.theme)
        .copied()
        .unwrap_or(THEMES[0]);
    let mut accent_overridden = false;
    if settings.use_custom_colors {
        base.primary = hex_color(&settings.custom_background);
        base.surface = base.shade(base.primary, 0.05);
        base.card = base.shade(base.primary, 0.09);
        base.highlight = hex_color(&settings.custom_accent);
        accent_overridden = true;
    }
    if settings.album_art_accent.unwrap_or(false) {
        if let Some(a) = art_accent {
            // A pale cover colour would vanish on a light background.
            base.highlight = if base.is_light() { blend(a, Color32::BLACK, 0.45) } else { a };
            accent_overridden = true;
        }
    }
    if accent_overridden {
        base.text_inverse = if is_light_color(base.highlight) {
            Color32::BLACK
        } else {
            Color32::WHITE
        };
    }
    base
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScriptFontNeeds {
    pub indic: bool,
    pub cjk: bool,
    pub korean: bool,
}

impl ScriptFontNeeds {
    pub fn scan_str(&mut self, text: &str) {
        for ch in text.chars() {
            let cp = ch as u32;
            if cp < 0x0900 {
                continue;
            }
            if (0x0900..=0x0D7F).contains(&cp) {
                self.indic = true;
            } else if (0xAC00..=0xD7AF).contains(&cp) || (0x1100..=0x11FF).contains(&cp) || (0x3130..=0x318F).contains(&cp) {
                self.korean = true;
            } else if (0x3040..=0x30FF).contains(&cp) || (0x4E00..=0x9FFF).contains(&cp) || (0x3400..=0x4DBF).contains(&cp) {
                self.cjk = true;
            }
            if self.indic && self.cjk && self.korean {
                break;
            }
        }
    }
}

/// Returns a true bold `FontId` backed by the system Bold font for the active font style.
#[allow(dead_code)]
pub fn bold_font(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name("bold".into()))
}

/// Convenience helper for true-weight bold `RichText` (since egui `.strong()` only brightens color).
#[allow(dead_code)]
pub fn bold_text(text: impl Into<String>, size: f32, color: Color32) -> egui::RichText {
    egui::RichText::new(text).font(bold_font(size)).color(color)
}

/// A system font file as egui font data.
#[cfg(not(target_os = "android"))]
fn system_font(path: &str) -> Option<egui::FontData> {
    std::fs::read(path).ok().map(egui::FontData::from_owned)
}

/// On phones the file is memory-mapped, not copied: Android can drop and re-read
/// those pages, and the CJK fonts alone are tens of megabytes. Each file is mapped
/// once and kept for the life of the app.
#[cfg(target_os = "android")]
fn system_font(path: &str) -> Option<egui::FontData> {
    use std::collections::HashMap;
    use std::os::fd::AsRawFd;
    use std::sync::{Mutex, OnceLock};
    static MAPPED: OnceLock<Mutex<HashMap<String, &'static [u8]>>> = OnceLock::new();
    let mut mapped = MAPPED.get_or_init(Default::default).lock().ok()?;
    if let Some(bytes) = mapped.get(path) {
        return Some(egui::FontData::from_static(bytes));
    }
    let file = std::fs::File::open(path).ok()?;
    let len = usize::try_from(file.metadata().ok()?.len()).ok()?;
    if len == 0 {
        return None;
    }
    // SAFETY: a private read-only mapping of a file on the read-only system
    // partition; it is never unmapped, so the 'static slice stays valid.
    let bytes: &'static [u8] = unsafe {
        let p = libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_PRIVATE, file.as_raw_fd(), 0);
        if p == libc::MAP_FAILED {
            return None;
        }
        std::slice::from_raw_parts(p.cast::<u8>(), len)
    };
    mapped.insert(path.to_string(), bytes);
    Some(egui::FontData::from_static(bytes))
}

pub fn install_system_fonts_for_lang(ctx: &egui::Context, lang: &str) {
    install_system_fonts_for_config(ctx, lang, "sans", ScriptFontNeeds::default());
}

pub fn install_system_fonts_for_config(
    ctx: &egui::Context,
    lang: &str,
    font_style: &str,
    scripts: ScriptFontNeeds,
) {
    let mut fonts = egui::FontDefinitions::default();

    // Load primary proportional UI font; when a system UI font loads, drop egui's bundled
    // Ubuntu-Light / Hack fallbacks to save raw font bytes + parsed glyph tables in RAM.
    #[cfg(target_os = "android")]
    let ui_font_candidates: &[&str] = match font_style {
        "display" => &[
            "/system/fonts/RobotoCondensed-Regular.ttf",
            "/system/fonts/Roboto-Medium.ttf",
            "/system/fonts/Roboto-Regular.ttf",
            "/system/fonts/DroidSans.ttf",
        ],
        "rounded" => &[
            "/system/fonts/GoogleSans-Regular.ttf",
            "/system/fonts/Roboto-Regular.ttf",
            "/system/fonts/DroidSans.ttf",
        ],
        _ => &[
            "/system/fonts/Roboto-Regular.ttf",
            "/system/fonts/DroidSans.ttf",
            "/system/fonts/NotoSans-Regular.ttf",
        ],
    };
    #[cfg(not(target_os = "android"))]
    let ui_font_candidates: &[&str] = &[
        "C:\\Windows\\Fonts\\segoeui.ttf",
        "C:\\Windows\\Fonts\\arial.ttf",
    ];

    let mut loaded_system_ui = false;
    for path in ui_font_candidates {
        if let Some(data) = system_font(path) {
            fonts
                .font_data
                .insert("system_ui".to_owned(), std::sync::Arc::new(data));
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, "system_ui".to_owned());
            loaded_system_ui = true;
            break;
        }
    }
    if loaded_system_ui {
        fonts.font_data.remove("Ubuntu-Light");
        for fam in fonts.families.values_mut() {
            fam.retain(|name| name != "Ubuntu-Light");
        }
    }

    // Load matching system Bold font for crisp headings, titles, and buttons (egui's `.strong()`
    // only changes text color without synthesizing bold weight).
    #[cfg(target_os = "android")]
    let bold_font_candidates: &[&str] = match font_style {
        "display" => &[
            "/system/fonts/RobotoCondensed-Bold.ttf",
            "/system/fonts/Roboto-Bold.ttf",
            "/system/fonts/DroidSans-Bold.ttf",
        ],
        "rounded" => &[
            "/system/fonts/GoogleSans-Bold.ttf",
            "/system/fonts/Roboto-Bold.ttf",
            "/system/fonts/DroidSans-Bold.ttf",
        ],
        "serif" => &[
            "/system/fonts/NotoSerif-Bold.ttf",
            "/system/fonts/DroidSerif-Bold.ttf",
            "/system/fonts/Roboto-Bold.ttf",
        ],
        "mono" => &[
            "/system/fonts/RobotoMono-Bold.ttf",
            "/system/fonts/DroidSansMono.ttf",
            "/system/fonts/Roboto-Bold.ttf",
        ],
        _ => &[
            "/system/fonts/Roboto-Bold.ttf",
            "/system/fonts/DroidSans-Bold.ttf",
            "/system/fonts/NotoSans-Bold.ttf",
        ],
    };
    #[cfg(not(target_os = "android"))]
    let bold_font_candidates: &[&str] = match font_style {
        "serif" => &[
            "C:\\Windows\\Fonts\\georgiab.ttf",
            "C:\\Windows\\Fonts\\timesbd.ttf",
            "C:\\Windows\\Fonts\\segoeuib.ttf",
        ],
        "mono" => &[
            "C:\\Windows\\Fonts\\consolab.ttf",
            "C:\\Windows\\Fonts\\segoeuib.ttf",
        ],
        _ => &[
            "C:\\Windows\\Fonts\\segoeuib.ttf",
            "C:\\Windows\\Fonts\\arialbd.ttf",
        ],
    };

    let bold_family = egui::FontFamily::Name("bold".into());
    let mut loaded_bold = false;
    for path in bold_font_candidates {
        if let Some(data) = system_font(path) {
            fonts
                .font_data
                .insert("system_bold".to_owned(), std::sync::Arc::new(data));
            fonts
                .families
                .entry(bold_family.clone())
                .or_default()
                .push("system_bold".to_owned());
            loaded_bold = true;
            break;
        }
    }
    if loaded_system_ui {
        fonts
            .families
            .entry(bold_family.clone())
            .or_default()
            .push("system_ui".to_owned());
    }
    if !loaded_bold && !loaded_system_ui {
        let prop = fonts
            .families
            .get(&egui::FontFamily::Proportional)
            .cloned()
            .unwrap_or_default();
        fonts.families.insert(bold_family.clone(), prop);
    }

    // Load serif / monospace system fonts ONLY when the user selects those font styles.
    #[cfg(target_os = "android")]
    let serif_candidates: &[&str] = &[
        "/system/fonts/NotoSerif-Regular.ttf",
        "/system/fonts/DroidSerif-Regular.ttf",
    ];
    #[cfg(not(target_os = "android"))]
    let serif_candidates: &[&str] = &[
        "C:\\Windows\\Fonts\\georgia.ttf",
        "C:\\Windows\\Fonts\\times.ttf",
    ];

    #[cfg(target_os = "android")]
    let mono_candidates: &[&str] = &[
        "/system/fonts/DroidSansMono.ttf",
        "/system/fonts/RobotoMono-Regular.ttf",
        "/system/fonts/CutiveMono.ttf",
    ];
    #[cfg(not(target_os = "android"))]
    let mono_candidates: &[&str] = &[
        "C:\\Windows\\Fonts\\consola.ttf",
        "C:\\Windows\\Fonts\\lucon.ttf",
    ];

    let mut loaded_serif = false;
    if font_style == "serif" {
        for path in serif_candidates {
            if let Some(data) = system_font(path) {
                fonts
                    .font_data
                    .insert("system_serif".to_owned(), std::sync::Arc::new(data));
                fonts
                    .families
                    .entry(egui::FontFamily::Name("serif".into()))
                    .or_default()
                    .insert(0, "system_serif".to_owned());
                loaded_serif = true;
                break;
            }
        }
    }
    if font_style == "mono" {
        for path in mono_candidates {
            if let Some(data) = system_font(path) {
                fonts
                    .font_data
                    .insert("system_mono".to_owned(), std::sync::Arc::new(data));
                fonts
                    .families
                    .entry(egui::FontFamily::Monospace)
                    .or_default()
                    .insert(0, "system_mono".to_owned());
                fonts.font_data.remove("Hack");
                for fam in fonts.families.values_mut() {
                    fam.retain(|name| name != "Hack");
                }
                break;
            }
        }
    } else if loaded_system_ui {
        // Point Monospace to system_ui when mono style isn't active and drop bundled Hack font.
        fonts.font_data.remove("Hack");
        for fam in fonts.families.values_mut() {
            fam.retain(|name| name != "Hack");
        }
        fonts
            .families
            .entry(egui::FontFamily::Monospace)
            .or_default()
            .insert(0, "system_ui".to_owned());
    }

    // Load heavy multi-megabyte script fonts strictly on demand by UI language or detected
    // track/UI Unicode script so desktop and Android RAM stay low.
    #[cfg(target_os = "android")]
    let fallbacks: Vec<&str> = {
        let mut f = vec![
            "/system/fonts/NotoSansSymbols-Regular-Subsetted.ttf",
            "/system/fonts/NotoSansSymbols-Regular-Subsetted2.ttf",
            "/system/fonts/NotoSansSymbols2-Regular.ttf",
        ];
        if lang == "hi" || scripts.indic {
            f.push("/system/fonts/NotoSansDevanagari-Regular.ttf");
            f.push("/system/fonts/NotoSansDevanagariUI-Regular.ttf");
        }
        if lang == "ko" || scripts.korean {
            f.push("/system/fonts/NotoSansKR-Regular.otf");
        }
        if lang == "ja" || lang == "zh" || lang == "ko" || scripts.cjk || scripts.korean {
            f.push("/system/fonts/NotoSansCJK-Regular.ttc");
            f.push("/system/fonts/DroidSansFallback.ttf");
        }
        f
    };
    #[cfg(not(target_os = "android"))]
    let fallbacks: Vec<&str> = {
        let mut f: Vec<&str> = Vec::new();
        if !loaded_system_ui {
            f.push("C:\\Windows\\Fonts\\tahoma.ttf");
        }
        if lang == "hi" || scripts.indic {
            f.push("C:\\Windows\\Fonts\\Nirmala.ttf");
        }
        if lang == "ja" {
            f.push("C:\\Windows\\Fonts\\YuGothR.ttc");
        } else if lang == "zh" {
            f.push("C:\\Windows\\Fonts\\msyh.ttc");
        } else if scripts.cjk {
            f.push("C:\\Windows\\Fonts\\msgothic.ttc");
        }
        if lang == "ko" || scripts.korean {
            f.push("C:\\Windows\\Fonts\\malgun.ttf");
        }
        f
    };

    for (idx, path) in fallbacks.into_iter().enumerate() {
        if let Some(data) = system_font(path) {
            let key = format!("fallback_{idx}");
            fonts
                .font_data
                .insert(key.clone(), std::sync::Arc::new(data));
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .push(key.clone());
            fonts
                .families
                .entry(bold_family.clone())
                .or_default()
                .push(key.clone());
            if loaded_serif {
                fonts
                    .families
                    .entry(egui::FontFamily::Name("serif".into()))
                    .or_default()
                    .push(key);
            }
        }
    }
    ctx.set_fonts(fonts);
}

pub fn apply_font_style(ctx: &egui::Context, font_style: &str) {
    let target = match font_style {
        "serif" => egui::FontFamily::Name("serif".into()),
        "mono" => egui::FontFamily::Monospace,
        _ => egui::FontFamily::Proportional,
    };
    ctx.all_styles_mut(|s| {
        for (_, fid) in s.text_styles.iter_mut() {
            fid.family = target.clone();
        }
    });
}

pub fn apply_egui_visuals(ctx: &egui::Context, p: &ThemePalette) {
    let mut visuals = if p.is_light() { egui::Visuals::light() } else { egui::Visuals::dark() };
    visuals.panel_fill = p.primary;
    visuals.window_fill = p.surface;
    visuals.extreme_bg_color = p.card;
    visuals.faint_bg_color = with_alpha(p.surface, 180);
    visuals.override_text_color = Some(p.text_primary);
    visuals.selection.bg_fill = with_alpha(p.highlight, 42);
    visuals.selection.stroke = Stroke::new(1.0_f32, p.highlight);

    visuals.widgets.noninteractive.bg_fill = p.surface;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, with_alpha(p.border, 120));
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(10);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text_secondary);

    visuals.widgets.inactive.bg_fill = p.card;
    visuals.widgets.inactive.weak_bg_fill = p.card;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, with_alpha(p.border, 120));
    visuals.widgets.inactive.corner_radius = CornerRadius::same(10);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);

    visuals.widgets.hovered.bg_fill = p.shade(p.card, 0.08);
    visuals.widgets.hovered.weak_bg_fill = p.shade(p.card, 0.08);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, with_alpha(p.highlight, 130));
    visuals.widgets.hovered.corner_radius = CornerRadius::same(10);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.5_f32, p.text_primary);

    visuals.widgets.active.bg_fill = blend(p.card, p.highlight, 0.18);
    visuals.widgets.active.bg_stroke = Stroke::new(1.2_f32, p.highlight);
    visuals.widgets.active.corner_radius = CornerRadius::same(10);
    visuals.widgets.active.fg_stroke = Stroke::new(1.5_f32, p.text_primary);

    visuals.slider_trailing_fill = true;
    visuals.window_corner_radius = CornerRadius::same(16);
    visuals.window_shadow = Shadow {
        offset: [0, 8],
        blur: 24,
        spread: 0,
        color: Color32::from_black_alpha(if p.is_light() { 50 } else { 150 }),
    };

    ctx.set_visuals(visuals);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_font_needs_detects_scripts_selectively() {
        let mut latin = ScriptFontNeeds::default();
        latin.scan_str("Daft Punk - Instant Crush (feat. Julian Casablancas) 2013");
        assert!(!latin.indic && !latin.cjk && !latin.korean);

        let mut jp = ScriptFontNeeds::default();
        jp.scan_str("YOASOBI - アイドル");
        assert!(jp.cjk && !jp.korean && !jp.indic);

        let mut kr = ScriptFontNeeds::default();
        kr.scan_str("NewJeans - 하입보이");
        assert!(kr.korean && !kr.cjk && !kr.indic);

        let mut hi = ScriptFontNeeds::default();
        hi.scan_str("Arijit Singh - केसरिया");
        assert!(hi.indic && !hi.cjk && !hi.korean);
    }
}
