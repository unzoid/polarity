//! What text and symbols on glass are drawn with, from UiUi's `Color::resolvedMaterial` and
//! `GlassMaterialProvider` (MIT, Copyright (c) 2026 ktiays).

use crate::colors::DynamicColor;
use crate::glass::Appearance;
use uiui_render::color::{Color, ColorMatrix};
use uiui_render::filter::Filter;
use uiui_render::geometry::Rect;
use uiui_render::layer::Layer;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ink {
    /// The one that is plain colour. The glass behind the others shines through.
    Title,
    Label,
    Secondary,
    Tertiary,
    Red,
    /// The black or white of what is on a glass button.
    Button,
}

impl Ink {
    pub fn color(self, appearance: Appearance) -> Color {
        match self {
            Self::Title => DynamicColor::LABEL.with_alpha(0.96),
            Self::Label | Self::Button => DynamicColor::LABEL,
            Self::Secondary => DynamicColor::SECONDARY_LABEL,
            Self::Tertiary => DynamicColor::TERTIARY_LABEL,
            Self::Red => DynamicColor::RED,
        }
        .resolve(appearance)
    }

    fn vibrancy(self, appearance: Appearance) -> Option<ColorMatrix> {
        let by = |light: f32, dark: f32| if appearance == Appearance::Dark { dark } else { light };
        match self {
            Self::Title => None,
            Self::Label => Some(shifted(by(-1.0, 0.95))),
            Self::Secondary => Some(shifted(by(-0.4, 0.3))),
            Self::Tertiary => Some(shifted(by(-0.3, 0.2))),
            Self::Red | Self::Button => Some(adaptive(self.color(appearance), appearance)),
        }
    }

    /// Adds a layer to `parent` with the parent's points inside of `area`. Returns it with the
    /// colour to draw into it with. `flat` leaves the glass out.
    pub fn layer(self, parent: &Layer, area: Rect, appearance: Appearance, flat: bool) -> (Layer, Color) {
        let layer = Layer::new();
        layer.set_bounds(area);
        layer.set_position(area.center());
        parent.add_sublayer(&layer);
        match self.vibrancy(appearance) {
            Some(matrix) if !flat => {
                layer.set_filters(vec![vibrant(matrix)]);
                (layer, Color::BLACK)
            }
            _ => (layer, self.color(appearance)),
        }
    }
}

fn vibrant(matrix: ColorMatrix) -> Filter {
    Filter::VibrantColorMatrix { matrix, clamp_limit: 0.0, preserves_hue: false }
}

/// Draws in `color`, and lets the glass behind shine through.
pub(crate) fn tinted(color: Color, appearance: Appearance) -> Filter {
    vibrant(adaptive(color, appearance))
}

/// What the tabs that are not selected are drawn with.
pub(crate) fn tab_title(appearance: Appearance) -> Filter {
    let mut matrix = shifted(if appearance == Appearance::Dark { 0.9375 } else { -0.25 });
    for row in 0..3 {
        matrix.0[6 * row] = 0.3125;
    }
    vibrant(matrix)
}

/// Darkens the glass below, for the row of a menu that is pointed at. A gray can't be seen on glass that is about
/// as bright. A thin black can't be seen on dark glass, so there a little is taken away on top of it.
pub(crate) fn shade(appearance: Appearance) -> Filter {
    let (kept, less) = if appearance == Appearance::Dark { (0.88, 0.055) } else { (0.92, 0.0) };
    let mut matrix = shifted(-less);
    for row in 0..3 {
        matrix.0[6 * row] = kept;
    }
    vibrant(matrix)
}

fn shifted(by: f32) -> ColorMatrix {
    let mut matrix = ColorMatrix::IDENTITY;
    for row in 0..3 {
        matrix.0[5 * row + 4] = by;
    }
    matrix
}

/// UiUi's `resolveAdaptiveColor`.
fn adaptive(color: Color, appearance: Appearance) -> ColorMatrix {
    let dark = appearance == Appearance::Dark;
    let channels = [color.red, color.green, color.blue];
    let most = channels.into_iter().fold(0.0, f32::max);
    let least = channels.into_iter().fold(1.0, f32::min);
    let mut matrix = [0.0; 20];
    matrix[18] = color.alpha;
    if most == least {
        let (white, black) = (most + (1.0 - most) * 0.8, 1.0 - most * 0.2);
        for row in 0..3 {
            matrix[row * 5 + row] = 0.25 / (white * black);
            matrix[row * 5 + 4] = (0.75 * most / white + 1.0 - 1.0 / white) / black;
        }
        return ColorMatrix(matrix);
    }
    let saturation = (most - least) / most;
    let gray = 1.0 - saturation;
    let direction = channels.map(|channel| if dark { channel } else { 1.0 - channel });
    let length: f32 = direction.iter().map(|part| part * part).sum();
    let sum: f32 = direction.iter().sum();
    for (row, channel) in channels.into_iter().enumerate() {
        let projection = if dark { 0.5 / length } else { 0.3 * (0.5 + 0.5 * channel) / length };
        for (column, part) in direction.into_iter().enumerate() {
            matrix[row * 5 + column] = saturation * projection * part;
        }
        matrix[row * 5 + row] += gray * 0.5;
        let bias = if dark { channel } else { channel - sum * projection };
        matrix[row * 5 + 4] = saturation * bias + gray * (channel - if dark { 0.0 } else { 0.5 });
    }
    ColorMatrix(matrix)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_row_that_is_pointed_at_is_seen_on_any_glass() {
        // How bright the glass of a menu is, from one over black to one over white.
        for (appearance, glass) in [(Appearance::Dark, [0.125, 0.3, 0.5]), (Appearance::Light, [0.55, 0.8, 1.0])] {
            let Filter::VibrantColorMatrix { matrix, .. } = shade(appearance) else { panic!("no matrix") };
            for before in glass {
                let after = matrix.0[0] * before + matrix.0[4];
                assert!(after >= 0.0 && before - after > 10.0 / 255.0, "{appearance:?}: {before} becomes {after}");
            }
        }
    }
}
