//! Pixel-exact Polarity UI layouts extracted from `desktop/crates/app/src/` (#25).

use polarity_preheat::{Rect, Target};

/// Real Polarity viewport + card-grid layouts for dense-grid evaluation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutKind {
    /// Browse/Library 1280x800 standard (`d=0`): 4 cols, 285x160, 20px gap, 4x4 visible.
    Browse1280,
    /// Browse/Library 1920x1080 standard (`d=0`): 5 cols, 352x198, 20px gap, 5x4 visible.
    Browse1920,
    /// Dense Small-Card Grid 1280x800 (`card_size="small"`, `+1 col`): 5 cols, 224x126, 20px gap, 5x5 visible.
    DenseSmall1280,
    /// Dense Small-Card Grid 1920x1080 (`card_size="small"`, `+1 col`): 6 cols, 290x163, 20px gap, 6x5 visible.
    DenseSmall1920,
    /// Home Hero + Multi-Shelf 1280x820 scrolled mid-page: 4 cols, 285x160, 82px inter-shelf dead-zone.
    HomeHeroShelves,
    /// Calendar Week 7-Col Dense Grid (`week.rs`, 1280x800): 7 cols, 159x89, 14px gap, 7x5 = 35 cards.
    CalendarWeek7Col,
    /// Detail Sheet / Person 3-Col Grid (`detail.rs`, 1280x800): centered 717x696 sheet, 211x119, 14px gap.
    DetailSheet3Col,
}

#[allow(dead_code)]
impl LayoutKind {
    pub const TRAIN_LAYOUTS: [Self; 3] = [Self::Browse1280, Self::HomeHeroShelves, Self::DetailSheet3Col];
    pub const ALL_OOD_LAYOUTS: [Self; 7] = [
        Self::Browse1280,
        Self::Browse1920,
        Self::DenseSmall1280,
        Self::DenseSmall1920,
        Self::HomeHeroShelves,
        Self::CalendarWeek7Col,
        Self::DetailSheet3Col,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Browse1280 => "Browse1280(4x4)",
            Self::Browse1920 => "Browse1920(5x4)",
            Self::DenseSmall1280 => "Dense1280(5x5)",
            Self::DenseSmall1920 => "Dense1920(6x5)",
            Self::HomeHeroShelves => "HomeShelves(82px)",
            Self::CalendarWeek7Col => "Week7Col(35)",
            Self::DetailSheet3Col => "Sheet3Col(12)",
        }
    }
}

/// Instantiated layout with viewport dimensions, grid dimensions, and visible targets.
#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct LayoutScene {
    pub kind: LayoutKind,
    pub viewport_w: f64,
    pub viewport_h: f64,
    pub cols: usize,
    pub rows: usize,
    pub card_w: f64,
    pub card_h: f64,
    pub gap_x: f64,
    pub gap_y: f64,
    pub targets: Vec<Target>,
}

impl LayoutScene {
    /// Build exact pixel-accurate Polarity grid matching `design.rs`, `browse.rs`, `page.rs`, `week.rs`, `detail.rs`.
    pub fn build(kind: LayoutKind) -> Self {
        match kind {
            LayoutKind::Browse1280 => Self::grid_of(kind, 1280.0, 800.0, 0, 146.0, 4),
            LayoutKind::Browse1920 => Self::grid_of(kind, 1920.0, 1080.0, 0, 146.0, 4),
            LayoutKind::DenseSmall1280 => Self::grid_of(kind, 1280.0, 800.0, 1, 146.0, 5),
            LayoutKind::DenseSmall1920 => Self::grid_of(kind, 1920.0, 1080.0, 1, 146.0, 5),
            LayoutKind::HomeHeroShelves => {
                // 1280x820 scrolled slightly past Hero so 3 horizontal shelves are visible with 82px vertical dead-zone:
                // shelfH = 28 + 14 + 160 = 202, pitch = 202 + 40 = 242 -> card vertical gap = 82px.
                let (w, h) = (1280.0, 820.0);
                let margin = 40.0;
                let cols = 4usize;
                let rows = 3usize;
                let card_w = 285.0;
                let card_h = 160.0;
                let gap_x = 20.0;
                let gap_y = 82.0; // SECTION_GAP (40) + TITLE (28) + HEADING_GAP (14)
                let top = 124.0; // BAR (68) + heading (42) + 14
                let mut targets = Vec::with_capacity(cols * rows);
                for r in 0..rows {
                    for c in 0..cols {
                        let id = (r * cols + c + 1) as u64;
                        let x = margin + c as f64 * (card_w + gap_x);
                        let y = top + r as f64 * (card_h + gap_y);
                        targets.push(Target { id, bounds: Rect::new(x, y, card_w, card_h), ..Default::default() });
                    }
                }
                Self { kind, viewport_w: w, viewport_h: h, cols, rows, card_w, card_h, gap_x, gap_y, targets }
            }
            LayoutKind::CalendarWeek7Col => {
                // `week.rs` @ 1280x800: margin=40, 7 cols, SMALL_GAP=14, card = 159x89, 5 rows = 35 cards.
                let (w, h): (f64, f64) = (1280.0, 800.0);
                let margin = 40.0;
                let cols = 7usize;
                let rows = 5usize;
                let gap = 14.0;
                let card_w = ((w - 2.0 * margin - 6.0 * gap) / 7.0).floor(); // 159.0
                let card_h = (card_w * 9.0 / 16.0).round(); // 89.0
                let top = 178.0; // BAR (68) + HEADER (66) + HEAD (44)
                let mut targets = Vec::with_capacity(cols * rows);
                for r in 0..rows {
                    for c in 0..cols {
                        let id = (r * cols + c + 1) as u64;
                        let x = margin + c as f64 * (card_w + gap);
                        let y = top + r as f64 * (card_h + gap);
                        targets.push(Target { id, bounds: Rect::new(x, y, card_w, card_h), ..Default::default() });
                    }
                }
                Self { kind, viewport_w: w, viewport_h: h, cols, rows, card_w, card_h, gap_x: gap, gap_y: gap, targets }
            }
            LayoutKind::DetailSheet3Col => {
                // `detail.rs` / `person.rs` @ 1280x800: centered sheet 717x696, SHEET_INSET=28, 3 cols, SMALL_GAP=14.
                let (w, h): (f64, f64) = (1280.0, 800.0);
                let sheet_w = (w * 0.56).clamp(680.0, 960.0).round(); // 717.0
                let sheet_left = (w - sheet_w) * 0.5;
                let room = sheet_w - 56.0;
                let cols = 3usize;
                let rows = 4usize;
                let gap = 14.0;
                let card_w = ((room - 2.0 * gap) / 3.0).floor(); // 211.0
                let card_h = (card_w * 9.0 / 16.0).round(); // 119.0
                let top = 210.0;
                let mut targets = Vec::with_capacity(cols * rows);
                for r in 0..rows {
                    for c in 0..cols {
                        let id = (r * cols + c + 1) as u64;
                        let x = sheet_left + 28.0 + c as f64 * (card_w + gap);
                        let y = top + r as f64 * (card_h + gap);
                        targets.push(Target { id, bounds: Rect::new(x, y, card_w, card_h), ..Default::default() });
                    }
                }
                Self { kind, viewport_w: w, viewport_h: h, cols, rows, card_w, card_h, gap_x: gap, gap_y: gap, targets }
            }
        }
    }

    fn grid_of(kind: LayoutKind, w: f64, h: f64, col_delta: isize, top: f64, rows: usize) -> Self {
        let margin = if w < 900.0 { 24.0 } else { 40.0 };
        let base_cols: usize = if w < 1000.0 {
            3
        } else if w < 1560.0 {
            4
        } else if w < 2000.0 {
            5
        } else if w < 2600.0 {
            6
        } else {
            7
        };
        let cols = base_cols.saturating_add_signed(col_delta).max(2);
        let gap = 20.0;
        let room = w - 2.0 * margin - gap * (cols - 1) as f64;
        let card_w = (room / cols as f64).floor();
        let card_h = (card_w * 9.0 / 16.0).round();
        let mut targets = Vec::with_capacity(cols * rows);
        for r in 0..rows {
            for c in 0..cols {
                let id = (r * cols + c + 1) as u64;
                let x = margin + c as f64 * (card_w + gap);
                let y = top + r as f64 * (card_h + gap);
                if y + card_h <= h + 40.0 {
                    targets.push(Target { id, bounds: Rect::new(x, y, card_w, card_h), ..Default::default() });
                }
            }
        }
        Self { kind, viewport_w: w, viewport_h: h, cols, rows, card_w, card_h, gap_x: gap, gap_y: gap, targets }
    }

    /// Shift all targets vertically by `dy` (for scroll-under-cursor simulation), flagging newly revealed cards.
    pub fn shifted(&self, dy: f64, newly_revealed: bool) -> Vec<Target> {
        self.targets
            .iter()
            .map(|t| Target {
                bounds: Rect::new(t.bounds.x, t.bounds.y + dy, t.bounds.w, t.bounds.h),
                newly_revealed,
                ..*t
            })
            .collect()
    }
}

/// 60-card dense layout for the `K = 60` per-event latency benchmark.
#[allow(dead_code)]
pub fn perf_grid_60() -> Vec<Target> {
    let mut out = Vec::with_capacity(60);
    for r in 0..6 {
        for c in 0..10 {
            let id = (r * 10 + c + 1) as u64;
            out.push(Target {
                id,
                bounds: Rect::new(40.0 + c as f64 * 184.0, 96.0 + r as f64 * 150.0, 170.0, 134.0),
                ..Default::default()
            });
        }
    }
    out
}
