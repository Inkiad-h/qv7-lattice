//! About: what OCD is, who makes it, and what it did so far.
use crate::badge::{badge, tint};
use crate::look::{self, Quiet as _, body, caption, card, divider, icon, icon_and_text, two_lines};
use crate::shell::{Shell, Width};
use crate::state::Fate;
use engine::words;
use gpui::{AnyElement, App, Context, Div, IntoElement, Window, div, prelude::*, px};
use gpui_winui::icons::{Glyph, glyphs};
use gpui_winui::text::TypeRamp;
use gpui_winui::theme::{CornerRadius, Thickness, keys};
use gpui_winui::{Button, HyperlinkButton};

const MAKER: &str = "https://inkiadh.studio/";
const STUDIO: &str = "https://indiscreet.studio/";
const DONATE: &str = "https://buymeacoffee.com/inkiadh";

fn link(name: &'static str, to: &'static str) -> HyperlinkButton {
    HyperlinkButton::new(name).content(name).padding(Thickness::new(4., 0., 4., 0.)).navigate_uri(to)
}

/// A row that opens a page in the browser.
fn outside(name: String, glyph: Glyph, about: &'static str, to: String, cx: &App) -> AnyElement {
    let inside = div().w_full().min_h(px(68.)).px(px(16.)).py(px(8.)).flex().items_center().gap(px(20.));
    let inside = inside.child(icon(glyph, 20.)).child(two_lines(name.clone(), about, cx).text_left()).child(icon(glyphs::OPEN_IN_NEW_WINDOW, 16.));
    Button::new(gpui::SharedString::from(name.clone()))
        .subtle()
        .stretch(true)
        .padding(Thickness::new(0., 0., 0., 0.))
        .corner_radius(CornerRadius::uniform(3.))
        .accessibility_label(name)
        .content(inside.into_any_element())
        .on_click(move |_, _, cx| cx.open_url(&to))
        .into_any_element()
}

fn part(name: &'static str, content: Div, cx: &App) -> Div {
    div().flex().flex_col().gap(px(8.)).child(look::section(name, cx)).child(content)
}

impl Shell {
    pub fn about_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let is_narrow = Self::width(window) == Width::Narrow;
        let version = engine::VERSION.trim_start_matches(engine::NAME).trim();

        let makers = div()
            .flex()
            .flex_wrap()
            .items_center()
            .child(body("Developed by", cx).quietly(cx))
            .child(link("Inkiad Haider", MAKER))
            .child(body("from", cx).quietly(cx))
            .child(link("Indiscreet.studio", STUDIO));
        let words = div()
            .flex_1()
            .min_w_0()
            .child(look::font(div(), TypeRamp::Title, cx).child(look::say(engine::NAME)))
            .child(body("Uninstall apps. Leave nothing behind.", cx).quietly(cx))
            .child(makers)
            .child(caption(format!("Version {version}"), cx).mt(px(2.)));
        let top = div().p(px(16.)).flex().items_center().gap(px(16.)).child(badge(64.)).child(words);

        let star = Button::new("star").content(icon_and_text(glyphs::FAVORITE_STAR, "Star on GitHub")).accessibility_label("Star on GitHub");
        let donate = Button::new("donate").accent().content(icon_and_text(glyphs::HEART, "Donate")).accessibility_label("Donate");
        let buttons = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .gap(px(8.))
            .child(star.on_click(|_, _, cx| cx.open_url(engine::SOURCE_CODE)))
            .child(donate.on_click(|_, _, cx| cx.open_url(DONATE)));
        let give = div().flex().flex_1().min_w_0().items_center().gap(px(20.)).child(icon(glyphs::HEART, 20.)).child(two_lines(
            "Free and open source",
            "A small donation helps keep it maintained and free for everyone.",
            cx,
        ));
        let band = div().min_h(px(68.)).px(px(16.)).py(px(12.)).flex().gap(px(if is_narrow { 12. } else { 20. })).rounded_b(px(3.));
        let band = if is_narrow { band.flex_col().child(give).child(buttons.pl(px(40.))) } else { band.items_center().child(give).child(buttons) };
        let band = band.when_some(tint(cx), |d, tint| d.bg(tint));
        let who = card(cx).flex().flex_col().child(top).child(divider(cx)).child(band);

        let rows = [
            outside(format!("What's new in {version}"), glyphs::DOWNLOAD, "And in earlier versions.", format!("{}/releases", engine::SOURCE_CODE), cx),
            outside("Report a problem".into(), glyphs::BUG, "Tell us what went wrong.", format!("{}/issues/new", engine::SOURCE_CODE), cx),
            outside("Source code".into(), glyphs::CODE, "MIT License: read it, change it and share it.", engine::SOURCE_CODE.into(), cx),
        ];
        let mut github = card(cx).flex().flex_col();
        for (i, row) in rows.into_iter().enumerate() {
            github = github.when(i > 0, |d| d.child(divider(cx))).child(row);
        }

        let content = div()
            .flex()
            .flex_col()
            .gap(px(24.))
            .child(who)
            .child(part("On GitHub", github, cx))
            .child(part("In your history", self.numbers(is_narrow, cx), cx))
            .child(caption("OCD sends nothing about you or your PC.", cx));
        let head = self.head("About", window, cx);
        let content = self.scrolling("about", content, window);
        div().size_full().flex().flex_col().child(head).child(content).into_any_element()
    }

    /// What the history adds up to. What was brought back does not count as removed.
    fn numbers(&self, is_narrow: bool, cx: &App) -> Div {
        let (back, gone): (Vec<_>, Vec<_>) = self.history.iter().partition(|e| matches!(e.fate, Fate::BroughtBack(_)));
        let apps = gone.iter().filter(|e| !e.is_reset && !e.is_restore).count();
        let items: usize = gone.iter().filter(|e| !e.is_reset && !e.is_restore).map(|e| e.items).sum();
        let bytes: u64 = gone.iter().map(|e| e.bytes).sum();
        let bytes = if bytes == 0 { "0 MB".into() } else { words::size(bytes) };
        let cells = [
            (apps.to_string(), if apps == 1 { "app cleaned up" } else { "apps cleaned up" }),
            (items.to_string(), if items == 1 { "leftover removed" } else { "leftovers removed" }),
            (bytes, "removed in total"),
            (back.len().to_string(), "brought back"),
        ];
        let line = look::color(keys::DIVIDER_STROKE_COLOR_DEFAULT_BRUSH, cx);
        let cell = |i: usize, (value, name): &(String, &'static str)| {
            let cell = div().id(*name).role(gpui::Role::Label).aria_label(format!("{value} {name}")).flex_1().min_w_0().p(px(16.));
            let value = look::font(div(), TypeRamp::Subtitle, cx).child(value.clone());
            let name = look::font(div(), TypeRamp::Caption, cx).quietly(cx).mt(px(4.)).child(*name);
            cell.when(i > 0, |d| d.border_l_1().border_color(line)).child(value).child(name).into_any_element()
        };
        let mut all = card(cx).flex().flex_col();
        for (at, row) in cells.chunks(if is_narrow { 2 } else { 4 }).enumerate() {
            all = all.when(at > 0, |d| d.child(divider(cx))).child(div().flex().children(row.iter().enumerate().map(|(i, c)| cell(i, c))));
        }
        all
    }
}
