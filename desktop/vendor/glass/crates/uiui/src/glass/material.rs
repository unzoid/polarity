//! The recipes for every kind of glass, from UiUi's GlassMaterialProvider and GlassLayers.

use std::f64::consts::{FRAC_PI_2, PI};
use uiui_render::color::{Color, ColorMatrix, rgba};
use uiui_render::filter::Filter;
use uiui_render::geometry::{Size, point};
use uiui_render::glass::{ForegroundInputs, GlassInputs, Transfer};
use uiui_render::layer::Highlight;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Appearance {
    #[default]
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum GlassVariant {
    #[default]
    Regular,
    /// Hardly blurred, for glass over photos and video.
    Clear,
    /// Regular and dark. White on it can be read over a snowy field too, for controls over a film.
    Film,
    /// The lifted lens of a slider or a switch.
    Slider,
    /// The lifted lens over the segments of a control.
    Control,
}

/// How large the picture behind the glass is captured.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CaptureScale {
    Fixed(f64),
    /// As small as the blur of the glass hides.
    Perceptual,
}

macro_rules! material {
    ($($(#[$doc:meta])* $name:ident = $default:expr,)*) => {
        /// Everything that makes up one glass. Lengths are in points, angles in radians.
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct GlassMaterial {
            $($(#[$doc])* pub $name: f64,)*
            pub bleed_darkens: bool,
            pub shadow_color: Color,
            pub capture_scale: CaptureScale,
        }

        impl Default for GlassMaterial {
            fn default() -> Self {
                Self {
                    $($name: $default,)*
                    bleed_darkens: true,
                    shadow_color: rgba(0.0, 0.0, 0.0, 0.3),
                    capture_scale: CaptureScale::Perceptual,
                }
            }
        }

        impl GlassMaterial {
            /// Every number on its way from `from` to `to`. The rest is that of `to`.
            pub fn interpolated(from: &Self, to: &Self, progress: f64) -> Self {
                Self {
                    $($name: lerp(from.$name, to.$name, progress),)*
                    bleed_darkens: to.bleed_darkens,
                    shadow_color: from.shadow_color.mix(to.shadow_color, progress),
                    capture_scale: to.capture_scale,
                }
            }

            /// Clamps opacity fields at zero while letting radii and amounts follow spring undershoot.
            pub fn clamped_opacities(mut self) -> Self {
                for opacity in [
                    &mut self.outer_refraction_opacity,
                    &mut self.blur_opacity_0,
                    &mut self.blur_opacity_1,
                    &mut self.blur_opacity_2,
                    &mut self.blur_opacity_3,
                    &mut self.fill_darken_opacity,
                    &mut self.fill_lighten_opacity,
                    &mut self.fill_normal_opacity,
                    &mut self.face_fill_opacity,
                    &mut self.face_opacity,
                    &mut self.bleed_opacity,
                    &mut self.ring_opacity,
                    &mut self.shadow_opacity,
                ] {
                    *opacity = opacity.max(0.0);
                }
                self
            }
        }
    };
}

material! {
    /// How far the edge's direction turns towards that of an ellipse.
    ovalization = 0.0,
    inner_refraction_amount = 0.0,
    inner_refraction_height = 0.0,
    outer_refraction_amount = 0.0,
    outer_refraction_height = 0.0,
    outer_refraction_distance = 0.0,
    outer_refraction_opacity = 0.0,
    blur_radius = 0.0,
    blur_distance_0 = 0.0,
    blur_distance_1 = 0.0,
    blur_opacity_0 = 0.0,
    blur_opacity_1 = 0.0,
    blur_opacity_2 = 0.0,
    blur_opacity_3 = 0.0,
    fill_blur_radius = 0.0,
    fill_darken_opacity = 0.0,
    fill_lighten_opacity = 0.0,
    fill_normal_opacity = 0.0,
    face_white = 1.0,
    face_black = 0.0,
    face_saturation = 1.0,
    face_fill_opacity = 0.0,
    face_opacity = 0.0,
    face_max_luminance = 1.0,
    bleed = 0.0,
    bleed_blur_radius = 0.0,
    bleed_opacity = 0.0,
    bleed_distance = 0.0,
    bleed_white = 1.0,
    bleed_black = 0.0,
    bleed_saturation = 1.0,
    ring_width = 0.0,
    ring_blur_radius = 0.0,
    ring_offset = 0.0,
    ring_opacity = 0.0,
    ring_mask = 1.0,
    shadow_opacity = 0.0,
    shadow_radius = 0.0,
    shadow_offset = 0.0,
    light_amount = 0.0,
    light_height = 0.0,
    light_spread = 0.0,
    light_offset = 0.0,
    light_color_bias = -0.3,
    highlight_spread = 0.0,
    /// What the lit edge does to the colours below it, see [`GlassMaterial::highlight_vibrancy`].
    highlight_luminance = 0.912,
    highlight_chroma = 1.1765,
    highlight_bias = 0.147,
    aberration_amount = 0.0,
    aberration_offset = 0.0,
    aberration_angle = 0.0,
    aberration_height = 0.0,
    foreground_refraction_height = 0.0,
    foreground_refraction_offset = 0.0,
    foreground_edge_start = 0.0,
    foreground_edge_opacity_end = 0.0,
    content_lensing_amount = 0.0,
    content_lensing_height = 0.0,
}

/// White has a contrast of about 4.5 to 1 on glass that is no brighter than this, even over snow.
const FILM_MAX_LUMINANCE: f64 = 0.3;

fn lerp(from: f64, to: f64, t: f64) -> f64 {
    from * (1.0 - t) + to * t
}

/// 80 degrees up to 96 points, 90 from 192 on.
fn highlight_spread(side: f64) -> f64 {
    lerp(80.0 * PI / 180.0, FRAC_PI_2, ((side - 96.0) / 96.0).clamp(0.0, 1.0))
}

impl GlassMaterial {
    /// The glass of a shape `size` large on a display with `scale` pixels per point.
    pub fn resolve(variant: GlassVariant, size: Size, appearance: Appearance, scale: f64) -> Self {
        let scale = if scale > 0.0 { scale } else { 1.0 };
        let dark = appearance == Appearance::Dark;
        let side = size.shorter_side().max(0.0);
        match variant {
            GlassVariant::Regular => Self::regular(side, dark).lit_by_pixel(scale),
            GlassVariant::Clear => Self::clear(side).lit_by_pixel(scale),
            GlassVariant::Film => Self { face_max_luminance: FILM_MAX_LUMINANCE, ..Self::regular(side, true) }
                .lit_as_over_media()
                .lit_by_pixel(scale),
            GlassVariant::Slider => Self::lens(side, false, dark, None),
            GlassVariant::Control => Self::lens(side, true, dark, None),
        }
    }

    /// The lens of a tinted control, whose shadow takes on the tint.
    pub fn tinted_lens(size: Size, appearance: Appearance, tint: Color) -> Self {
        Self::lens(size.shorter_side().max(0.0), false, appearance == Appearance::Dark, Some(tint))
    }

    /// Glass that changes nothing: what a lens is made of before it lifts.
    pub fn identity() -> Self {
        Self {
            ring_blur_radius: 1.0,
            shadow_offset: 8.0,
            light_amount: 0.4,
            light_spread: 5.0 * PI / 12.0,
            highlight_spread: 80.0 * PI / 180.0,
            aberration_angle: FRAC_PI_2,
            aberration_height: 6.6,
            foreground_refraction_height: 16.0,
            foreground_refraction_offset: -3.3,
            foreground_edge_opacity_end: 1.0,
            ..Self::default()
        }
    }

    fn regular(side: f64, dark: bool) -> Self {
        // From the small recipe at 64 points to the large one at 160.
        let t = ((side - 64.0) / 96.0).clamp(0.0, 1.0);
        let by = |light: f64, on_dark: f64| if dark { on_dark } else { light };
        let bleed_opacity = by(0.5, 0.8) * t;
        Self {
            inner_refraction_amount: -(side / 2.0).min(60.0),
            inner_refraction_height: (side / 4.0).min(20.0),
            outer_refraction_amount: (side / 4.0).max(16.0),
            outer_refraction_height: (side / 5.0).max(16.0),
            outer_refraction_distance: -1.0,
            outer_refraction_opacity: 0.6,
            blur_radius: 5.0,
            blur_distance_0: -side / 2.0,
            blur_distance_1: -1.0,
            blur_opacity_0: 0.8 * t,
            blur_opacity_1: 0.4 * t,
            blur_opacity_2: 0.5,
            blur_opacity_3: 1.0,
            fill_blur_radius: 8.0,
            fill_darken_opacity: by(0.0, 0.9),
            fill_lighten_opacity: by(0.9, 0.0),
            fill_normal_opacity: 0.5,
            face_white: by(1.03, 1.125),
            face_black: by(0.4, 0.125),
            face_saturation: by(1.2, 1.3),
            face_fill_opacity: by(0.2, 0.0),
            face_opacity: 1.0,
            face_max_luminance: by(0.94, (0.6 * (1.0 - t)).max(0.35)),
            bleed: 0.35 * side,
            bleed_blur_radius: if t > 0.0 { (0.35 * side).min(160.0) } else { 0.0 },
            bleed_opacity,
            ovalization: if bleed_opacity > 0.0 { 0.5 } else { 0.0 },
            bleed_distance: 1.0,
            bleed_white: by(1.0, 0.5),
            bleed_black: by(0.9, 0.125),
            bleed_saturation: by(1.2, 1.0),
            bleed_darkens: !dark,
            ring_width: 4.0,
            ring_blur_radius: 5.0,
            ring_offset: 8.0,
            ring_opacity: 0.06,
            shadow_opacity: lerp(0.04, by(0.4, 0.6), t),
            shadow_radius: lerp(4.0, 24.0, t),
            shadow_offset: 8.0,
            light_amount: 0.4,
            light_spread: by(106.0 * PI / 180.0, 5.0 * PI / 12.0),
            highlight_spread: highlight_spread(side),
            ..Self::default()
        }
    }

    fn clear(side: f64) -> Self {
        Self {
            capture_scale: CaptureScale::Fixed(0.5),
            shadow_color: rgba(0.0, 0.0, 0.0, 0.1),
            ring_mask: 0.0,
            inner_refraction_amount: -(0.65 * side).min(60.0),
            inner_refraction_height: (0.36 * side).min(20.0),
            outer_refraction_amount: 0.2 * side,
            outer_refraction_height: 0.125 * side,
            outer_refraction_distance: -1.0,
            blur_radius: 0.75,
            blur_distance_0: -side / 2.0,
            blur_distance_1: -1.0,
            blur_opacity_0: 1.0,
            blur_opacity_1: 0.5,
            blur_opacity_2: 0.5,
            blur_opacity_3: 1.0,
            face_white: 1.08,
            face_black: 0.125,
            face_saturation: 1.06,
            face_opacity: 1.0,
            bleed_distance: 1.0,
            bleed_black: 0.75,
            bleed_saturation: 1.2,
            shadow_offset: 8.0,
            light_amount: 0.4,
            light_spread: 5.0 * PI / 12.0,
            highlight_spread: highlight_spread(side),
            ..Self::default()
        }
        .lit_as_over_media()
    }

    fn lens(side: f64, control: bool, dark: bool, tint: Option<Color>) -> Self {
        let by = |slider: f64, on_control: f64| if control { on_control } else { slider };
        Self {
            capture_scale: CaptureScale::Fixed(1.0),
            inner_refraction_amount: (by(-0.3, -0.15) * side).max(-60.0),
            inner_refraction_height: (by(0.18, 0.1) * side).min(20.0),
            outer_refraction_distance: -1.0,
            blur_distance_0: -10.0,
            face_black: by(0.1, 0.0),
            face_opacity: 1.0,
            bleed_distance: 1.0,
            bleed_darkens: !dark,
            ring_width: 4.0,
            ring_blur_radius: 3.0,
            ring_offset: 8.0,
            ring_opacity: by(if dark { 0.4 } else { 0.15 }, 0.1),
            ring_mask: 0.0,
            shadow_opacity: by(0.0018, 0.001),
            shadow_radius: 8.0,
            shadow_offset: 7.0,
            shadow_color: tint.map_or(Color::BLACK, tint_shadow),
            light_amount: 0.5,
            light_height: 1.0,
            light_spread: 2.0 * PI / 3.0,
            // Two pixels of a display with three per point. UiUi keeps to that on every display.
            light_offset: -2.0 / 3.0,
            highlight_spread: highlight_spread(side),
            aberration_amount: by(0.0, side / 19.0),
            aberration_offset: side / 1.8,
            aberration_angle: -PI / 12.0,
            foreground_edge_start: -14.0,
            content_lensing_amount: by(0.0, -0.2 * side),
            content_lensing_height: by(0.0, 0.16 * side),
            ..Self::default()
        }
    }

    /// The brighter and more colourful edge that macOS gives its own glass over photos and video.
    fn lit_as_over_media(self) -> Self {
        Self { highlight_luminance: 1.2666, highlight_chroma: 1.3334, highlight_bias: 0.2, ..self }
    }

    /// Light one display pixel wide. At one pixel per point its height cancels its offset, which
    /// makes the shader draw it as a stroke.
    fn lit_by_pixel(self, scale: f64) -> Self {
        let pixel = 1.0 / scale;
        let (width, bias) = if pixel < 0.5 { (1.6 * pixel, -0.3) } else { (pixel, -0.25) };
        Self { light_height: width, light_offset: -width, light_color_bias: bias, ..self }
    }

    pub(crate) fn inputs(&self) -> GlassInputs {
        GlassInputs {
            inner_refraction_amount: self.inner_refraction_amount,
            inner_refraction_height: self.inner_refraction_height,
            outer_refraction_amount: self.outer_refraction_amount,
            outer_refraction_height: self.outer_refraction_height,
            refraction_distances: [self.outer_refraction_distance, 0.0],
            refraction_opacity: self.outer_refraction_opacity,
            blur_radius: self.blur_radius,
            blur_opacities: [self.blur_opacity_0, self.blur_opacity_1, self.blur_opacity_2, self.blur_opacity_3],
            blur_distances: [self.blur_distance_0, self.blur_distance_1, 0.0, 0.0],
            fill_blur_radius: self.fill_blur_radius,
            fill_darken_opacity: self.fill_darken_opacity,
            fill_lighten_opacity: self.fill_lighten_opacity,
            fill_normal_opacity: self.fill_normal_opacity,
            bleed_amount: self.bleed,
            bleed_height: self.bleed,
            bleed_blur_radius: self.bleed_blur_radius,
            bleed_opacity: self.bleed_opacity,
            bleed_distances: [self.bleed_distance, 0.0],
            bleed_transfer: Transfer {
                white: self.bleed_white,
                black: self.bleed_black,
                saturation: self.bleed_saturation,
            },
            bleed_darkens: self.bleed_darkens,
            face_transfer: Transfer {
                white: self.face_white,
                black: self.face_black,
                saturation: self.face_saturation,
            },
            face_fill: Color::WHITE.with_alpha(self.face_fill_opacity as f32),
            face_opacity: self.face_opacity,
            face_max_luminance: self.face_max_luminance,
            shadow_opacity: self.shadow_opacity,
            shadow_radius: self.shadow_radius,
            shadow_offset: point(0.0, self.shadow_offset),
            shadow_color: self.shadow_color,
            ring_width: self.ring_width,
            ring_blur_radius: self.ring_blur_radius,
            ring_opacity: self.ring_opacity,
            ring_mask: self.ring_mask,
            ring_offset: self.ring_offset,
            light_height: self.light_height,
            light_angle: FRAC_PI_2,
            light_spread: self.light_spread,
            light_amount: self.light_amount,
            light_offset: self.light_offset,
            light_color_bias: self.light_color_bias,
        }
    }

    pub(crate) fn foreground(&self) -> ForegroundInputs {
        ForegroundInputs {
            refraction_amount: 0.0,
            refraction_height: self.foreground_refraction_height,
            refraction_offset: self.foreground_refraction_offset,
            aberration_amount: self.aberration_amount,
            aberration_height: self.aberration_height,
            aberration_offset: self.aberration_offset,
            aberration_angle: self.aberration_angle,
            edge_distances: [self.foreground_edge_start, 0.0],
            edge_opacities: [1.0, self.foreground_edge_opacity_end],
        }
    }

    pub(crate) fn highlight(&self) -> Highlight {
        Highlight {
            color: Color::WHITE,
            height: 1.0,
            angle: 0.0,
            spread: self.highlight_spread,
            amount: 0.5,
            curvature: 0.75,
            diffuse_height_scale: 8.0,
            diffuse_amount_scale: 0.15,
            diffuse_spread_scale: 0.65,
        }
    }

    /// Brightens and saturates what lies under the lit edge of glass.
    pub(crate) fn highlight_vibrancy(&self) -> Filter {
        let [luminance, chroma, bias] =
            [self.highlight_luminance, self.highlight_chroma, self.highlight_bias].map(|part| part as f32);
        let [r, g, b] = [0.2126, 0.7152, 0.0722].map(|part: f32| (luminance - chroma) * part);
        #[rustfmt::skip]
        let matrix = [
            chroma + r, g, b, 0.0, bias,
            r, chroma + g, b, 0.0, bias,
            r, g, chroma + b, 0.0, bias,
            0.0, 0.0, 0.0, 1.0, 0.0,
        ];
        Filter::VibrantColorMatrix { matrix: ColorMatrix(matrix), clamp_limit: 1.0, preserves_hue: false }
    }

    /// The lowest resolution whose loss the blur of the glass hides.
    pub(crate) fn backdrop_scale(&self, display_scale: f64) -> f64 {
        if let CaptureScale::Fixed(scale) = self.capture_scale {
            return scale;
        }
        const LEAK: f64 = 0.05;
        let blur = self.blur_radius * self.blur_opacity_0;
        let fill = self.fill_normal_opacity.clamp(0.0, 1.0);
        let face = self.face_fill_opacity.clamp(0.0, 1.0);
        let leak = |scale: f64| {
            let kept = |radius: f64| (-PI * PI * radius * radius * scale * scale * 0.25).exp();
            (1.0 - face) * (fill * kept(self.fill_blur_radius) + (1.0 - fill) * kept(blur))
        };
        let scales: &[f64] =
            if 1.0 / display_scale > 1.0 / 3.0 + 1e-6 { &[0.125, 0.25] } else { &[0.125, 0.25, 1.0 / 3.0] };
        scales.iter().copied().find(|&scale| leak(scale) <= LEAK).unwrap_or(0.5)
    }

    /// How far past its edge the glass reads what is behind it.
    pub(crate) fn backdrop_margin(&self) -> f64 {
        let mut reach = self.inner_refraction_amount.max(0.0);
        if self.outer_refraction_opacity != 0.0 && self.outer_refraction_height != 0.0 {
            reach = reach.max(self.outer_refraction_amount);
        }
        if self.bleed_opacity != 0.0 {
            reach = reach.max(self.bleed.abs());
        }
        reach.max(-self.light_offset)
    }
}

/// The tint's hue with a quarter of its saturation, at 45 percent lightness.
fn tint_shadow(tint: Color) -> Color {
    let low = tint.red.min(tint.green).min(tint.blue);
    let high = tint.red.max(tint.green).max(tint.blue);
    let lightness = (low + high) / 2.0;
    let room = 1.0 - (2.0 * lightness - 1.0).abs();
    let factor = if room > 0.0 { 0.225 / room } else { 0.0 };
    let channel = |value: f32| 0.45 + (value - lightness) * factor;
    rgba(channel(tint.red), channel(tint.green), channel(tint.blue), 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use uiui_render::geometry::size;

    #[test]
    fn large_glass_is_captured_smaller_than_small_glass() {
        let glass = |side: f64| GlassMaterial::resolve(GlassVariant::Regular, size(side, side), Appearance::Light, 1.0);
        assert_eq!(glass(44.0).backdrop_scale(1.0), 0.5);
        assert_eq!(glass(200.0).backdrop_scale(1.0), 0.25);
    }

    #[test]
    fn white_can_be_read_on_glass_over_snow() {
        for side in [36.0, 56.0, 400.0] {
            let glass = GlassMaterial::resolve(GlassVariant::Film, size(side, side), Appearance::Dark, 1.0);
            assert!(glass.face_max_luminance <= FILM_MAX_LUMINANCE, "{}", glass.face_max_luminance);
        }
    }

    /// Measured on macOS 27: its glass over photos and video has a brighter edge than the one over an app.
    #[test]
    fn glass_over_media_has_the_brighter_edge() {
        let edge = |variant| {
            let glass = GlassMaterial::resolve(variant, size(300.0, 56.0), Appearance::Dark, 2.0);
            [glass.highlight_luminance, glass.highlight_chroma, glass.highlight_bias]
        };
        assert_eq!(edge(GlassVariant::Regular), [0.912, 1.1765, 0.147]);
        assert_eq!(edge(GlassVariant::Film), [1.2666, 1.3334, 0.2]);
        assert_eq!(edge(GlassVariant::Film), edge(GlassVariant::Clear));
    }

    #[test]
    fn a_lens_starts_as_nothing_and_ends_as_its_recipe() {
        let lens = GlassMaterial::resolve(GlassVariant::Slider, size(58.0, 38.0), Appearance::Dark, 2.0);
        let rest = GlassMaterial::identity();
        let start = GlassMaterial::interpolated(&rest, &lens, 0.0);
        assert_eq!(start.inner_refraction_amount, 0.0);
        assert_eq!(GlassMaterial::interpolated(&rest, &lens, 1.0), lens);
    }

    #[test]
    fn light_is_a_stroke_at_one_pixel_per_point() {
        let glass = GlassMaterial::resolve(GlassVariant::Clear, size(60.0, 60.0), Appearance::Light, 1.0);
        assert_eq!(glass.light_height + glass.light_offset, 0.0);
    }
}
