//! Text on layers. GPUI shapes it, a layer draws its glyphs.

use gpui::{FontFeatureTag, FontFeatures, FontWeight, SharedString, TextRun, Window, px};
use std::sync::LazyLock;
use uiui_render::color::Color;
use uiui_render::geometry::point;
use uiui_render::layer::{Contents, Glyph, Layer};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    pub size: f64,
    pub line_height: f64,
    pub weight: FontWeight,
    /// What is added after every letter, in parts of the size. Large text is set tighter.
    pub tracking: f64,
    /// Gives all digits the same width, for numbers that change.
    pub is_tabular: bool,
}

impl TextStyle {
    pub const fn new(size: f64, line_height: f64) -> Self {
        Self { size, line_height, weight: FontWeight::NORMAL, tracking: 0.0, is_tabular: false }
    }

    pub const BODY: Self = Self::new(17.0, 22.0);
    pub const SUBHEADLINE: Self = Self::new(15.0, 20.0);
    pub const FOOTNOTE: Self = Self::new(13.0, 18.0);
    pub const CAPTION: Self = Self::new(12.0, 16.0);

    pub const fn weight(self, weight: FontWeight) -> Self {
        Self { weight, ..self }
    }

    pub const fn tracking(self, tracking: f64) -> Self {
        Self { tracking, ..self }
    }

    pub const fn tabular(self) -> Self {
        Self { is_tabular: true, ..self }
    }
}

/// Gives all digits the same width, for elements of GPUI.
pub fn tabular() -> FontFeatures {
    TABULAR.clone()
}

static TABULAR: LazyLock<FontFeatures> =
    LazyLock::new(|| FontFeatures::new([(FontFeatureTag::expect_valid(*b"tnum"), 1)]));

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Alignment {
    #[default]
    Leading,
    Center,
    Trailing,
}

struct Line {
    /// Placed from the start of the line, on its baseline.
    glyphs: Vec<Glyph>,
    /// The letter each of them begins with.
    signs: Vec<char>,
    width: f64,
    /// How much of that is the space it was broken at.
    tail: f64,
}

/// Text broken into lines.
pub struct Paragraph {
    lines: Vec<Line>,
    line_height: f64,
    ascent: f64,
    descent: f64,
}

impl Paragraph {
    /// Breaks `text` at `width`. What does not fit into `most_lines` ends in an ellipsis. The font
    /// is the one of the element that is being painted.
    pub fn new(text: &SharedString, style: TextStyle, width: f64, most_lines: usize, window: &Window) -> Self {
        Self::build(text, window.text_style().font(), style, width, most_lines, false, window)
    }

    pub(crate) fn new_with_signs(
        text: &SharedString,
        style: TextStyle,
        width: f64,
        most_lines: usize,
        window: &Window,
    ) -> Self {
        Self::build(text, window.text_style().font(), style, width, most_lines, true, window)
    }

    /// A line with its signs in the font of the app, for when no element is being painted.
    pub(crate) fn line_with_signs(text: &SharedString, style: TextStyle, window: &Window) -> Self {
        Self::build(text, crate::font(), style, 1e6, 1, true, window)
    }

    /// The same in a given font, for when no element is being painted.
    pub fn with_font(
        text: &SharedString,
        font: gpui::Font,
        style: TextStyle,
        width: f64,
        most_lines: usize,
        window: &Window,
    ) -> Self {
        Self::build(text, font, style, width, most_lines, false, window)
    }

    fn build(
        text: &SharedString,
        mut font: gpui::Font,
        style: TextStyle,
        width: f64,
        most_lines: usize,
        with_signs: bool,
        window: &Window,
    ) -> Self {
        let mut paragraph = Self { lines: Vec::new(), line_height: style.line_height, ascent: 0.0, descent: 0.0 };
        if text.is_empty() || width <= 0.0 {
            return paragraph;
        }
        font.weight = style.weight;
        if style.is_tabular {
            font.features = TABULAR.clone();
        }
        let system = window.text_system();
        let letter_gap = style.tracking * style.size;
        // GPUI breaks lines without knowing of the gaps. Even wide letters are narrower than 0.8 of the size.
        let (font_size, wrap) = (px(style.size as f32), px((width / (1.0 + style.tracking.min(0.0) / 0.8)) as f32));
        let run = |len| TextRun {
            len,
            font: font.clone(),
            color: gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs = [run(text.len())];
        let (shown, shown_runs) = system.line_wrapper(font, font_size).truncate_wrapped_line(
            text.clone(),
            wrap,
            most_lines,
            "…",
            &runs,
            gpui::TruncateFrom::End,
        );
        // It adds up letters, which are wider alone than they are in a word of Arabic.
        let fits = shown != *text
            && system
                .shape_text(text.clone(), font_size, &runs, Some(wrap), None)
                .is_ok_and(|lines| lines.iter().map(|line| line.row_count()).sum::<usize>() <= most_lines);
        let (shown, shown_runs) = if fits { (text.clone(), runs.as_slice().into()) } else { (shown, shown_runs) };
        let Ok(shaped) = system.shape_text(shown, font_size, &shown_runs, Some(wrap), Some(most_lines)) else {
            return paragraph;
        };
        for line in &shaped {
            paragraph.ascent = f32::from(line.ascent()).into();
            paragraph.descent = f32::from(line.descent()).into();
            for row in line.rows() {
                let start = row.start_x();
                let placed = || row.runs().flat_map(|(font, glyphs)| glyphs.iter().map(move |glyph| (font, glyph)));
                let signs = if with_signs {
                    placed()
                        .map(|(_, glyph)| {
                            line.text.get(glyph.index..).and_then(|rest| rest.chars().next()).unwrap_or(' ')
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                let glyphs: Vec<_> = placed()
                    .enumerate()
                    .map(|(index, (font, glyph))| Glyph {
                        font,
                        id: glyph.id,
                        origin: point(
                            f64::from(f32::from(glyph.position.x - start)) + index as f64 * letter_gap,
                            f32::from(glyph.position.y).into(),
                        ),
                        size: style.size,
                        is_emoji: glyph.is_emoji,
                    })
                    .collect();
                let gaps = glyphs.len().saturating_sub(1) as f64 * letter_gap;
                let width = f64::from(f32::from(row.width())) + gaps;
                let last = placed().last().filter(|(_, glyph)| line.text[glyph.index..].starts_with(' '));
                let tail = last.zip(glyphs.last()).map_or(0.0, |(_, glyph)| width - glyph.origin.x);
                paragraph.lines.push(Line { glyphs, signs, width, tail });
            }
        }
        paragraph
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    pub fn width(&self) -> f64 {
        self.lines.iter().map(|line| line.width).fold(0.0, f64::max)
    }

    /// From the first baseline to the last.
    pub fn drop(&self) -> f64 {
        self.line_height * self.lines.len().saturating_sub(1) as f64
    }

    /// The letters of the first line, one for each of its glyphs.
    pub(crate) fn signs(&self) -> &[char] {
        self.lines.first().map_or(&[], |line| &line.signs)
    }

    pub(crate) fn first_glyphs(&self) -> &[Glyph] {
        self.lines.first().map_or(&[], |line| &line.glyphs)
    }

    pub fn ascent(&self) -> f64 {
        self.ascent
    }

    /// How far the baseline is below the top of a line, which has the text in its middle.
    pub fn baseline_in_line(&self) -> f64 {
        (self.line_height + self.ascent - self.descent) / 2.0
    }

    /// The glyphs with the first baseline at `baseline`, lined up inside of `width` from `x`.
    pub fn glyphs(&self, x: f64, baseline: f64, width: f64, alignment: Alignment) -> Vec<Glyph> {
        let mut placed = Vec::new();
        for (index, line) in self.lines.iter().enumerate() {
            let indent = match alignment {
                Alignment::Leading => 0.0,
                Alignment::Center => (width - line.width) / 2.0,
                Alignment::Trailing => width - line.width + line.tail,
            };
            let start = point(x + indent, baseline + index as f64 * self.line_height);
            placed.extend(line.glyphs.iter().map(|glyph| Glyph { origin: glyph.origin + start, ..*glyph }));
        }
        placed
    }
}

pub fn text_layer(glyphs: Vec<Glyph>, color: Color) -> Layer {
    let layer = Layer::new();
    layer.set_contents(Contents::Text { glyphs: glyphs.into(), color, fineness: 1 });
    layer
}

/// Text that stays sharp while it grows.
pub fn fine_text_layer(glyphs: Vec<Glyph>, color: Color) -> Layer {
    let layer = Layer::new();
    layer.set_contents(Contents::Text { glyphs: glyphs.into(), color, fineness: 2 });
    layer
}
