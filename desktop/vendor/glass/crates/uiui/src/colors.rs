//! Colours that differ between the light and the dark appearance, and those the system names.
//! The values are UiUi's (`Source/Colors/Internal`, MIT, Copyright (c) 2026 ktiays).

use crate::glass::Appearance;
use uiui_render::color::Color;

/// One colour for each appearance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DynamicColor {
    pub light: Color,
    pub dark: Color,
}

impl From<Color> for DynamicColor {
    fn from(color: Color) -> Self {
        Self { light: color, dark: color }
    }
}

macro_rules! system_colors {
    ($($(#[$about:meta])* $name:ident: $light:expr, $dark:expr;)*) => {
        impl DynamicColor {
            $($(#[$about])* pub const $name: Self = Self { light: $light, dark: $dark };)*
        }
    };
}

system_colors! {
    RED: Color::hex(0xff383c), Color::hex(0xff4245);
    ORANGE: Color::hex(0xff8d28), Color::hex(0xff9230);
    YELLOW: Color::hex(0xffcc00), Color::hex(0xffd600);
    GREEN: Color::hex(0x34c759), Color::hex(0x30d158);
    MINT: Color::hex(0x00c8b3), Color::hex(0x00dac3);
    TEAL: Color::hex(0x00c3d0), Color::hex(0x00d2e0);
    CYAN: Color::hex(0x00c0e8), Color::hex(0x3cd3fe);
    BLUE: Color::hex(0x0088ff), Color::hex(0x0091ff);
    INDIGO: Color::hex(0x6155f5), Color::hex(0x6d7cff);
    PURPLE: Color::hex(0xcb30e0), Color::hex(0xdb34f2);
    PINK: Color::hex(0xff2d55), Color::hex(0xff375f);
    BROWN: Color::hex(0xac7f5e), Color::hex(0xb78a66);
    GRAY: Color::hex(0x8e8e93), Color::hex(0x8e8e93);
    GRAY_2: Color::hex(0xaeaeb2), Color::hex(0x636366);
    GRAY_3: Color::hex(0xc7c7cc), Color::hex(0x48484a);
    GRAY_4: Color::hex(0xd1d1d6), Color::hex(0x3a3a3c);
    GRAY_5: Color::hex(0xe5e5ea), Color::hex(0x2c2c2e);
    GRAY_6: Color::hex(0xf2f2f7), Color::hex(0x1c1c1e);
    LABEL: Color::hex(0x000000), Color::hex(0xffffff);
    SECONDARY_LABEL: Color::hex(0x3c3c43).with_alpha(0.6), Color::hex(0xebebf5).with_alpha(0.6);
    TERTIARY_LABEL: Color::hex(0x3c3c43).with_alpha(0.2980392156862745), Color::hex(0xebebf5).with_alpha(0.2980392156862745);
    QUATERNARY_LABEL: Color::hex(0x3c3c43).with_alpha(0.17647058823529413), Color::hex(0xebebf5).with_alpha(0.1568627450980392);
    LINK: Color::hex(0x007aff), Color::hex(0x0984ff);
    PLACEHOLDER_TEXT: Color::hex(0x3c3c43).with_alpha(0.2980392156862745), Color::hex(0xebebf5).with_alpha(0.2980392156862745);
    SEPARATOR: Color::hex(0x3c3c43).with_alpha(0.12), Color::hex(0x545458).with_alpha(0.5);
    OPAQUE_SEPARATOR: Color::hex(0xe7e7e8), Color::hex(0x2a2a2c);
    SYSTEM_BACKGROUND: Color::hex(0xffffff), Color::hex(0x000000);
    /// Of what lies above a page, such as a sheet.
    ELEVATED_SYSTEM_BACKGROUND: Color::hex(0xffffff), Color::hex(0x1c1c1e);
    SECONDARY_SYSTEM_BACKGROUND: Color::hex(0xf2f2f7), Color::hex(0x1c1c1e);
    TERTIARY_SYSTEM_BACKGROUND: Color::hex(0xffffff), Color::hex(0x2c2c2e);
    SYSTEM_GROUPED_BACKGROUND: Color::hex(0xf2f2f7), Color::hex(0x000000);
    SECONDARY_SYSTEM_GROUPED_BACKGROUND: Color::hex(0xffffff), Color::hex(0x1c1c1e);
    TERTIARY_SYSTEM_GROUPED_BACKGROUND: Color::hex(0xf2f2f7), Color::hex(0x2c2c2e);
    SYSTEM_FILL: Color::hex(0x787880).with_alpha(0.2), Color::hex(0x787880).with_alpha(0.36);
    SECONDARY_SYSTEM_FILL: Color::hex(0x787880).with_alpha(0.16), Color::hex(0x787880).with_alpha(0.32);
    TERTIARY_SYSTEM_FILL: Color::hex(0x767680).with_alpha(0.12), Color::hex(0x767680).with_alpha(0.24);
    QUATERNARY_SYSTEM_FILL: Color::hex(0x747480).with_alpha(0.08), Color::hex(0x767680).with_alpha(0.18);
    CLEAR: Color::CLEAR, Color::CLEAR;
    WHITE: Color::WHITE, Color::WHITE;
    BLACK: Color::BLACK, Color::BLACK;
    CONTROL_FOREGROUND: Color::WHITE, Color::hex(0xebebf5).with_alpha(0.3);
}

impl DynamicColor {
    pub fn hsla(self, appearance: Appearance) -> gpui::Hsla {
        let c = self.resolve(appearance);
        gpui::Rgba { r: c.red, g: c.green, b: c.blue, a: c.alpha }.into()
    }

    pub fn resolve(self, appearance: Appearance) -> Color {
        match appearance {
            Appearance::Light => self.light,
            Appearance::Dark if crate::is_deep() => deepened(self.dark),
            Appearance::Dark => self.dark,
        }
    }

    /// Changes both colours with one function, which is told which of them it gets.
    pub fn map(self, change: impl Fn(Color, Appearance) -> Color) -> Self {
        Self { light: change(self.light, Appearance::Light), dark: change(self.dark, Appearance::Dark) }
    }

    pub const fn with_alpha(self, alpha: f32) -> Self {
        Self { light: self.light.with_alpha(alpha), dark: self.dark.with_alpha(alpha) }
    }

    /// What a control of this colour shows while it is disabled: its brightness as a faint gray.
    pub fn disabled(self) -> Self {
        self.map(|color, appearance| {
            let white = gray_level(color);
            match appearance {
                Appearance::Light => Color::white(white.min(0.6), 0.45 * color.alpha),
                Appearance::Dark => Color::white(white, 0.35 * color.alpha),
            }
        })
    }
}

/// A gray to lie on is half as bright, and one that lets something through covers less of it. Words are brighter
/// than those, and stay.
fn deepened(color: Color) -> Color {
    const GROUND: f32 = 0.33;
    const FILL: f32 = 0.51;
    let parts = [color.red, color.green, color.blue];
    let (least, most) =
        parts.into_iter().fold((1.0_f32, 0.0_f32), |(least, most), part| (least.min(part), most.max(part)));
    if most - least > 0.05 {
        color
    } else if most <= GROUND {
        Color { red: color.red / 2.0, green: color.green / 2.0, blue: color.blue / 2.0, ..color }
    } else if most <= FILL && color.alpha < 1.0 {
        color.with_alpha(color.alpha * 0.6)
    } else {
        color
    }
}

/// The gray as bright as `color`: its luminance under D50 light, encoded as sRGB.
fn gray_level(color: Color) -> f32 {
    let linear = |value: f32| {
        let value = f64::from(value);
        if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
    };
    let luminance = 0.2225045 * linear(color.red) + 0.7168786 * linear(color.green) + 0.0606169 * linear(color.blue);
    let gray = if luminance <= 0.0031308 { luminance * 12.92 } else { 1.055 * luminance.powf(1.0 / 2.4) - 0.055 };
    gray as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deep_grays_are_darker_and_all_else_stays() {
        let of = |color: DynamicColor| [Appearance::Light, Appearance::Dark].map(|look| color.resolve(look));
        let grounds = [DynamicColor::ELEVATED_SYSTEM_BACKGROUND, DynamicColor::TERTIARY_SYSTEM_BACKGROUND];
        let fills = [DynamicColor::SYSTEM_FILL, DynamicColor::QUATERNARY_SYSTEM_FILL];
        let others = [
            DynamicColor::SYSTEM_BACKGROUND,
            DynamicColor::LABEL,
            DynamicColor::SECONDARY_LABEL,
            DynamicColor::QUATERNARY_LABEL,
            DynamicColor::GRAY,
            DynamicColor::BLUE,
        ];
        let before = (grounds.map(of), others.map(of), fills.map(of));
        crate::set_deep(true);
        let after = (grounds.map(of), others.map(of), fills.map(of));
        crate::set_deep(false);
        assert_eq!(before.1, after.1);
        for ([light, dark], [light_after, dark_after]) in before.0.into_iter().zip(after.0) {
            assert_eq!(light, light_after);
            assert!(dark_after.red < dark.red && dark_after.red > 0.0);
        }
        for ([light, dark], [light_after, dark_after]) in before.2.into_iter().zip(after.2) {
            assert_eq!(light, light_after);
            assert!(dark_after.alpha < dark.alpha && dark_after.alpha > 0.0);
        }
    }

    #[test]
    fn a_disabled_colour_keeps_its_brightness_in_gray() {
        let disabled = DynamicColor::WHITE.with_alpha(0.5).disabled();
        assert!((disabled.light.red - 0.6).abs() < 1e-6 && (disabled.light.alpha - 0.225).abs() < 1e-6);
        assert!((disabled.dark.red - 1.0).abs() < 1e-4 && (disabled.dark.alpha - 0.175).abs() < 1e-6);
    }
}
