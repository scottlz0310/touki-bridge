//! 見た目の共通設定。色と文字の大きさはここだけで決める。

use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame, Margin,
    RichText, Stroke, TextStyle, Theme, Visuals,
};

pub const PAPER: Color32 = Color32::from_rgb(0xf4, 0xf5, 0xf2);
pub const SURFACE: Color32 = Color32::WHITE;
pub const INK: Color32 = Color32::from_rgb(0x1d, 0x2b, 0x2a);
pub const MUTED: Color32 = Color32::from_rgb(0x5b, 0x6a, 0x68);
pub const LINE: Color32 = Color32::from_rgb(0xd5, 0xdb, 0xd7);
pub const ACCENT: Color32 = Color32::from_rgb(0x1c, 0x66, 0x5a);
pub const ACCENT_SOFT: Color32 = Color32::from_rgb(0xe0, 0xee, 0xe9);
pub const ALERT: Color32 = Color32::from_rgb(0xa3, 0x3b, 0x20);
pub const ALERT_SOFT: Color32 = Color32::from_rgb(0xfb, 0xec, 0xe5);

/// 本文と太字のファイル名、およびファイル内の書体番号（1 はプロポーショナル）。
const FONT_CANDIDATES: [(&str, &str, u32); 3] = [
    ("BIZ-UDGothicR.ttc", "BIZ-UDGothicB.ttc", 1),
    ("YuGothM.ttc", "YuGothB.ttc", 1),
    ("meiryo.ttc", "meiryob.ttc", 0),
];
static JAPANESE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
const BOLD: &str = "bold";
const BODY_SIZE: f32 = 15.0;
const MUTED_SIZE: f32 = 13.5;
const LINE_HEIGHT: f32 = 1.5;

pub fn apply(ctx: &egui::Context) {
    if let Some(fonts) = japanese_fonts() {
        ctx.set_fonts(fonts);
        JAPANESE.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    ctx.set_theme(Theme::Light);
    let mut visuals = Visuals::light();
    visuals.panel_fill = PAPER;
    visuals.window_fill = SURFACE;
    visuals.extreme_bg_color = SURFACE;
    visuals.override_text_color = None;
    visuals.selection.bg_fill = ACCENT_SOFT;
    visuals.selection.stroke = Stroke::new(1.0, ACCENT);
    let radius = CornerRadius::same(6);
    let widgets = &mut visuals.widgets;
    for state in [
        &mut widgets.noninteractive,
        &mut widgets.inactive,
        &mut widgets.hovered,
        &mut widgets.active,
        &mut widgets.open,
    ] {
        state.corner_radius = radius;
        state.fg_stroke = Stroke::new(1.0, INK);
        state.expansion = 0.0;
    }
    widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    widgets.inactive.bg_stroke = Stroke::new(1.0, LINE);
    widgets.inactive.weak_bg_fill = SURFACE;
    widgets.inactive.bg_fill = SURFACE;
    widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT);
    widgets.hovered.weak_bg_fill = ACCENT_SOFT;
    widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
    widgets.active.weak_bg_fill = ACCENT_SOFT;
    ctx.set_visuals(visuals);
    ctx.all_styles_mut(|style| {
        for (text_style, size) in [
            (TextStyle::Heading, 20.0),
            (TextStyle::Body, BODY_SIZE),
            (TextStyle::Button, BODY_SIZE),
            (TextStyle::Monospace, 13.5),
            (TextStyle::Small, 13.0),
        ] {
            style
                .text_styles
                .insert(text_style, FontId::new(size, FontFamily::Proportional));
        }
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 7.0);
        style.spacing.interact_size.y = 34.0;
    });
}

/// 書体を読めなかった環境では登録されていないため、本文の書体で代用する。
fn bold_family() -> FontFamily {
    if japanese_available() {
        FontFamily::Name(BOLD.into())
    } else {
        FontFamily::Proportional
    }
}

fn japanese_available() -> bool {
    JAPANESE.load(std::sync::atomic::Ordering::Relaxed)
}

fn japanese_fonts() -> Option<FontDefinitions> {
    let windows = std::env::var_os("WINDIR").map(std::path::PathBuf::from)?;
    let read = |name: &str| std::fs::read(windows.join("Fonts").join(name)).ok();
    let (regular, bold, index) = FONT_CANDIDATES
        .iter()
        .find_map(|(regular, bold, index)| Some((read(regular)?, read(bold)?, *index)))?;
    let mut fonts = FontDefinitions::default();
    for (name, bytes) in [("japanese", regular), (BOLD, bold)] {
        let mut data = FontData::from_owned(bytes);
        data.index = index;
        fonts.font_data.insert(name.to_owned(), Arc::new(data));
    }
    fonts.families.insert(
        FontFamily::Name(BOLD.into()),
        vec![BOLD.to_owned(), "japanese".to_owned()],
    );
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        fonts
            .families
            .entry(family)
            .or_default()
            .insert(0, "japanese".to_owned());
    }
    Some(fonts)
}

pub fn bold(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text)
        .font(FontId::new(size, bold_family()))
        .line_height(Some(size * LINE_HEIGHT))
        .color(INK)
}

pub fn heading(text: &str) -> RichText {
    bold(text, 17.0)
}

/// 折り返す文章。日本語が詰まって見えないよう行間を広げる。
pub fn body(text: impl Into<String>) -> RichText {
    RichText::new(text)
        .size(BODY_SIZE)
        .line_height(Some(BODY_SIZE * LINE_HEIGHT))
        .color(INK)
}

pub fn muted(text: impl Into<String>) -> RichText {
    RichText::new(text)
        .size(MUTED_SIZE)
        .line_height(Some(MUTED_SIZE * LINE_HEIGHT))
        .color(MUTED)
}

pub fn card(fill: Color32) -> Frame {
    Frame::new()
        .fill(fill)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(14, 11))
}

pub fn outlined_card() -> Frame {
    card(SURFACE).stroke(Stroke::new(1.0, LINE))
}

/// その画面で一番大事な操作だけに使う。
pub fn primary_button(text: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.to_owned()).color(Color32::WHITE))
        .fill(ACCENT)
        .stroke(Stroke::new(1.0, ACCENT))
}
