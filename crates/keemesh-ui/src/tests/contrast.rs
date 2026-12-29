//! Every text can be read on every surface it is used on (UI-43).

use slint::{Color, ComponentHandle};

use super::bench::Bench;
use crate::generated::{Preferences, Theme, ThemeChoice};

/// The brightness of a colour as the eye sees it (WCAG 2.2, relative
/// luminance).
fn luminance(color: Color) -> f64 {
    let linear = |value: u8| {
        let value = f64::from(value) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(color.red()) + 0.7152 * linear(color.green()) + 0.0722 * linear(color.blue())
}

/// From 1 for the same colour to 21 for black on white.
fn contrast(text: Color, surface: Color) -> f64 {
    let (one, other) = (luminance(text), luminance(surface));
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}

#[test]
fn black_on_white_has_the_highest_contrast() {
    let (black, white) = (
        Color::from_rgb_u8(0, 0, 0),
        Color::from_rgb_u8(255, 255, 255),
    );
    assert!((contrast(black, white) - 21.0).abs() < 1e-9);
    assert!((contrast(white, white) - 1.0).abs() < 1e-9);
}

/// How far two colours are from each other, over all three channels.
fn distance(one: Color, other: Color) -> u32 {
    let channels = |color: Color| [color.red(), color.green(), color.blue()];
    let pairs = channels(one).into_iter().zip(channels(other));
    pairs
        .map(|(one, other)| u32::from(one.abs_diff(other)))
        .sum()
}

/// A stripe is hardly to be seen, and nobody takes it for a row that is
/// selected or below the mouse.
#[test]
fn a_stripe_is_much_fainter_than_a_row_in_use() {
    let bench = Bench::new();
    let theme = bench.window.global::<Theme>();
    for choice in [ThemeChoice::Light, ThemeChoice::Dark] {
        bench
            .window
            .global::<Preferences>()
            .invoke_set_theme(choice);
        bench.redraw();
        for (ground, stripe) in [
            (theme.get_surface(), theme.get_surface_stripe()),
            (theme.get_background(), theme.get_background_stripe()),
        ] {
            let faint = distance(ground, stripe);
            assert!((1..=30).contains(&faint), "{choice:?}: {faint}");
            for strong in [
                theme.get_hover(),
                theme.get_pressed(),
                theme.get_accent_surface(),
            ] {
                let strong = distance(ground, strong);
                assert!(strong >= 2 * faint, "{choice:?}: {strong}, {faint}");
            }
        }
    }
}

#[test]
fn text_contrast() {
    let bench = Bench::new();
    let theme = bench.window.global::<Theme>();
    for choice in [ThemeChoice::Light, ThemeChoice::Dark] {
        bench
            .window
            .global::<Preferences>()
            .invoke_set_theme(choice);
        bench.redraw();
        assert_eq!(theme.get_dark(), choice == ThemeChoice::Dark);
        let plain = [
            ("background", theme.get_background()),
            ("surface", theme.get_surface()),
            ("hover", theme.get_hover()),
            ("pressed", theme.get_pressed()),
        ];
        let coloured = [
            ("surface-stripe", theme.get_surface_stripe()),
            ("background-stripe", theme.get_background_stripe()),
        ];
        let mut pairs = Vec::new();
        for surface in plain.into_iter().chain(coloured) {
            pairs.push(("text", theme.get_text(), surface));
            pairs.push(("text-muted", theme.get_text_muted(), surface));
            pairs.push(("group", theme.get_group(), surface));
        }
        let band = ("band", theme.get_band());
        pairs.push(("on-band", theme.get_on_band(), band));
        pairs.push(("band-muted", theme.get_band_muted(), band));
        let accent = ("accent-surface", theme.get_accent_surface());
        for surface in [plain[0], plain[1], plain[2], accent] {
            pairs.push(("accent", theme.get_accent(), surface));
        }
        for surface in plain.into_iter().take(3) {
            pairs.push(("warning", theme.get_warning(), surface));
            pairs.push(("error", theme.get_error(), surface));
        }
        let selection = ("text-selection", theme.get_text_selection());
        for surface in [
            accent,
            selection,
            ("warning-surface", theme.get_warning_surface()),
            ("error-surface", theme.get_error_surface()),
        ] {
            pairs.push(("text", theme.get_text(), surface));
        }
        pairs.push(("text-muted", theme.get_text_muted(), accent));
        pairs.push(("group", theme.get_group(), accent));
        for surface in [
            ("accent", theme.get_accent()),
            ("accent-hover", theme.get_accent_hover()),
        ] {
            pairs.push(("on-accent", theme.get_on_accent(), surface));
        }
        for surface in [
            ("error", theme.get_error()),
            ("error-hover", theme.get_error_hover()),
        ] {
            pairs.push(("on-error", theme.get_on_error(), surface));
        }
        for (name, text, (surface_name, surface)) in pairs {
            let contrast = contrast(text, surface);
            assert!(
                contrast >= 4.5,
                "{name} on {surface_name}, {choice:?}: {contrast:.2}"
            );
        }
    }
}
