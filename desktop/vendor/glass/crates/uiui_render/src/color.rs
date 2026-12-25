//! Straight sRGB colours and the matrices filters map them with.

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Color {
    pub red: f32,
    pub green: f32,
    pub blue: f32,
    pub alpha: f32,
}

pub const fn rgba(red: f32, green: f32, blue: f32, alpha: f32) -> Color {
    Color { red, green, blue, alpha }
}

impl Color {
    pub const CLEAR: Self = rgba(0.0, 0.0, 0.0, 0.0);
    pub const BLACK: Self = rgba(0.0, 0.0, 0.0, 1.0);
    pub const WHITE: Self = rgba(1.0, 1.0, 1.0, 1.0);

    /// `0xRRGGBB`, opaque.
    pub const fn hex(value: u32) -> Self {
        rgba(
            ((value >> 16) & 0xff) as f32 / 255.0,
            ((value >> 8) & 0xff) as f32 / 255.0,
            (value & 0xff) as f32 / 255.0,
            1.0,
        )
    }

    pub const fn white(white: f32, alpha: f32) -> Self {
        rgba(white, white, white, alpha)
    }

    pub const fn with_alpha(self, alpha: f32) -> Self {
        rgba(self.red, self.green, self.blue, alpha)
    }

    /// Premultiplied and faded, as the shaders blend it.
    pub fn premultiplied(self, opacity: f64) -> [f32; 4] {
        let alpha = self.alpha * opacity as f32;
        [self.red * alpha, self.green * alpha, self.blue * alpha, alpha]
    }

    pub fn mix(self, other: Self, amount: f64) -> Self {
        let lerp = |a: f32, b: f32| (f64::from(a) + (f64::from(b) - f64::from(a)) * amount) as f32;
        rgba(
            lerp(self.red, other.red),
            lerp(self.green, other.green),
            lerp(self.blue, other.blue),
            lerp(self.alpha, other.alpha),
        )
    }
}

/// Four rows of five numbers. A row's first four weigh red, green, blue and alpha, the fifth is
/// added.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorMatrix(pub [f32; 20]);

impl Default for ColorMatrix {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl ColorMatrix {
    #[rustfmt::skip]
    pub const IDENTITY: Self = Self([
        1.0, 0.0, 0.0, 0.0, 0.0,
        0.0, 1.0, 0.0, 0.0, 0.0,
        0.0, 0.0, 1.0, 0.0, 0.0,
        0.0, 0.0, 0.0, 1.0, 0.0,
    ]);

    pub fn after(self, inner: Self) -> Self {
        let (a, b) = (self.0, inner.0);
        let mut out = [0.0; 20];
        for row in 0..4 {
            for column in 0..5 {
                let mut sum = if column == 4 { a[5 * row + 4] } else { 0.0 };
                for k in 0..4 {
                    sum += a[5 * row + k] * b[5 * k + column];
                }
                out[5 * row + column] = sum;
            }
        }
        Self(out)
    }

    pub fn row(&self, row: usize) -> [f32; 4] {
        std::array::from_fn(|column| self.0[5 * row + column])
    }

    pub fn bias(&self) -> [f32; 4] {
        std::array::from_fn(|row| self.0[5 * row + 4])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_mix_and_premultiply() {
        assert_eq!(Color::hex(0xff8000).green, 128.0 / 255.0);
        assert_eq!(rgba(1.0, 0.5, 0.0, 0.5).premultiplied(0.5), [0.25, 0.125, 0.0, 0.25]);
        assert_eq!(Color::BLACK.mix(Color::WHITE, 0.25).red, 0.25);
    }

    #[test]
    fn a_matrix_after_the_identity_is_itself() {
        let matrix = ColorMatrix(std::array::from_fn(|index| index as f32));
        assert_eq!(matrix.after(ColorMatrix::IDENTITY), matrix);
        assert_eq!(ColorMatrix::IDENTITY.after(matrix), matrix);
    }
}
