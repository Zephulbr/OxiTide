//! Studio's *Desktop* tone (LX-D13 to LX-D17): the desktop's own colours, fitted so that
//! everything on them can be read. This is the part that knows no desktop: the colour file and
//! KDE's as text, and the fitting. `linux/colors.rs` finds the sources and follows them.

// Only Linux has sources; the rest is built everywhere, so its tests run everywhere.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

use serde::{Deserialize, Serialize};

use crate::palette::{
    color_code, contrast_ratio, luminance, parse_color, readable, shifted, srgb_to_oklch, Room,
};
use crate::system_accent::Rgb;

/// Emitted with [`DesktopColors`] when they change.
pub const EVENT: &str = "desktop_colors";

/// `[linux] color_source`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorSource {
    /// The colour file, then the desktop's own.
    #[default]
    Auto,
    Gtk,
    Kde,
    File,
}

/// What one source says. Every colour may be missing.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Colors {
    pub background: Option<Rgb>,
    pub surface: Option<Rgb>,
    pub text: Option<Rgb>,
    pub text_muted: Option<Rgb>,
    pub line: Option<Rgb>,
    pub accent: Option<Rgb>,
    pub error: Option<Rgb>,
    pub success: Option<Rgb>,
    pub warning: Option<Rgb>,
    /// Only the colour file can say it; else the background tells.
    pub dark: Option<bool>,
}

/// The tone as the UI puts it on its tokens (`lib/deskTone.ts`), in `#rrggbb`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Tone {
    pub dark: bool,
    pub background: String,
    pub surface_1: String,
    pub surface_2: String,
    pub surface_3: String,
    /// Menus and open lists.
    pub float: String,
    pub text: String,
    pub text_muted: String,
    pub line: String,
    /// `None` keeps the theme's.
    pub error: Option<String>,
    pub success: Option<String>,
    pub warning: Option<String>,
}

/// What Settings and the page need to know.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DesktopColors {
    pub tone: Option<Tone>,
    /// The sources that have a background colour now.
    pub sources: Vec<ColorSource>,
    pub chosen: ColorSource,
    /// Where the colour file belongs, for the user to read.
    pub file: String,
    /// Why the colour file was not understood; its last good colours stay.
    pub problem: Option<String>,
}

/// One set out of several, the first in the list winning. The room (background, surface, text,
/// lines) comes from one source as a whole, because half of one theme on half of another cannot
/// be read; the signal colours each on their own.
pub fn merged(sources: &[Colors]) -> Colors {
    let room = sources
        .iter()
        .find(|colors| colors.background.is_some())
        .copied()
        .unwrap_or_default();
    let first = |pick: fn(&Colors) -> Option<Rgb>| sources.iter().find_map(pick);
    Colors {
        accent: first(|c| c.accent),
        error: first(|c| c.error),
        success: first(|c| c.success),
        warning: first(|c| c.warning),
        ..room
    }
}

/// The background's lightness has a limit on each side, so that text at 7:1 exists on the
/// surfaces made from it.
const DARK_MOST: f32 = 0.34;
const LIGHT_LEAST: f32 = 0.88;
/// How far a surface may lie from the background.
const SURFACE_REACH: f32 = 0.06;

/// The tone made from `colors`, or `None` without a background. The background stays as it is
/// unless nothing could be read on it; the rest is fitted to it.
pub fn fit(colors: &Colors) -> Option<Tone> {
    let given = colors.background?;
    let dark = colors.dark.unwrap_or(luminance(given) < 0.18);
    let room = if dark { Room::Dark } else { Room::Light };
    let l = |rgb: Rgb| srgb_to_oklch(rgb.0, rgb.1, rgb.2).l;
    let to = |rgb: Rgb, lightness: f32| {
        if (l(rgb) - lightness).abs() < 0.002 {
            rgb
        } else {
            shifted(rgb, lightness)
        }
    };
    let background = to(
        given,
        if dark {
            l(given).min(DARK_MOST)
        } else {
            l(given).max(LIGHT_LEAST)
        },
    );
    let base = l(background);
    let surface_1 = match colors.surface {
        Some(surface) => to(
            surface,
            l(surface).clamp(base - SURFACE_REACH, (base + SURFACE_REACH).min(1.0)),
        ),
        None => to(
            background,
            (base + if dark { 0.035 } else { 0.02 }).min(1.0),
        ),
    };
    // Each step stands out from both of the above: lighter in the dark, darker in the light.
    let (edge, step) = if dark {
        (base.max(l(surface_1)), 0.02)
    } else {
        (base.min(l(surface_1)), -0.02)
    };
    let surface_2 = to(background, edge + step);
    let surface_3 = to(background, edge + 2.0 * step);
    // The hardest ground there is: what reads here reads on every surface.
    let ground = luminance(surface_3);
    let fitted = |rgb: Rgb, ratio: f32| {
        if contrast_ratio(rgb, ground) >= ratio {
            rgb
        } else {
            readable(srgb_to_oklch(rgb.0, rgb.1, rgb.2), ground, ratio, room)
        }
    };
    let plain = if dark {
        (0xf2, 0xf2, 0xf2)
    } else {
        (0x1a, 0x1a, 0x1a)
    };
    let text = fitted(colors.text.unwrap_or(plain), 7.0);
    let text_muted = fitted(
        colors.text_muted.unwrap_or(mixed(text, background, 0.62)),
        4.5,
    );
    let line = colors.line.unwrap_or(mixed(text, background, 0.14));
    let signal = |rgb: Option<Rgb>| rgb.map(|rgb| color_code(fitted(rgb, 4.5)));
    Some(Tone {
        dark,
        background: color_code(background),
        surface_1: color_code(surface_1),
        surface_2: color_code(surface_2),
        surface_3: color_code(surface_3),
        float: color_code(if dark { surface_3 } else { surface_1 }),
        text: color_code(text),
        text_muted: color_code(text_muted),
        line: color_code(line),
        error: signal(colors.error),
        success: signal(colors.success),
        warning: signal(colors.warning),
    })
}

/// `share` of `over` on `under`, as an alpha of the same size would show it.
pub fn mixed(over: Rgb, under: Rgb, share: f32) -> Rgb {
    let mix = |a: u8, b: u8| (a as f32 * share + b as f32 * (1.0 - share)).round() as u8;
    (
        mix(over.0, under.0),
        mix(over.1, under.1),
        mix(over.2, under.2),
    )
}

/// A colour file larger than this is not one.
pub const FILE_LIMIT: u64 = 64 * 1024;

/// The colour file (spec §4). `desktop_dark` chooses between its `[dark]` and `[light]` tables
/// where the file does not say. A key that is unknown or not a colour is ignored; text that is
/// not TOML is an error, with its line.
pub fn parse_file(text: &str, desktop_dark: bool) -> Result<Colors, String> {
    let table: toml::Table = toml::from_str(text).map_err(|e: toml::de::Error| {
        let line = e.span().map_or(1, |span| {
            1 + text[..span.start.min(text.len())].matches('\n').count()
        });
        format!("line {line}: {}", e.message())
    })?;
    let dark = match table.get("mode").and_then(|v| v.as_str()) {
        Some("dark") => Some(true),
        Some("light") => Some(false),
        _ => None,
    };
    let section = if dark.unwrap_or(desktop_dark) {
        "dark"
    } else {
        "light"
    };
    let own = table.get(section).and_then(|v| v.as_table());
    let color = |key: &str| {
        let read = |table: &toml::Table| table.get(key)?.as_str().and_then(parse_color);
        own.and_then(read).or_else(|| read(&table))
    };
    Ok(Colors {
        background: color("background"),
        surface: color("surface"),
        text: color("text"),
        text_muted: color("text_muted"),
        line: color("line"),
        accent: color("accent"),
        error: color("error"),
        success: color("success"),
        warning: color("warning"),
        dark,
    })
}

/// KDE's `kdeglobals`: the colour scheme in use, as Plasma writes it there. Qt is not needed.
pub fn parse_kde(text: &str) -> Colors {
    let value = |section: &str, key: &str| {
        let mut inside = false;
        for line in text.lines().map(str::trim) {
            if let Some(name) = line.strip_prefix('[') {
                inside = name.strip_suffix(']') == Some(section);
            } else if inside {
                if let Some((name, value)) = line.split_once('=') {
                    if name.trim() == key {
                        return kde_color(value);
                    }
                }
            }
        }
        None
    };
    let window = |key: &str| value("Colors:Window", key);
    Colors {
        background: window("BackgroundNormal"),
        surface: value("Colors:View", "BackgroundNormal"),
        text: window("ForegroundNormal"),
        text_muted: window("ForegroundInactive"),
        line: None,
        accent: value("General", "AccentColor")
            .or_else(|| value("Colors:Selection", "BackgroundNormal")),
        error: window("ForegroundNegative"),
        success: window("ForegroundPositive"),
        warning: window("ForegroundNeutral"),
        dark: None,
    }
}

/// `35,38,41`, sometimes with an alpha, or a code.
fn kde_color(value: &str) -> Option<Rgb> {
    let mut parts = value.split(',').map(|part| part.trim().parse::<u8>());
    match (parts.next(), parts.next(), parts.next()) {
        (Some(Ok(r)), Some(Ok(g)), Some(Ok(b))) => Some((r, g, b)),
        _ => parse_color(value),
    }
}

/// The background alone, for the window before the page paints.
pub fn background(tone: &Tone) -> Option<Rgb> {
    parse_color(&tone.background)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb(code: &str) -> Rgb {
        parse_color(code).unwrap()
    }

    fn colors(background: &str, surface: &str, text: &str, accent: &str) -> Colors {
        Colors {
            background: parse_color(background),
            surface: parse_color(surface),
            text: parse_color(text),
            accent: parse_color(accent),
            ..Colors::default()
        }
    }

    /// Palettes people really use, and three no one could read as they are.
    fn palettes() -> Vec<(&'static str, bool, Colors)> {
        vec![
            (
                "Mint-Y-Dark",
                true,
                colors("#2e2e33", "#333339", "#e4e4e5", "#1f9ede"),
            ),
            (
                "Mint-Y",
                false,
                colors("#f8f8f9", "#ffffff", "#202020", "#35a854"),
            ),
            (
                "Mint-X",
                false,
                colors("#d6d6d6", "#f7f7f7", "#212121", "#9ab87c"),
            ),
            (
                "Adwaita dark",
                true,
                colors("#353535", "#2d2d2d", "#eeeeec", "#15539e"),
            ),
            (
                "Adwaita",
                false,
                colors("#f6f5f4", "#ffffff", "#2e3436", "#3584e4"),
            ),
            (
                "Breeze Dark",
                true,
                colors("#202326", "#141618", "#fcfcfc", "#3daee9"),
            ),
            (
                "Breeze",
                false,
                colors("#eff0f1", "#ffffff", "#232629", "#3daee9"),
            ),
            (
                "Catppuccin Mocha",
                true,
                colors("#1e1e2e", "#313244", "#cdd6f4", "#cba6f7"),
            ),
            (
                "Catppuccin Latte",
                false,
                colors("#eff1f5", "#ccd0da", "#4c4f69", "#8839ef"),
            ),
            (
                "Gruvbox",
                true,
                colors("#282828", "#3c3836", "#ebdbb2", "#fe8019"),
            ),
            (
                "Nord",
                true,
                colors("#2e3440", "#3b4252", "#d8dee9", "#88c0d0"),
            ),
            (
                "Tokyo Night",
                true,
                colors("#1a1b26", "#24283b", "#c0caf5", "#7aa2f7"),
            ),
            (
                "pywal, low contrast",
                true,
                colors("#3a2f2a", "#5b4a42", "#8a7668", "#7a5c4a"),
            ),
            (
                "mid grey on mid grey",
                true,
                colors("#6a6a6a", "#7a7a7a", "#808080", "#757575"),
            ),
            (
                "yellow on white",
                false,
                colors("#ffffff", "#fffff0", "#ffee00", "#ffff66"),
            ),
        ]
    }

    #[test]
    fn every_palette_can_be_read_on_every_surface() {
        for (name, dark, given) in palettes() {
            let tone = fit(&given).unwrap();
            assert_eq!(tone.dark, dark, "{name}");
            for surface in [
                &tone.background,
                &tone.surface_1,
                &tone.surface_2,
                &tone.surface_3,
                &tone.float,
            ] {
                let ground = luminance(rgb(surface));
                let text = contrast_ratio(rgb(&tone.text), ground);
                let muted = contrast_ratio(rgb(&tone.text_muted), ground);
                assert!(
                    text >= 7.0 && muted >= 4.5,
                    "{name} on {surface}: {text} {muted}"
                );
            }
        }
    }

    #[test]
    fn a_good_theme_keeps_its_own_colours() {
        for (name, _, given) in palettes().into_iter().take(12) {
            let tone = fit(&given).unwrap();
            if name != "Mint-X" {
                assert_eq!(rgb(&tone.background), given.background.unwrap(), "{name}");
            }
        }
        let mocha = fit(&palettes()[7].2).unwrap();
        assert_eq!(mocha.text, "#cdd6f4");
        let mint = fit(&palettes()[0].2).unwrap();
        assert_eq!(
            (mint.surface_1.as_str(), mint.text.as_str()),
            ("#333339", "#e4e4e5")
        );
    }

    #[test]
    fn the_surfaces_step_away_from_the_background() {
        for (name, dark, given) in palettes() {
            let tone = fit(&given).unwrap();
            let light = |code: &str| luminance(rgb(code));
            let (two, three) = (light(&tone.surface_2), light(&tone.surface_3));
            let (one, ground) = (light(&tone.surface_1), light(&tone.background));
            if dark {
                assert!(three > two && two > one.max(ground), "{name}");
            } else {
                assert!(three < two && two < one.min(ground), "{name}");
            }
        }
    }

    #[test]
    fn a_background_is_enough_and_without_one_there_is_no_tone() {
        let only = Colors {
            background: Some((0x1a, 0x1b, 0x26)),
            ..Colors::default()
        };
        assert_eq!(fit(&only).unwrap().text, "#f2f2f2");
        assert_eq!(fit(&Colors::default()), None);
    }

    #[test]
    fn the_file_reads_its_table_for_the_theme() {
        let text = "accent = \"#7aa2f7\"\nbackground = \"#1a1b26\"\n\
                    [light]\nbackground = \"#e1e2e7\"\n";
        let dark = parse_file(text, true).unwrap();
        assert_eq!(dark.background, Some((0x1a, 0x1b, 0x26)));
        let light = parse_file(text, false).unwrap();
        assert_eq!(light.background, Some((0xe1, 0xe2, 0xe7)));
        assert_eq!(
            light.accent, dark.accent,
            "what the table leaves out is above it"
        );
        // The file's own word goes before the desktop's.
        let fixed = parse_file(&format!("mode = \"light\"\n{text}"), true).unwrap();
        assert_eq!(fixed.background, light.background);
        assert_eq!(fixed.dark, Some(false));
    }

    #[test]
    fn a_bad_colour_is_left_out_and_bad_toml_names_its_line() {
        let odd = "background = \"#1a1b26\"\ntext = \"blue\"\naccent = 7\nshiny = true\n";
        let read = parse_file(odd, true).unwrap();
        assert_eq!(read.background, Some((0x1a, 0x1b, 0x26)));
        assert_eq!((read.text, read.accent), (None, None));
        let broken = parse_file("background = \"#1a1b26\"\ntext = \n", true).unwrap_err();
        assert!(broken.starts_with("line 2: "), "{broken}");
        assert_eq!(parse_file("", true), Ok(Colors::default()));
    }

    #[test]
    fn kde_s_colours_are_read_from_its_ini_file() {
        let text = "[General]\nColorScheme=BreezeDark\nAccentColor=233,100,58\n\n\
                    [Colors:View]\nBackgroundNormal=20,22,24\n\n\
                    [Colors:Window]\nBackgroundNormal=32,35,38\nForegroundInactive=161,169,177\n\
                    ForegroundNegative=218,68,83\nForegroundNormal=252,252,252,255\n";
        let kde = parse_kde(text);
        assert_eq!(kde.background, Some((32, 35, 38)));
        assert_eq!(kde.surface, Some((20, 22, 24)));
        assert_eq!(kde.text, Some((252, 252, 252)));
        assert_eq!(kde.accent, Some((233, 100, 58)));
        assert_eq!(kde.error, Some((218, 68, 83)));
        assert_eq!(kde.success, None);
        // Plasma's defaults are not written: then there is nothing to go by.
        assert_eq!(
            parse_kde("[General]\nColorScheme=BreezeLight\n").background,
            None
        );
    }

    #[test]
    fn a_room_comes_from_one_source_and_signals_from_any() {
        let file = Colors {
            accent: Some((1, 2, 3)),
            text: Some((9, 9, 9)),
            ..Colors::default()
        };
        let gtk = Colors {
            error: Some((200, 0, 0)),
            ..colors("#f6f5f4", "#ffffff", "#2e3436", "#3584e4")
        };
        let both = merged(&[file, gtk]);
        assert_eq!(both.accent, Some((1, 2, 3)));
        assert_eq!(both.background, gtk.background);
        assert_eq!(both.text, gtk.text, "text without a background is no room");
        assert_eq!(both.error, gtk.error);
    }
}
