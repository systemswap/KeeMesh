//! Every text can be read on every surface it is used on (UI-43).

use std::collections::BTreeSet;

use keemesh_service::config::Settings;
use slint::{Color, ComponentHandle, Model};

use super::bench::Bench;
use crate::generated::{Preferences, Schemes, Theme, ThemeChoice};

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
/// Chooses every colour scheme, light and dark, and names it.
fn every_look(bench: &Bench) -> impl Iterator<Item = (String, ThemeChoice)> {
    let schemes = bench.window.global::<Schemes>().get_all();
    let count = i32::try_from(schemes.row_count()).unwrap();
    let choices = [ThemeChoice::Light, ThemeChoice::Dark];
    let all = (0..count).flat_map(move |index| choices.map(|choice| (index, choice)));
    all.map(move |(index, choice)| {
        let preferences = bench.window.global::<Preferences>();
        preferences.invoke_set_colour_scheme(index);
        preferences.invoke_set_theme(choice);
        let theme = bench.window.global::<Theme>();
        assert_eq!(theme.get_colour_scheme(), index);
        let scheme = schemes.row_data(usize::try_from(index).unwrap()).unwrap();
        (scheme.key.into(), choice)
    })
}

/// The key stands in the settings of the user.
#[test]
fn the_colour_schemes_can_be_told_apart() {
    let bench = Bench::new();
    let schemes: Vec<_> = bench.window.global::<Schemes>().get_all().iter().collect();
    let default = Settings::default().colour_scheme;
    assert!(schemes.iter().any(|scheme| scheme.key == default));
    let keys: BTreeSet<_> = schemes.iter().map(|scheme| scheme.key.as_str()).collect();
    let names: BTreeSet<_> = schemes.iter().map(|scheme| scheme.name.as_str()).collect();
    assert_eq!((keys.len(), names.len()), (schemes.len(), schemes.len()));
    let is_plain = |key: &&str| key.chars().all(|it| it.is_ascii_lowercase() || it == '-');
    assert!(keys.iter().all(is_plain), "{keys:?}");
}

#[test]
fn a_stripe_is_much_fainter_than_a_row_in_use() {
    let bench = Bench::new();
    let theme = bench.window.global::<Theme>();
    for (scheme, choice) in every_look(&bench) {
        bench.redraw();
        for (ground, stripe) in [
            (theme.get_surface(), theme.get_surface_stripe()),
            (theme.get_background(), theme.get_background_stripe()),
        ] {
            let faint = distance(ground, stripe);
            assert!((1..=30).contains(&faint), "{scheme}, {choice:?}: {faint}");
            for strong in [
                theme.get_hover(),
                theme.get_pressed(),
                theme.get_accent_surface(),
            ] {
                let strong = distance(ground, strong);
                assert!(
                    strong >= 2 * faint,
                    "{scheme}, {choice:?}: {strong}, {faint}"
                );
            }
        }
    }
}

#[test]
fn text_contrast() {
    let bench = Bench::new();
    let theme = bench.window.global::<Theme>();
    for (scheme, choice) in every_look(&bench) {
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
                "{name} on {surface_name}, {scheme}, {choice:?}: {contrast:.2}"
            );
        }
    }
}
