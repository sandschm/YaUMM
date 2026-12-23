//! Fonts, colours and spacing.

use std::fs;
use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Stroke,
    SystemTheme, TextStyle, Theme, ThemePreference, ViewportCommand, vec2,
};
use yaumm_core::settings;

const SYSTEM_FONT: &str = "/System/Library/Fonts/SFNS.ttf";
const SYSTEM_FONT_NAME: &str = "system";

/// Applies to the window as well as to its title bar.
pub fn set_theme(context: &egui::Context, theme: settings::Theme) {
    let (theme, title_bar) = match theme {
        settings::Theme::System => (ThemePreference::System, SystemTheme::SystemDefault),
        settings::Theme::Light => (ThemePreference::Light, SystemTheme::Light),
        settings::Theme::Dark => (ThemePreference::Dark, SystemTheme::Dark),
    };
    context.set_theme(theme);
    context.send_viewport_cmd(ViewportCommand::SetTheme(title_bar));
}

pub fn apply(context: &egui::Context) {
    // Without the system font the built-in one is used.
    if let Ok(data) = fs::read(SYSTEM_FONT) {
        let mut fonts = FontDefinitions::default();
        fonts.font_data.insert(
            SYSTEM_FONT_NAME.to_owned(),
            Arc::new(FontData::from_owned(data)),
        );
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, SYSTEM_FONT_NAME.to_owned());
        context.set_fonts(fonts);
    }
    for theme in [Theme::Light, Theme::Dark] {
        context.style_mut_of(theme, |style| {
            for (text_style, size) in [
                (TextStyle::Small, 11.5),
                (TextStyle::Body, 13.5),
                (TextStyle::Button, 13.5),
                (TextStyle::Heading, 20.0),
            ] {
                style
                    .text_styles
                    .insert(text_style, FontId::proportional(size));
            }
            style.spacing.item_spacing = vec2(8.0, 6.0);
            style.spacing.button_padding = vec2(12.0, 5.0);
            style.spacing.window_margin = Margin::same(20);
            let visuals = &mut style.visuals;
            visuals.selection.bg_fill = accent(theme);
            visuals.selection.stroke.color = Color32::WHITE;
            visuals.widgets.noninteractive.fg_stroke.color = text(theme);
            // Makes empty checkboxes visible.
            visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, outline(theme));
            for widget in [
                &mut visuals.widgets.inactive,
                &mut visuals.widgets.hovered,
                &mut visuals.widgets.active,
                &mut visuals.widgets.open,
                &mut visuals.widgets.noninteractive,
            ] {
                widget.corner_radius = CornerRadius::same(6);
            }
        });
    }
}

fn text(theme: Theme) -> Color32 {
    match theme {
        Theme::Light => Color32::from_gray(35),
        Theme::Dark => Color32::from_gray(215),
    }
}

fn outline(theme: Theme) -> Color32 {
    match theme {
        Theme::Light => Color32::from_gray(165),
        Theme::Dark => Color32::from_gray(105),
    }
}

pub fn accent(theme: Theme) -> Color32 {
    match theme {
        Theme::Light => Color32::from_rgb(0, 98, 204),
        Theme::Dark => Color32::from_rgb(10, 110, 230),
    }
}

pub fn success(theme: Theme) -> Color32 {
    match theme {
        Theme::Light => Color32::from_rgb(20, 120, 50),
        Theme::Dark => Color32::from_rgb(90, 200, 120),
    }
}

pub fn warning(theme: Theme) -> Color32 {
    match theme {
        Theme::Light => Color32::from_rgb(155, 85, 0),
        Theme::Dark => Color32::from_rgb(240, 175, 80),
    }
}

pub fn error(theme: Theme) -> Color32 {
    match theme {
        Theme::Light => Color32::from_rgb(185, 30, 30),
        Theme::Dark => Color32::from_rgb(255, 120, 110),
    }
}
