//! The WinUI type ramp and text styles.
//!
//! Sizes and weights come from the imported `*TextBlockStyle` styles. Their
//! `FontFamily` is `XamlAutoFontFamily`, which WinUI resolves to Segoe UI Variable
//! with automatic optical sizing; GPUI cannot set the `opsz` axis, so the nearest
//! named optical instance (Small, Text, or Display) is used instead.

use std::{
    cell::RefCell,
    collections::HashMap,
    path::Path,
    sync::{
        OnceLock,
        atomic::{AtomicU32, Ordering},
    },
};

use gpui::{
    Font, FontFallbacks, FontFeatures, FontStyle, FontWeight, Pixels, SharedString, Window, px,
};
use gpui_winui_theme::{ResourceValue, StyleKey, Theme, keys, styles};

/// The family WinUI uses for `XamlAutoFontFamily` on Windows 11.
const AUTO_FAMILY: &str = "Segoe UI Variable";
/// Optical size (in points) of each named Segoe UI Variable instance.
const OPTICAL_INSTANCES: [(&str, f32); 3] = [("Small", 8.0), ("Text", 10.5), ("Display", 36.0)];
/// Used when Segoe UI Variable is missing, as on Windows 10.
const AUTO_FALLBACKS: [&str; 1] = ["Segoe UI"];

/// OCD: Windows' own setting "Text size", as the bits of an `f32`. 0 means 1.
static TEXT_SCALE: AtomicU32 = AtomicU32::new(0);

/// OCD: how much larger the user wants text, from 1.0 to 2.25.
pub fn text_scale() -> f32 {
    match TEXT_SCALE.load(Ordering::Relaxed) {
        0 => 1.0,
        bits => f32::from_bits(bits),
    }
}

/// OCD: takes effect with the next drawing.
pub fn set_text_scale(scale: f32) {
    let scale = if scale.is_finite() { scale.clamp(1.0, 2.25) } else { 1.0 };
    TEXT_SCALE.store(scale.to_bits(), Ordering::Relaxed);
}

/// OCD: a font size as the user wants it. XAML lets small text grow more than large
/// text, with this formula.
pub fn scaled(size: f32) -> f32 {
    let extra = (18.0 - std::f32::consts::E * size.max(1.0).ln()).max(0.0);
    size + extra * (text_scale() - 1.0)
}

/// OCD: whether this Windows has "Segoe Fluent Icons". Windows 10 does not. GPUI drops
/// the whole font, its fallbacks too, when the first family is missing, and every icon
/// becomes an empty box. So the family that is there must come first.
pub fn has_fluent_icons() -> bool {
    static HAS: OnceLock<bool> = OnceLock::new();
    *HAS.get_or_init(|| {
        let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        Path::new(&windows).join(r"Fonts\SegoeIcons.ttf").exists()
    })
}

/// A text style of the WinUI type ramp.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TypeRamp {
    /// `CaptionTextBlockStyle`.
    Caption,
    /// `BodyTextBlockStyle`.
    Body,
    /// `BodyStrongTextBlockStyle`.
    BodyStrong,
    /// `BodyLargeTextBlockStyle`.
    BodyLarge,
    /// `BodyLargeStrongTextBlockStyle`.
    BodyLargeStrong,
    /// `SubtitleTextBlockStyle`.
    Subtitle,
    /// `TitleTextBlockStyle`.
    Title,
    /// `TitleLargeTextBlockStyle`.
    TitleLarge,
    /// `DisplayTextBlockStyle`.
    Display,
}

impl TypeRamp {
    /// The XAML style this ramp entry reads.
    pub fn style_key(self) -> StyleKey {
        match self {
            Self::Caption => styles::CAPTION_TEXT_BLOCK_STYLE,
            Self::Body => styles::BODY_TEXT_BLOCK_STYLE,
            Self::BodyStrong => styles::BODY_STRONG_TEXT_BLOCK_STYLE,
            Self::BodyLarge => styles::BODY_LARGE_TEXT_BLOCK_STYLE,
            Self::BodyLargeStrong => styles::BODY_LARGE_STRONG_TEXT_BLOCK_STYLE,
            Self::Subtitle => styles::SUBTITLE_TEXT_BLOCK_STYLE,
            Self::Title => styles::TITLE_TEXT_BLOCK_STYLE,
            Self::TitleLarge => styles::TITLE_LARGE_TEXT_BLOCK_STYLE,
            Self::Display => styles::DISPLAY_TEXT_BLOCK_STYLE,
        }
    }
}

/// A resolved font: family, fallbacks, size, and weight.
#[derive(Clone, Debug, PartialEq)]
pub struct TextSpec {
    /// Font family.
    pub family: SharedString,
    /// Fallback families.
    pub fallbacks: Vec<String>,
    /// Font size.
    pub size: Pixels,
    /// Font weight.
    pub weight: FontWeight,
}

impl TextSpec {
    /// The spec of a type ramp entry.
    pub fn ramp(theme: &Theme, ramp: TypeRamp) -> Self {
        let style = theme.style(ramp.style_key());
        let size = style
            .and_then(|s| s.get("FontSize"))
            .and_then(|v| v.double())
            .unwrap_or_else(|| theme.double(keys::CONTROL_CONTENT_THEME_FONT_SIZE))
            as f32;
        let weight = style
            .and_then(|s| s.get("FontWeight"))
            .and_then(|v| v.font_weight())
            .map_or(400.0, |w| f32::from(w.0));
        let family = style
            .and_then(|s| s.get("FontFamily"))
            .and_then(|v| v.literal())
            .unwrap_or("XamlAutoFontFamily");
        Self::new(family, size, weight)
    }

    /// The spec controls use for their content: `ContentControlThemeFontFamily`
    /// at `ControlContentThemeFontSize`.
    pub fn control(theme: &Theme) -> Self {
        let family = match theme.resolve(keys::CONTENT_CONTROL_THEME_FONT_FAMILY) {
            ResourceValue::FontFamily(family) => family,
            _ => "XamlAutoFontFamily",
        };
        Self::new(
            family,
            theme.double(keys::CONTROL_CONTENT_THEME_FONT_SIZE) as f32,
            400.0,
        )
    }

    /// The spec for the symbol font (`SymbolThemeFontFamily`) at `size`.
    pub fn symbol(theme: &Theme, size: f32) -> Self {
        let family = match theme.resolve(keys::SYMBOL_THEME_FONT_FAMILY) {
            ResourceValue::FontFamily(family) => family,
            _ => "Segoe Fluent Icons",
        };
        // OCD: see `has_fluent_icons`.
        if !has_fluent_icons() {
            return Self::new("Segoe MDL2 Assets", size, 400.0);
        }
        Self::new(family, size, 400.0)
    }

    /// A spec for an XAML family list (`"A,B"`), size, and weight.
    pub fn new(family: &str, size: f32, weight: f32) -> Self {
        let mut families = family.split(',').map(str::trim).filter(|f| !f.is_empty());
        let first = families.next().unwrap_or("XamlAutoFontFamily");
        let mut fallbacks: Vec<String> = families.map(str::to_owned).collect();
        // OCD: icons keep their size, because they lie in boxes of a fixed size.
        let is_symbols = first.contains("Icons") || first.contains("MDL2");
        let size = if is_symbols { size } else { scaled(size) };
        let family = if first == "XamlAutoFontFamily" {
            fallbacks.extend(AUTO_FALLBACKS.iter().map(|f| (*f).to_owned()));
            optical_family(size)
        } else {
            first.to_owned()
        };
        Self {
            family: family.into(),
            fallbacks,
            size: px(size),
            weight: FontWeight(weight),
        }
    }

    /// OCD: a copy with another family list, and the same size.
    pub fn with_family(self, family: &str) -> Self {
        let size = self.size;
        let mut spec = Self::new(family, f32::from(size), self.weight.0);
        spec.size = size;
        spec
    }

    /// Returns a copy with a different weight.
    pub fn with_weight(mut self, weight: f32) -> Self {
        self.weight = FontWeight(weight);
        self
    }

    /// Returns a copy with a different size, re-selecting the optical instance.
    pub fn with_size(self, size: f32) -> Self {
        let mut spec = self;
        // OCD: see `new`.
        let is_symbols = spec.family.contains("Icons") || spec.family.contains("MDL2");
        let size = if is_symbols { size } else { scaled(size) };
        if spec.family.starts_with(AUTO_FAMILY) {
            spec.family = optical_family(size).into();
        }
        spec.size = px(size);
        spec
    }

    /// The GPUI font.
    pub fn font(&self) -> Font {
        Font {
            family: self.family.clone(),
            features: FontFeatures::default(),
            fallbacks: (!self.fallbacks.is_empty())
                .then(|| FontFallbacks::from_fonts(self.fallbacks.clone())),
            weight: self.weight,
            style: FontStyle::Normal,
        }
    }

    /// The width of `text` laid out on one line with this font.
    pub fn measure(&self, text: &str, window: &Window) -> Pixels {
        let run = gpui::TextRun {
            len: text.len(),
            font: self.font(),
            color: gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        window
            .text_system()
            .layout_line(text, self.size, &[run], None)
            .width
    }

    /// The font's natural line height (ascent plus descent), which XAML uses for a
    /// `TextBlock` without an explicit `LineHeight`, rounded to device pixels as
    /// XAML layout rounding does. Cached per font, size, and scale factor.
    pub fn line_height(&self, window: &Window) -> Pixels {
        thread_local! {
            static CACHE: RefCell<HashMap<(SharedString, [u32; 3]), Pixels>> = RefCell::default();
        }
        let scale = window.scale_factor();
        let key = (
            self.family.clone(),
            [
                f32::from(self.size).to_bits(),
                self.weight.0.to_bits(),
                scale.to_bits(),
            ],
        );
        if let Some(height) = CACHE.with(|cache| cache.borrow().get(&key).copied()) {
            return height;
        }
        let text_system = window.text_system();
        let font_id = text_system.resolve_font(&self.font());
        // GPUI reports the descent as a negative offset from the baseline.
        let natural = f32::from(text_system.ascent(font_id, self.size))
            + f32::from(text_system.descent(font_id, self.size)).abs();
        let height = px((natural * scale).round() / scale);
        CACHE.with(|cache| cache.borrow_mut().insert(key, height));
        height
    }
}

/// The Segoe UI Variable named instance whose optical size is nearest to `size` pixels.
fn optical_family(size: f32) -> String {
    let points = size * 0.75;
    let (name, _) = OPTICAL_INSTANCES
        .iter()
        .min_by(|a, b| (a.1 - points).abs().total_cmp(&(b.1 - points).abs()))
        .copied()
        .unwrap_or(("Text", 10.5));
    format!("{AUTO_FAMILY} {name}")
}

#[cfg(test)]
mod tests {
    use gpui_winui_theme::ThemeVariant;

    use super::*;

    #[test]
    fn ramp_reads_text_block_styles() {
        let theme = Theme::new(ThemeVariant::Light);
        let body = TextSpec::ramp(&theme, TypeRamp::Body);
        assert_eq!((body.size, body.weight), (px(14.0), FontWeight(400.0)));
        assert_eq!(body.family.as_ref(), "Segoe UI Variable Text");
        let title = TextSpec::ramp(&theme, TypeRamp::TitleLarge);
        assert_eq!((title.size, title.weight), (px(40.0), FontWeight(600.0)));
        assert_eq!(title.family.as_ref(), "Segoe UI Variable Display");
        let caption = TextSpec::ramp(&theme, TypeRamp::Caption);
        assert_eq!(caption.size, px(12.0));
    }

    #[test]
    fn small_text_grows_more_than_large_text() {
        // The scale is one for the whole program, so this puts it back.
        set_text_scale(2.25);
        let (small, large) = (scaled(14.0), scaled(28.0));
        set_text_scale(1.0);
        assert!((27.0..28.0).contains(&small), "{small}");
        assert!((38.5..39.5).contains(&large), "{large}");
        assert_eq!(scaled(14.0), 14.0);
    }

    #[test]
    fn symbol_font_comes_from_theme() {
        if !has_fluent_icons() {
            return;
        }
        let spec = TextSpec::symbol(&Theme::new(ThemeVariant::Dark), 16.0);
        assert_eq!(spec.family.as_ref(), "Segoe Fluent Icons");
        assert_eq!(spec.fallbacks, vec!["Segoe MDL2 Assets".to_owned()]);
    }
}
