//! Points, rectangles and affine transforms in double precision, y pointing down.

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

pub const fn point(x: f64, y: f64) -> Point {
    Point { x, y }
}

impl std::ops::Add for Point {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        point(self.x + other.x, self.y + other.y)
    }
}

impl std::ops::Sub for Point {
    type Output = Self;
    fn sub(self, other: Self) -> Self {
        point(self.x - other.x, self.y - other.y)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

pub const fn size(width: f64, height: f64) -> Size {
    Size { width, height }
}

impl Size {
    pub fn is_empty(self) -> bool {
        !(self.width > 0.0 && self.height > 0.0)
    }

    pub fn shorter_side(self) -> f64 {
        self.width.min(self.height).max(0.0)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub origin: Point,
    pub size: Size,
}

pub const fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect { origin: point(x, y), size: size(width, height) }
}

impl Rect {
    pub const fn from_size(size: Size) -> Self {
        Self { origin: point(0.0, 0.0), size }
    }

    pub fn from_edges(left: f64, top: f64, right: f64, bottom: f64) -> Self {
        rect(left, top, right - left, bottom - top)
    }

    pub fn min_x(self) -> f64 {
        self.origin.x
    }

    pub fn min_y(self) -> f64 {
        self.origin.y
    }

    pub fn max_x(self) -> f64 {
        self.origin.x + self.size.width
    }

    pub fn max_y(self) -> f64 {
        self.origin.y + self.size.height
    }

    pub fn center(self) -> Point {
        point(self.origin.x + self.size.width * 0.5, self.origin.y + self.size.height * 0.5)
    }

    pub fn is_empty(self) -> bool {
        self.size.is_empty()
    }

    pub fn contains(self, at: Point) -> bool {
        at.x >= self.min_x() && at.y >= self.min_y() && at.x < self.max_x() && at.y < self.max_y()
    }

    /// Grown by `amount` on every side, or shrunk when it is negative, but never past nothing.
    pub fn outset(self, amount: f64) -> Self {
        let width = (self.size.width + 2.0 * amount).max(0.0);
        let height = (self.size.height + 2.0 * amount).max(0.0);
        rect(self.origin.x - amount, self.origin.y - amount, width, height)
    }

    pub fn offset(self, by: Point) -> Self {
        Self { origin: self.origin + by, size: self.size }
    }

    pub fn union(self, other: Self) -> Self {
        if other.is_empty() {
            return self;
        }
        if self.is_empty() {
            return other;
        }
        Self::from_edges(
            self.min_x().min(other.min_x()),
            self.min_y().min(other.min_y()),
            self.max_x().max(other.max_x()),
            self.max_y().max(other.max_y()),
        )
    }

    pub fn intersection(self, other: Self) -> Self {
        let left = self.min_x().max(other.min_x());
        let top = self.min_y().max(other.min_y());
        let right = self.max_x().min(other.max_x());
        let bottom = self.max_y().min(other.max_y());
        rect(left, top, (right - left).max(0.0), (bottom - top).max(0.0))
    }

    pub fn meets(self, other: Self) -> bool {
        self.min_x() < other.max_x()
            && other.min_x() < self.max_x()
            && self.min_y() < other.max_y()
            && other.min_y() < self.max_y()
    }
}

/// `x' = a x + c y + tx`, `y' = b x + d y + ty`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub tx: f64,
    pub ty: f64,
}

impl Default for Affine {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Affine {
    pub const IDENTITY: Self = Self { a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx: 0.0, ty: 0.0 };

    pub const fn translation(x: f64, y: f64) -> Self {
        Self { tx: x, ty: y, ..Self::IDENTITY }
    }

    pub const fn scale(x: f64, y: f64) -> Self {
        Self { a: x, d: y, ..Self::IDENTITY }
    }

    pub fn rotation(angle: f64) -> Self {
        let (sin, cos) = angle.sin_cos();
        Self { a: cos, b: sin, c: -sin, d: cos, tx: 0.0, ty: 0.0 }
    }

    /// The transform that applies `inner` first and then `self`.
    pub fn after(self, inner: Self) -> Self {
        Self {
            a: self.a * inner.a + self.c * inner.b,
            b: self.b * inner.a + self.d * inner.b,
            c: self.a * inner.c + self.c * inner.d,
            d: self.b * inner.c + self.d * inner.d,
            tx: self.a * inner.tx + self.c * inner.ty + self.tx,
            ty: self.b * inner.tx + self.d * inner.ty + self.ty,
        }
    }

    pub fn determinant(self) -> f64 {
        self.a * self.d - self.b * self.c
    }

    /// Nothing when the transform flattens everything onto a line.
    pub fn inverse(self) -> Option<Self> {
        let determinant = self.determinant();
        if !determinant.is_finite() || determinant.abs() < 1e-18 {
            return None;
        }
        let (a, b) = (self.d / determinant, -self.b / determinant);
        let (c, d) = (-self.c / determinant, self.a / determinant);
        Some(Self { a, b, c, d, tx: -(a * self.tx + c * self.ty), ty: -(b * self.tx + d * self.ty) })
    }

    pub fn apply(self, at: Point) -> Point {
        point(self.a * at.x + self.c * at.y + self.tx, self.b * at.x + self.d * at.y + self.ty)
    }

    /// The corners in the order top left, top right, bottom right, bottom left.
    pub fn corners(self, of: Rect) -> [Point; 4] {
        [
            self.apply(of.origin),
            self.apply(point(of.max_x(), of.min_y())),
            self.apply(point(of.max_x(), of.max_y())),
            self.apply(point(of.min_x(), of.max_y())),
        ]
    }

    /// The smallest upright rectangle around the transformed one.
    pub fn bounding_box(self, of: Rect) -> Rect {
        let corners = self.corners(of);
        let mut low = corners[0];
        let mut high = corners[0];
        for corner in &corners[1..] {
            low = point(low.x.min(corner.x), low.y.min(corner.y));
            high = point(high.x.max(corner.x), high.y.max(corner.y));
        }
        Rect::from_edges(low.x, low.y, high.x, high.y)
    }

    /// The lengths the x and y axes are stretched to.
    pub fn axis_scales(self) -> (f64, f64) {
        (self.a.hypot(self.b), self.c.hypot(self.d))
    }

    /// Moves without scaling or turning anything.
    pub fn is_translation(self) -> bool {
        self.a == 1.0 && self.b == 0.0 && self.c == 0.0 && self.d == 1.0
    }

    pub fn is_identity(self) -> bool {
        self == Self::IDENTITY
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CornerRadii {
    pub top_left: f64,
    pub bottom_left: f64,
    pub bottom_right: f64,
    pub top_right: f64,
}

impl CornerRadii {
    pub const fn all(radius: f64) -> Self {
        Self { top_left: radius, bottom_left: radius, bottom_right: radius, top_right: radius }
    }

    pub fn map(self, change: impl Fn(f64) -> f64) -> Self {
        Self {
            top_left: change(self.top_left),
            bottom_left: change(self.bottom_left),
            bottom_right: change(self.bottom_right),
            top_right: change(self.top_right),
        }
    }

    pub fn is_uniform(self) -> bool {
        self == Self::all(self.top_left)
    }

    pub fn largest(self) -> f64 {
        self.top_left.max(self.bottom_left).max(self.bottom_right).max(self.top_right)
    }

    /// Top left, bottom left, bottom right, top right: the order the shaders read.
    pub fn values(self) -> [f64; 4] {
        [self.top_left, self.bottom_left, self.bottom_right, self.top_right]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_inverse_undoes_its_transform() {
        let transform = Affine::translation(7.0, -3.0).after(Affine::rotation(0.4)).after(Affine::scale(2.0, 0.5));
        let at = point(11.0, 5.0);
        let back = transform.inverse().unwrap().apply(transform.apply(at));
        assert!((back.x - at.x).abs() < 1e-12 && (back.y - at.y).abs() < 1e-12);
        assert_eq!(Affine::scale(0.0, 1.0).inverse(), None);
    }

    #[test]
    fn after_applies_the_inner_transform_first() {
        let moved_then_doubled = Affine::scale(2.0, 2.0).after(Affine::translation(1.0, 1.0));
        assert_eq!(moved_then_doubled.apply(point(0.0, 0.0)), point(2.0, 2.0));
    }

    #[test]
    fn unions_ignore_empty_rectangles() {
        let a = rect(1.0, 1.0, 2.0, 2.0);
        assert_eq!(a.union(Rect::default()), a);
        assert_eq!(Rect::default().union(a), a);
        assert_eq!(a.union(rect(5.0, 0.0, 1.0, 1.0)), rect(1.0, 0.0, 5.0, 3.0));
    }
}
