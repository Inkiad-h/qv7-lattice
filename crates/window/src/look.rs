//! The small parts that our pages are made of. Colours and sizes come from
//! WinUI, so nothing in here names a colour of its own.
use gpui::{AnyElement, App, Div, ElementId, FontWeight, Hsla, Pixels, RenderImage, SharedString, Text, div, linear_color_stop, linear_gradient, prelude::*, px, rgb};
use gpui_winui::icons::{Glyph, glyphs};
use gpui_winui::text::{self, TextSpec, TypeRamp};
use gpui_winui::theme::{ResourceKey, ThemeVariant, Thickness, keys};
use gpui_winui::{Button, CheckBox, FontIcon, ToggleSwitch, ToolTip, ToolTipExt, ToolTipService, active_theme, paint};
use std::sync::Arc;

pub const EDGE: f32 = 36.;
pub const NARROW_EDGE: f32 = 16.;

pub fn color(key: ResourceKey, cx: &App) -> Hsla {
    paint::hsla(active_theme(cx).color(key))
}

/// A check box without words is 120 wide in WinUI, which leaves a hole in a row.
pub fn tick_box(tick: CheckBox) -> Div {
    div().w(px(20.)).flex_none().overflow_hidden().child(tick.min_w(px(20.)))
}

/// Text that matters less. A contrast theme knows no such text, and there a row under
/// the pointer gives all of its text another colour.
pub trait Quiet: Styled + Sized {
    fn quietly(self, cx: &App) -> Self {
        let theme = active_theme(cx);
        if theme.variant() == ThemeVariant::HighContrast { self } else { self.text_color(color(keys::TEXT_FILL_COLOR_SECONDARY_BRUSH, cx)) }
    }
}

impl<T: Styled> Quiet for T {}

/// How much larger ordinary text is than it was drawn. Windows has a setting for it.
pub fn growth() -> f32 {
    text::scaled(14.) / 14.
}

/// The height of a row that was drawn this high and has this many lines of text.
pub fn tall(height: f32, lines: f32) -> Pixels {
    px((height + lines * 20. * (growth() - 1.)).round())
}

/// Sets the font. Children that are texts take it over.
pub fn font(element: Div, ramp: TypeRamp, cx: &App) -> Div {
    let spec = TextSpec::ramp(active_theme(cx), ramp);
    let (size, line) = match ramp {
        TypeRamp::Caption => (12., 16.),
        TypeRamp::Subtitle => (20., 28.),
        TypeRamp::Title => (28., 36.),
        _ => (14., 20.),
    };
    let line = (line * text::scaled(size) / size).round();
    element.font(spec.font()).text_size(spec.size).line_height(px(line))
}

/// A text that a screen reader finds. The same text twice needs two parents
/// with names of their own.
pub fn say(text: impl Into<SharedString>) -> Text {
    let text = text.into();
    Text::new(ElementId::Name(text.clone()), text)
}

/// `Entries in Windows` in the middle of a sentence.
pub fn inside(name: &str) -> String {
    let mut letters = name.chars();
    letters.next().map(|first| first.to_lowercase().chain(letters).collect()).unwrap_or_default()
}

fn said(ramp: TypeRamp, text: impl Into<SharedString>, cx: &App) -> Div {
    font(div(), ramp, cx).child(say(text))
}

/// A text that a screen reader can jump to.
fn heading(element: Div, level: usize, text: SharedString) -> gpui::Stateful<Div> {
    element.id(ElementId::Name(format!("heading {text}").into())).role(gpui::Role::Heading).aria_level(level).aria_label(text.clone()).child(text)
}

pub fn title(text: impl Into<SharedString>, cx: &App) -> gpui::Stateful<Div> {
    heading(font(div(), TypeRamp::Title, cx), 1, text.into())
}

/// The title of a part of a page.
pub fn section(text: impl Into<SharedString>, cx: &App) -> gpui::Stateful<Div> {
    heading(font(div(), TypeRamp::BodyStrong, cx), 2, text.into())
}

pub fn subtitle(text: impl Into<SharedString>, cx: &App) -> Div {
    said(TypeRamp::Subtitle, text, cx)
}

pub fn strong(text: impl Into<SharedString>, cx: &App) -> Div {
    said(TypeRamp::BodyStrong, text, cx)
}

pub fn body(text: impl Into<SharedString>, cx: &App) -> Div {
    said(TypeRamp::Body, text, cx)
}

pub fn caption(text: impl Into<SharedString>, cx: &App) -> Div {
    said(TypeRamp::Caption, text, cx).quietly(cx)
}

/// Name and explanation below each other. The name stays on one line.
pub fn two_lines(name: impl Into<SharedString>, about: impl Into<SharedString>, cx: &App) -> Div {
    let about = about.into();
    div().flex_1().min_w_0().child(body(name, cx).truncate()).when(!about.is_empty(), |d| d.child(caption(about, cx)))
}

pub fn icon(glyph: Glyph, size: f32) -> FontIcon {
    FontIcon::new(glyph).font_size(size)
}

pub fn card(cx: &App) -> Div {
    div()
        .bg(color(keys::CARD_BACKGROUND_FILL_COLOR_DEFAULT_BRUSH, cx))
        .border_1()
        .border_color(color(keys::CARD_STROKE_COLOR_DEFAULT_BRUSH, cx))
        .rounded(px(4.))
}

pub fn divider(cx: &App) -> Div {
    div().h(px(1.)).w_full().flex_none().bg(color(keys::DIVIDER_STROKE_COLOR_DEFAULT_BRUSH, cx))
}

/// What a button shows: an icon before the words.
pub fn icon_and_text(glyph: Glyph, text: impl Into<SharedString>) -> AnyElement {
    div().flex().items_center().gap(px(8.)).child(icon(glyph, 16.)).child(text.into()).into_any_element()
}

/// A button of 32 by 32 with only an icon. Its name is told and shown.
pub fn icon_button(id: &'static str, glyph: Glyph, name: &'static str, on_click: impl Fn(&mut gpui::Window, &mut App) + 'static) -> ToolTipService {
    plain_icon_button(id, glyph, name).on_click(move |_, window, cx| on_click(window, cx)).tool_tip((id, 1usize), ToolTip::new(name))
}

pub fn plain_icon_button(id: impl Into<ElementId>, glyph: Glyph, name: impl Into<SharedString>) -> Button {
    Button::new(id)
        .subtle()
        .padding(Thickness::new(7., 7., 7., 7.))
        .accessibility_label(name)
        .content(icon(glyph, 16.).into_any_element())
}

/// These two signs are only in the icon font of Windows 11.
pub fn warning() -> Glyph {
    if gpui_winui::text::has_fluent_icons() { glyphs::WARNING_SOLID } else { glyphs::WARNING }
}

pub fn safe() -> Glyph {
    if gpui_winui::text::has_fluent_icons() { glyphs::SHIELD_TASK } else { glyphs::SHIELD }
}

/// A switch without words. WinUI keeps room for them, which leaves a hole at the
/// end of a card.
pub fn switch(id: impl Into<ElementId>) -> ToggleSwitch {
    ToggleSwitch::new(id).min_w(px(0.))
}

/// The picture of an app.
#[derive(Clone)]
pub enum Logo {
    Picture(Arc<RenderImage>),
    /// Made-up apps have no picture. From one colour to another, and a sign on it.
    #[cfg_attr(not(feature = "show"), expect(dead_code))]
    Drawn { from: u32, to: u32, glyph: Glyph },
}

pub fn logo(picture: Option<&Logo>, size: f32, cx: &App) -> AnyElement {
    let base = div().size(px(size)).flex_none().rounded(px(size / 6.)).flex().items_center().justify_center().overflow_hidden();
    match picture {
        Some(Logo::Picture(image)) => gpui::img(image.clone()).size(px(size)).flex_none().into_any_element(),
        Some(Logo::Drawn { from, to, glyph }) => base
            .bg(linear_gradient(180., linear_color_stop(rgb(*from), 0.), linear_color_stop(rgb(*to), 1.)))
            .text_color(gpui::white())
            .child(icon(*glyph, size * 0.55))
            .into_any_element(),
        None => base.quietly(cx).child(icon(glyphs::APP_ICON_DEFAULT, size * 0.75)).into_any_element(),
    }
}

/// How something ended, or how a group is judged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mood {
    Good,
    Careful,
    Bad,
    Plain,
}

impl Logo {
    fn from_png(bytes: &[u8]) -> Option<image::RgbaImage> {
        let mut points = image::load_from_memory_with_format(bytes, image::ImageFormat::Png).ok()?.into_rgba8();
        // The window wants blue first.
        points.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
        Some(points)
    }

    /// Makes it ready to be drawn. This takes time, so it is not done in the window's
    /// own thread.
    pub fn from_picture(picture: engine::picture::Picture) -> Option<Logo> {
        use engine::picture::Picture;
        let points = match picture {
            Picture::Points { width, height, data } => image::RgbaImage::from_raw(width, height, data)?,
            Picture::File(file) => Self::from_png(&std::fs::read(file).ok()?)?,
            Picture::Png(bytes) => Self::from_png(&bytes)?,
        };
        Some(Logo::Picture(Arc::new(RenderImage::new(vec![image::Frame::new(points)]))))
    }
}

impl Mood {
    pub fn glyph(self) -> Glyph {
        match self {
            Mood::Good => glyphs::COMPLETED_SOLID,
            Mood::Careful => warning(),
            Mood::Bad => glyphs::STATUS_ERROR_FULL,
            Mood::Plain => glyphs::INFO,
        }
    }
}

/// The middle of a page that has only one thing to say.
pub fn message(sign: AnyElement, head: impl Into<SharedString>, text: impl Into<SharedString>, buttons: Vec<AnyElement>, cx: &App) -> Div {
    let text = text.into();
    div()
        .w(px(398.))
        .max_w_full()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(12.))
        .child(div().mb(px(4.)).child(sign))
        .child(subtitle(head, cx).text_center())
        .when(!text.is_empty(), |d| d.child(body(text, cx).quietly(cx).text_center()))
        .when(!buttons.is_empty(), |d| d.child(div().mt(px(18.)).flex().flex_wrap().justify_center().gap(px(8.)).children(buttons)))
}

/// Puts something in the middle of all the space that is left.
pub fn centred(content: impl IntoElement) -> Div {
    div().flex_1().min_h_0().w_full().flex().flex_col().items_center().justify_center().child(content)
}

pub fn semibold(element: Div) -> Div {
    element.font_weight(FontWeight::SEMIBOLD)
}
