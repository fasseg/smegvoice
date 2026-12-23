//! UI themes: the built-in ones plus the user's own (JSON in ~/.config/smegvoice/themes/).

use std::path::{Path, PathBuf};

use iced::theme::palette::{Extended, Pair, mix};
use iced::theme::{Mode, Palette};
use iced::widget::{button, text};
use iced::{Border, Color, Theme, color};
use serde::Deserialize;

/// Not a theme itself: picks `DARK` or `LIGHT` to match the desktop.
pub const SYSTEM: &str = "System";
pub const DEFAULT: &str = DARK;
const DARK: &str = "SmegVoice Dark";
const LIGHT: &str = "SmegVoice Light";
const HIGH_CONTRAST: &str = "High Contrast";

// Deliberately low in saturation: the accent marks what is active, it doesn't decorate.
const DARK_PALETTE: Palette = Palette {
    background: color!(0x1e1f22),
    text: color!(0xd9dade),
    primary: color!(0x6c6890),
    success: color!(0x6a9a7a),
    warning: color!(0xb89a5e),
    danger: color!(0xa85a55),
};

const LIGHT_PALETTE: Palette = Palette {
    background: color!(0xf6f6f6),
    text: color!(0x2b2c31),
    primary: color!(0x625e88),
    success: color!(0x55896a),
    warning: color!(0xb08d48),
    danger: color!(0xa9524c),
};

const BUILTIN: [(&str, Palette); 5] = [
    (DARK, DARK_PALETTE),
    (LIGHT, LIGHT_PALETTE),
    (
        "Dungeon",
        Palette {
            background: color!(0x23201d),
            text: color!(0xddd5c8),
            primary: color!(0x86694a),
            success: color!(0x7c8f68),
            warning: color!(0xb89c5e),
            danger: color!(0x9e5649),
        },
    ),
    (
        "Midnight",
        Palette {
            background: color!(0x1a1f27),
            text: color!(0xd3dae3),
            primary: color!(0x4d6f8c),
            success: color!(0x639684),
            warning: color!(0xb59b62),
            danger: color!(0xa55a58),
        },
    ),
    (
        HIGH_CONTRAST,
        Palette {
            background: color!(0x000000),
            text: color!(0xffffff),
            primary: color!(0xffd500),
            success: color!(0x00ff66),
            warning: color!(0xff9900),
            danger: color!(0xff4040),
        },
    ),
];

#[derive(Debug, Clone, PartialEq)]
pub struct UiTheme {
    pub name: String,
    pub palette: Palette,
}

/// A theme file. Unknown keys are errors, so that typos don't go unnoticed.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ThemeFile {
    /// Defaults to the file name.
    name: Option<String>,
    background: String,
    text: String,
    primary: String,
    success: Option<String>,
    warning: Option<String>,
    danger: Option<String>,
}

pub struct Themes {
    /// Built-in themes first, then the user's by file name.
    pub list: Vec<UiTheme>,
    /// Theme files that could not be used, and why.
    pub problems: Vec<String>,
}

impl Themes {
    pub fn dir() -> PathBuf {
        crate::store::config_dir().join("themes")
    }

    pub fn load() -> Themes {
        Themes::load_from(&Themes::dir())
    }

    pub fn load_from(dir: &Path) -> Themes {
        let mut themes = Themes {
            list: BUILTIN.iter().map(|(name, palette)| UiTheme { name: name.to_string(), palette: *palette }).collect(),
            problems: Vec::new(),
        };
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
            .map(|entries| entries.flatten().map(|e| e.path()).collect())
            .unwrap_or_default(); // the directory is optional
        files.retain(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("json")));
        files.sort();
        for path in files {
            let result = read_theme(&path).and_then(|t| {
                if t.name == SYSTEM || themes.find(&t.name).is_some() {
                    return Err(format!("there is already a theme called \"{}\"", t.name));
                }
                Ok(t)
            });
            match result {
                Ok(t) => themes.list.push(t),
                Err(e) => {
                    let file = path.file_name().unwrap_or_default().to_string_lossy();
                    themes.problems.push(format!("{file}: {e}"));
                }
            }
        }
        themes
    }

    pub fn find(&self, name: &str) -> Option<&UiTheme> {
        self.list.iter().find(|t| t.name == name)
    }

    /// The colours to use for the theme setting `name`. An unknown name gives the default theme.
    pub fn palette(&self, name: &str, system: Mode) -> Palette {
        match (name, system) {
            (SYSTEM, Mode::Light) => LIGHT_PALETTE,
            (SYSTEM, _) => DARK_PALETTE,
            _ => self.find(name).map_or(DARK_PALETTE, |t| t.palette),
        }
    }

    pub fn resolve(&self, name: &str, system: Mode) -> Theme {
        let min_contrast = if name == HIGH_CONTRAST { 3.0 } else { 1.4 };
        Theme::custom_with_fn(name.to_string(), self.palette(name, system), |p| extended(p, min_contrast))
    }
}

/// iced derives borders, slider rails and card backgrounds from the window background, but on
/// (nearly) black they would hardly be visible. Raises them to a minimum contrast.
fn extended(palette: Palette, min_contrast: f32) -> Extended {
    let mut e = Extended::generate(palette);
    let b = &mut e.background;
    for (pair, min) in [
        (&mut b.weak, 1.0 + (min_contrast - 1.0) * 0.4),
        (&mut b.neutral, 1.0 + (min_contrast - 1.0) * 0.7),
        (&mut b.strong, min_contrast),
        (&mut b.stronger, min_contrast * 1.05),
        (&mut b.strongest, min_contrast * 1.1),
    ] {
        let mut amount = 0.0;
        while pair.color.relative_contrast(palette.background) < min && amount < 1.0 {
            amount += 0.005;
            *pair = Pair::new(mix(palette.background, palette.text, amount), palette.text);
        }
    }
    e
}

/// Text style for descriptions and hints: less prominent, but readable on cards in every theme.
pub fn muted(theme: &Theme) -> text::Style {
    text::Style { color: Some(theme.palette().text.scale_alpha(0.7)) }
}

/// Style for ordinary buttons. iced's `button::secondary` is a bright slab on dark themes that
/// competes with the accent colour; this one is a shade of the window, like the pick lists.
pub fn quiet_button(theme: &Theme, status: button::Status) -> button::Style {
    let b = &theme.extended_palette().background;
    let pair = match status {
        button::Status::Hovered => b.strong,
        _ => b.weak,
    };
    button::Style {
        background: Some(pair.color.into()),
        text_color: pair.text,
        border: Border { radius: 2.0.into(), width: 1.0, color: b.strong.color },
        ..Default::default()
    }
}

fn read_theme(path: &Path) -> Result<UiTheme, String> {
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    let file: ThemeFile = serde_json::from_slice(&data).map_err(|e| e.to_string())?;
    let background = parse_color("background", &file.background)?;
    let base = if background.relative_luminance() > 0.18 { LIGHT_PALETTE } else { DARK_PALETTE };
    let optional = |key: &str, value: &Option<String>, default: Color| {
        value.as_deref().map_or(Ok(default), |v| parse_color(key, v))
    };
    let palette = Palette {
        background,
        text: parse_color("text", &file.text)?,
        primary: parse_color("primary", &file.primary)?,
        success: optional("success", &file.success, base.success)?,
        warning: optional("warning", &file.warning, base.warning)?,
        danger: optional("danger", &file.danger, base.danger)?,
    };
    let name = file
        .name
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| path.file_stem().unwrap_or_default().to_string_lossy().into_owned());
    Ok(UiTheme { name, palette })
}

/// Parses an opaque "#rrggbb" or "#rgb" colour.
fn parse_color(key: &str, value: &str) -> Result<Color, String> {
    let hex = value.trim();
    let digits = hex.strip_prefix('#').unwrap_or(hex);
    // iced's parser slices by byte and also accepts an alpha channel, so check first.
    let valid = matches!(digits.len(), 3 | 6) && digits.bytes().all(|b| b.is_ascii_hexdigit());
    valid
        .then(|| digits.parse().ok())
        .flatten()
        .ok_or_else(|| format!("{key}: \"{value}\" is not a colour like \"#8e44ff\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh theme directory with the given files, removed again on drop.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(test: &str, files: &[(&str, &str)]) -> TempDir {
            let dir = std::env::temp_dir().join(format!("smegvoice-{test}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            for (name, data) in files {
                std::fs::write(dir.join(name), data).unwrap();
            }
            TempDir(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn builtin_themes_are_readable() {
        let themes = Themes::load_from(Path::new("/nonexistent"));
        assert!(themes.problems.is_empty());
        assert!(themes.find(DEFAULT).is_some());
        for t in &themes.list {
            let theme = themes.resolve(&t.name, Mode::None);
            let p = theme.extended_palette();
            // text on the window, on cards and on buttons
            for (what, a, b) in [
                ("window", t.palette.text, t.palette.background),
                ("card", p.background.weak.text, p.background.weak.color),
                ("primary", p.primary.base.text, p.primary.base.color),
                ("quiet button", p.background.strong.text, p.background.strong.color),
                ("danger", p.danger.base.text, p.danger.base.color),
            ] {
                let contrast = a.relative_contrast(b);
                assert!(contrast >= 3.0, "{}: {what} contrast is only {contrast:.1}", t.name);
            }
        }
    }

    #[test]
    fn borders_are_visible_on_black() {
        let theme = |min| extended(Palette { background: Color::BLACK, ..DARK_PALETTE }, min).background;
        assert!(theme(1.4).strong.color.relative_contrast(Color::BLACK) >= 1.4);
        assert!(theme(3.0).strong.color.relative_contrast(Color::BLACK) >= 3.0);
    }

    #[test]
    fn default_theme_colours_are_iced_defaults() {
        let themes = Themes::load_from(Path::new("/nonexistent"));
        assert_eq!(themes.resolve(DEFAULT, Mode::None).extended_palette(), &Extended::generate(DARK_PALETTE));
    }

    #[test]
    fn system_follows_the_desktop() {
        let themes = Themes::load_from(Path::new("/nonexistent"));
        assert_eq!(themes.palette(SYSTEM, Mode::Light), LIGHT_PALETTE);
        assert_eq!(themes.palette(SYSTEM, Mode::Dark), DARK_PALETTE);
        assert_eq!(themes.palette(SYSTEM, Mode::None), DARK_PALETTE);
        assert_eq!(themes.palette(LIGHT, Mode::Dark), LIGHT_PALETTE);
        assert_eq!(themes.palette("Gone", Mode::Light), DARK_PALETTE);
    }

    #[test]
    fn user_themes_are_loaded() {
        let dir = TempDir::new("load", &[
            ("mint.json", r##"{"name": "Mint", "background": "#fff", "text": "#102020", "primary": "#00AA88"}"##),
            ("ocean.json", r##"{"background": "#001020", "text": "#eeeeee", "primary": "#3399ff", "danger": "#ff0000"}"##),
            ("notes.txt", "not a theme"),
        ]);
        let themes = Themes::load_from(&dir.0);
        assert_eq!(themes.problems, Vec::<String>::new());
        assert_eq!(themes.list.len(), BUILTIN.len() + 2);
        let mint = themes.find("Mint").unwrap().palette;
        assert_eq!(mint.background, Color::WHITE);
        assert_eq!(mint.danger, LIGHT_PALETTE.danger);
        let ocean = themes.find("ocean").unwrap().palette;
        assert_eq!(ocean.danger, color!(0xff0000));
        assert_eq!(ocean.success, DARK_PALETTE.success);
    }

    #[test]
    fn bad_theme_files_are_reported() {
        let ok = r##""text": "#eee", "primary": "#39f""##;
        let files = [
            ("a.json", "{".to_string()),
            ("b.json", format!(r##"{{"background": "blue", {ok}}}"##)),
            ("c.json", format!(r##"{{"background": "#ääa", {ok}}}"##)),
            ("d.json", format!(r##"{{"background": "#000", "dangr": "#f00", {ok}}}"##)),
            ("e.json", format!(r##"{{"background": "#000", "name": "{DARK}", {ok}}}"##)),
            ("f.json", format!(r##"{{"background": "#000", "name": "{SYSTEM}", {ok}}}"##)),
        ];
        let dir = TempDir::new("bad", &files.each_ref().map(|(n, d)| (*n, d.as_str())));
        let themes = Themes::load_from(&dir.0);
        assert_eq!(themes.list.len(), BUILTIN.len());
        assert_eq!(themes.problems.len(), files.len(), "{:?}", themes.problems);
        for ((name, _), problem) in files.iter().zip(&themes.problems) {
            assert!(problem.starts_with(name), "{problem}");
        }
    }
}
