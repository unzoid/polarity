//! Where a sheet lies and what it looks like there. A port of UiUi's `SheetLayout` (MIT, Copyright (c)
//! 2026 ktiays) for windows that are neither of a phone nor of a Mac.

use super::{Container, Detent};
use uiui_render::geometry::{CornerRadii, Rect, Size, rect, size};

const SIDE_MARGIN: f64 = 25.0;
const TOP_OFFSET: f64 = 20.0;
/// How far a small sheet that reaches from side to side stays away from the edges.
const MEDIUM_INSET: f64 = 8.0;
const CAPSULE_INSET: f64 = 28.0;
const CAPSULE_HEIGHT: f64 = 100.0;
const ATTACHED_TOP_RADIUS: f64 = 38.0;
const ATTACHED_BOTTOM_RADIUS: f64 = 20.0;
const FLOATING_RADIUS: f64 = 32.0;
const BAND: f64 = 0.55;

fn part(value: f64, from: f64, to: f64) -> f64 {
    if to == from {
        return if value >= to { 1.0 } else { 0.0 };
    }
    ((value - from) / (to - from)).clamp(0.0, 1.0)
}

pub(super) fn lerp(from: f64, to: f64, t: f64) -> f64 {
    from + (to - from) * t
}

fn banded(overshoot: f64, extent: f64) -> f64 {
    if extent <= 0.0 { 0.0 } else { extent * (1.0 - 1.0 / (BAND * overshoot / extent + 1.0)) }
}

/// Everything about a sheet that changes as it moves.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Look {
    /// Before it is scaled around its middle and moved down by `shift`.
    pub frame: Rect,
    pub scale: f64,
    pub shift: f64,
    pub radii: CornerRadii,
    /// How much of the dimming there is.
    pub dimmed: f64,
    /// It is opaque and not of glass.
    pub opaque: bool,
}

impl Look {
    pub fn between(from: &Self, to: &Self, t: f64) -> Self {
        let mix = |pick: fn(&Self) -> f64| lerp(pick(from), pick(to), t);
        Self {
            frame: rect(
                mix(|look| look.frame.origin.x),
                mix(|look| look.frame.origin.y),
                mix(|look| look.frame.size.width).max(0.0),
                mix(|look| look.frame.size.height).max(0.0),
            ),
            scale: mix(|look| look.scale),
            shift: mix(|look| look.shift),
            radii: CornerRadii {
                top_left: mix(|look| look.radii.top_left),
                bottom_left: mix(|look| look.radii.bottom_left),
                bottom_right: mix(|look| look.radii.bottom_right),
                top_right: mix(|look| look.radii.top_right),
            },
            dimmed: mix(|look| look.dimmed),
            opaque: to.opaque,
        }
    }

    /// Where it is drawn.
    pub fn drawn(&self) -> Rect {
        let (center, extent) = (self.frame.center(), self.frame.size);
        let (width, height) = (extent.width * self.scale, extent.height * self.scale);
        rect(center.x - width / 2.0, center.y + self.shift - height / 2.0, width, height)
    }
}

/// UiUi's size of a form, which goes by the longer side of the screen.
pub(super) fn preferred_size(screen: Size) -> Size {
    match screen.width.max(screen.height) {
        longer if longer >= 1590.0 => size(620.0, 680.0),
        longer if longer <= 1024.0 => size(540.0, 600.0),
        _ => size(580.0, 640.0),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct SheetLayout {
    container: Container,
    display_scale: f64,
    /// It has no room to float and is attached to the bottom edge.
    pub attached: bool,
    stack_top: f64,
    full: Rect,
    /// The top edge at each detent, the largest first, and which of the given detents that is.
    pub offsets: Vec<(f64, usize)>,
    /// The top edge when it is gone.
    pub gone: f64,
    pub dismissible: bool,
}

impl SheetLayout {
    pub fn new(
        container: Container,
        detents: &[Detent],
        preferred: Size,
        dismissible: bool,
        display_scale: f64,
    ) -> Self {
        let Container { size: window, safe } = container;
        let single = detents.len() <= 1;
        let sides = safe.left + safe.right + 2.0 * SIDE_MARGIN;
        let attached = window.width - sides < preferred.width;
        let (stack, full, below) = if attached {
            let width = (window.width - safe.left - safe.right).max(0.0);
            let top = safe.top + TOP_OFFSET;
            let stack = rect(safe.left, top, width, (window.height - top).max(0.0));
            let full = rect(stack.min_x(), top - TOP_OFFSET, width, stack.size.height + TOP_OFFSET);
            (stack, full, safe.bottom)
        } else {
            let even = safe.top.max(safe.bottom);
            let (above, below) = if single { (even, even) } else { (safe.top, safe.bottom) };
            let top = above + TOP_OFFSET;
            let available = (window.height - top - below).max(0.0);
            let width = preferred.width;
            let height = if single { available.min(preferred.height) } else { available };
            let left = safe.left + SIDE_MARGIN;
            let x = left + (window.width - sides - width) / 2.0;
            let middle = (window.height / 2.0).min(top + available - height / 2.0).max(top + height / 2.0);
            let stack = rect(x, middle - height / 2.0, width, height);
            let tall = height + TOP_OFFSET;
            let y = (window.height - below - tall).min(stack.min_y() - TOP_OFFSET / 2.0);
            (stack, rect(x, y, width, tall), 0.0)
        };
        let largest = full.size.height - below;
        let mut offsets: Vec<_> = detents
            .iter()
            .enumerate()
            .map(|(index, detent)| {
                let value = match detent {
                    Detent::Large => largest,
                    Detent::Medium => largest * if window.height <= 568.0 { 0.63 } else { 0.56 },
                    Detent::Height(height) => f64::from(f32::from(*height)),
                }
                .min(largest);
                let below = if value > CAPSULE_HEIGHT { below } else { 0.0 };
                (full.max_y() - below - value, index)
            })
            .collect();
        if offsets.is_empty() {
            offsets.push((full.max_y() - below - largest, 0));
        }
        offsets.sort_by(|a, b| a.0.total_cmp(&b.0));
        Self {
            container,
            display_scale,
            attached,
            stack_top: stack.min_y(),
            full,
            offsets,
            gone: window.height,
            dismissible,
        }
    }

    fn first(&self) -> f64 {
        self.offsets[0].0
    }

    fn last(&self) -> f64 {
        self.offsets[self.offsets.len() - 1].0
    }

    fn round(&self, value: f64) -> f64 {
        (value * self.display_scale).round() / self.display_scale
    }

    fn height_at(&self, offset: f64) -> f64 {
        let first = if self.attached { f64::NEG_INFINITY } else { self.first() };
        let held = offset.min(self.last()).max(first);
        self.round(self.full.size.height - (held - self.full.min_y())).max(0.0)
    }

    /// The detents, and the bottom edge if it can go there.
    pub fn stops(&self) -> Vec<f64> {
        let gone = self.dismissible.then_some(self.gone);
        self.offsets.iter().map(|&(offset, _)| offset).chain(gone).collect()
    }

    /// The stops on both sides of an offset and how far it is from the first to the second.
    fn bracket(&self, offset: f64) -> (f64, f64, f64) {
        let mut iter = self.offsets.iter().map(|&(offset, _)| offset).chain(self.dismissible.then_some(self.gone));
        let Some(first) = iter.next() else { return (0.0, 0.0, 0.0) };
        let last = if self.dismissible { self.gone } else { self.last() }.max(first);
        let held = offset.clamp(first, last);
        let mut prev = first;
        for next in iter {
            if held <= next {
                return (prev, next, part(held, prev, next));
            }
            prev = next;
        }
        (first, first, 0.0)
    }

    fn between(&self, offset: f64, value: impl Fn(f64) -> f64) -> f64 {
        let (from, to, t) = self.bracket(offset);
        lerp(value(from), value(to), t)
    }

    /// How close it is to its full height, from the next smaller detent on.
    fn fullness(&self, offset: f64) -> f64 {
        if self.first().round() > self.stack_top.round() {
            return 0.0;
        }
        match self.offsets.get(1) {
            None => 1.0,
            Some(&(next, _)) if next.round() == self.stack_top.round() => f64::from(offset <= self.stack_top),
            Some(&(next, _)) => part(offset, next, self.stack_top),
        }
    }

    fn capsular(&self, offset: f64) -> f64 {
        self.between(offset, |stop| f64::from(self.height_at(stop) <= CAPSULE_HEIGHT))
    }

    /// Scale, move, and the gaps they leave at the sides and at the bottom.
    fn inset(&self, offset: f64, presented: bool) -> [f64; 4] {
        if !self.attached || self.full.size.width <= 0.0 {
            return [1.0, 0.0, 0.0, 0.0];
        }
        let window = self.container.size;
        let side = self.full.min_x().min(window.width - self.full.max_x());
        let bottom = window.height - self.full.max_y();
        let (small, capsule) = (1.0 - self.fullness(offset), self.capsular(offset));
        let half = self.full.size.width / 2.0;
        let room = |inset: f64, taken: f64| (inset - taken).max(0.0);
        let fraction = lerp(small * room(MEDIUM_INSET, side) / half, room(CAPSULE_INSET, side) / half, capsule);
        let gap = lerp(small * room(MEDIUM_INSET, bottom), room(CAPSULE_INSET, bottom), capsule);
        let width = fraction * self.full.size.width / 2.0;
        let height = fraction * self.height_at(offset) / 2.0;
        let shift = if presented { height - width - (gap - width).max(0.0) } else { 0.0 };
        [(1.0 - fraction).clamp(0.0, 1.0), shift, width, width.max(gap)]
    }

    fn radii(&self, offset: f64, bottom_gap: f64) -> CornerRadii {
        let corner = |top: bool| {
            self.between(offset, |stop| {
                let height = self.height_at(stop);
                match (self.attached, top) {
                    _ if height <= CAPSULE_HEIGHT => height / 2.0,
                    (true, true) => ATTACHED_TOP_RADIUS,
                    (true, false) => ATTACHED_BOTTOM_RADIUS,
                    (false, _) => FLOATING_RADIUS,
                }
            })
        };
        let (top, mut bottom) = (corner(true), corner(false));
        // At the very edge of the window the corners become those of the window, which are square here.
        if self.attached && self.full.size.width == self.container.size.width {
            bottom *= (bottom_gap / MEDIUM_INSET).clamp(0.0, 1.0);
        }
        CornerRadii { top_left: top, top_right: top, bottom_left: bottom, bottom_right: bottom }
    }

    /// `presented` is false for one that has not come yet, or is gone.
    pub fn look(&self, offset: f64, presented: bool) -> Look {
        let [scale, shift, _, bottom_gap] = self.inset(offset, presented);
        let dimmed = part(offset, self.gone, self.last());
        Look {
            frame: rect(self.full.min_x(), self.round(offset), self.full.size.width, self.height_at(offset)),
            scale,
            shift,
            radii: self.radii(offset, bottom_gap),
            dimmed,
            opaque: self.fullness(offset) > 0.5 && (dimmed > 0.0 || self.attached),
        }
    }

    fn extents(&self) -> [f64; 2] {
        [(self.first() - self.container.safe.top).clamp(0.0, 100.0), (0.25 * self.full.size.height).clamp(0.0, 200.0)]
    }

    /// Where a drag takes it, and how much of the drag's speed is left there.
    pub fn dragged(&self, offset: f64) -> (f64, f64) {
        let (first, last) = (self.first(), if self.dismissible { self.gone } else { self.last() });
        let [above, below] = self.extents();
        if offset < first {
            let way = banded(first - offset, above);
            return (first - way, way / (first - offset));
        }
        if offset > last {
            let way = banded(offset - last, below);
            return (last + way, way / (offset - last));
        }
        (offset, 1.0)
    }
}
