//! Walks a layer tree and writes down the draws that show it. Everything is measured in the window's
//! physical pixels, whatever surface a draw goes to.

use crate::Below;
use crate::color::Color;
use crate::color::ColorMatrix;
use crate::field::{CORNER_REACH, ElementRow, Field, FieldInput, HighlightInput, circular_blend, linear};
use crate::filter::Filter;
use crate::geometry::{Affine, CornerRadii, Point, Rect, Size, point, rect};
use crate::glass::{
    BlurRadii, ChainLayout, ForegroundInputs, ForegroundUniforms, GlassDraw, GlassExtension, GlassInputs,
    GlassUniforms, ShapeSpace, SourceSpace, chain_layout, pack, pack_foreground, place_element, place_lit_element,
};
use crate::layer::{
    BackdropLayer, Capture, CompositingMode, Contents, CornerCurve, Dust, Glyph, Highlight, ImageData, Layer,
    LayerRole, PortalLayer, SdfEffect, SdfLayer, ShadowPlacement,
};
use std::rc::Rc;
use uiui_shaders::{self as shaders, Program};

/// Whole pixels, right and bottom not included.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Area {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Area {
    /// Every pixel a rectangle touches.
    pub fn around(rect: Rect) -> Self {
        // An edge a rounding error past a pixel does not count as touching it.
        const SLACK: f64 = 1e-3;
        Self {
            left: (rect.min_x() + SLACK).floor() as i32,
            top: (rect.min_y() + SLACK).floor() as i32,
            right: (rect.max_x() - SLACK).ceil() as i32,
            bottom: (rect.max_y() - SLACK).ceil() as i32,
        }
    }

    pub fn width(self) -> u32 {
        (self.right - self.left).max(0) as u32
    }

    pub fn height(self) -> u32 {
        (self.bottom - self.top).max(0) as u32
    }

    pub fn is_empty(self) -> bool {
        self.right <= self.left || self.bottom <= self.top
    }

    pub fn outset(self, by: i32) -> Self {
        Self { left: self.left - by, top: self.top - by, right: self.right + by, bottom: self.bottom + by }
    }

    pub fn intersection(self, other: Self) -> Self {
        Self {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        }
    }

    pub fn union(self, other: Self) -> Self {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return self;
        }
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    fn rect(self) -> Rect {
        Rect::from_edges(self.left.into(), self.top.into(), self.right.into(), self.bottom.into())
    }

    fn edges(self) -> [f32; 4] {
        [self.left as f32, self.top as f32, self.right as f32, self.bottom as f32]
    }

    fn origin(self) -> [f32; 2] {
        [self.left as f32, self.top as f32]
    }

    /// The middle of `self` that lies in `inside`, and what is left around it. Nothing when the middle is
    /// too small to be worth draws of its own.
    fn split(self, inside: Self) -> Option<(Self, [Self; 4])> {
        const WORTH: u32 = 40_000;
        let middle = self.intersection(inside);
        if middle.is_empty() || middle.width() * middle.height() < WORTH {
            return None;
        }
        let rows = Self { top: middle.top, bottom: middle.bottom, ..self };
        let around = [
            Self { bottom: middle.top, ..self },
            Self { right: middle.left, ..rows },
            Self { left: middle.right, ..rows },
            Self { top: middle.bottom, ..self },
        ];
        Some((middle, around))
    }

    /// The same pixels counted from `self`'s corner.
    fn own_edges(self) -> [f32; 4] {
        [0.0, 0.0, self.width() as f32, self.height() as f32]
    }
}

/// Data a shader reads as it lies in memory.
///
/// # Safety
/// The type is `repr(C)`, made of 32-bit numbers only and at most 512 bytes long.
unsafe trait Words: Copy {}

// SAFETY: all of them are `repr(C)` structs or arrays of 32-bit numbers, and `slot` checks the length.
unsafe impl Words for FieldInput {}
unsafe impl Words for HighlightInput {}
unsafe impl Words for GlassUniforms {}
unsafe impl Words for GlassExtension {}
unsafe impl Words for GlassDraw {}
unsafe impl Words for ForegroundUniforms {}
unsafe impl Words for SurfaceInput {}
unsafe impl Words for DownsampleInput {}
unsafe impl Words for MirrorInput {}
unsafe impl Words for DisplacementInput {}
unsafe impl Words for ColorMatrixInput {}
unsafe impl Words for DustInput {}
unsafe impl<const N: usize> Words for [f32; N] {}
unsafe impl<const N: usize> Words for [u32; N] {}

pub(crate) const SLOT_WORDS: usize = 128;
pub(crate) type Slot = [u32; SLOT_WORDS];

/// An instance of `Shape.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct ShapeInstance {
    rect: [f32; 4],
    matrix: [f32; 4],
    offset: [f32; 2],
    outset: [f32; 2],
    radii: [f32; 4],
    blend_x: [f32; 4],
    blend_y: [f32; 4],
    color: [f32; 4],
    end_color: [f32; 4],
    source: [f32; 4],
    parameters: [f32; 4],
    kind: u32,
    continuous: u32,
    first_clip: u32,
    clip_count: u32,
    part: [f32; 4],
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ShapeKind {
    Fill = 0,
    Shadow = 1,
    Mask = 2,
    Image = 3,
    Gradient = 4,
    Template = 5,
    Emoji = 6,
    InnerShadow = 7,
}

/// A row of `Clip.wgsl`'s table.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct ClipRow {
    matrix: [f32; 4],
    offset: [f32; 2],
    half_size: [f32; 2],
    radii: [f32; 4],
    blend_x: [f32; 4],
    blend_y: [f32; 4],
    continuous: u32,
    padding: [u32; 3],
}

/// `SurfaceTypes.wgsl`'s quad.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct SurfaceInput {
    rect: [f32; 4],
    origin: [f32; 2],
    second_origin: [f32; 2],
    limits: [f32; 4],
    second_limits: [f32; 4],
    color: [f32; 4],
    red: [f32; 4],
    green: [f32; 4],
    blue: [f32; 4],
    alpha: [f32; 4],
    bias: [f32; 4],
    clamp_limit: f32,
    preserves_hue: u32,
    first_clip: u32,
    clip_count: u32,
    masking: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct DownsampleInput {
    scale: [f32; 2],
    offset: [f32; 2],
    limits: [f32; 4],
    taps: [[f32; 4]; 4],
    count: u32,
}

/// IPR's `InputRegion`: which part of a texture covers which pixels.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct Region {
    atlas_rect: [f32; 4],
    sample_rect: [f32; 4],
    frame_min: [f32; 2],
    frame_max: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct MirrorInput {
    input: Region,
    origin: [f32; 2],
    clamp_min: [f32; 2],
    clamp_max: [f32; 2],
    width: u32,
    height: u32,
    skips_base: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct DisplacementInput {
    input: Region,
    map: Region,
    amount: [f32; 2],
    has_map: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct ColorMatrixInput {
    input: Region,
    columns: [[f32; 4]; 5],
    color: [f32; 4],
    operation: u32,
}

/// `Dust.wgsl`'s own.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct DustInput {
    origin: [f32; 2],
    size: [f32; 2],
    scale: f32,
    grain: f32,
    columns: u32,
    seed: u32,
    age: f32,
    opacity: f32,
    first_clip: u32,
    clip_count: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Format {
    /// What the window itself holds.
    Color,
    /// A blurred picture with its smaller levels, written by compute shaders.
    Chain,
    /// Distances and directions.
    Field,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Surface {
    pub format: Format,
    pub size: [u32; 2],
    pub levels: u32,
    /// The slot that tells shaders which pixels it holds.
    pub target: u32,
}

/// An index into [`Frame::surfaces`].
pub(crate) type SurfaceId = usize;
pub(crate) const WINDOW: SurfaceId = 0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Blend {
    Replace,
    Mode(CompositingMode),
    /// Below what is there.
    Under,
}

#[derive(Clone, Debug)]
pub(crate) enum Texture {
    None,
    Atlas(gpui::AtlasTextureId),
    Image(Rc<ImageData>),
    Capture(Rc<Capture>),
}

impl Texture {
    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Atlas(a), Self::Atlas(b)) => a == b,
            (Self::Image(a), Self::Image(b)) => Rc::ptr_eq(a, b),
            (Self::Capture(a), Self::Capture(b)) => Rc::ptr_eq(a, b),
            _ => false,
        }
    }
}

/// Small inline list with no heap allocation for shader bindings per quad.
#[derive(Clone, Copy, Debug)]
pub(crate) struct InlineList<T: Copy + Default, const N: usize> {
    items: [T; N],
    len: u8,
}

impl<T: Copy + Default, const N: usize> Default for InlineList<T, N> {
    fn default() -> Self {
        Self { items: [T::default(); N], len: 0 }
    }
}

impl<T: Copy + Default, const N: usize> InlineList<T, N> {
    pub fn push(&mut self, value: T) {
        self.items[self.len as usize] = value;
        self.len += 1;
    }

    pub fn from_iter(iter: impl IntoIterator<Item = T>) -> Self {
        let mut list = Self::default();
        for item in iter {
            list.push(item);
        }
        list
    }
}

impl<T: Copy + Default, const N: usize> std::ops::Deref for InlineList<T, N> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        &self.items[..self.len as usize]
    }
}

pub(crate) struct Quad {
    pub target: SurfaceId,
    pub program: &'static Program,
    pub blend: Blend,
    /// The slot of the [`SurfaceInput`] that places the quad.
    pub place: u32,
    /// Registers of the pixel shader and what they hold.
    pub textures: InlineList<(u32, SurfaceId), 2>,
    pub slots: InlineList<(u32, u32), 3>,
    /// The pixels it covers.
    pub area: Area,
}

pub(crate) enum Command {
    Clear(SurfaceId),
    /// Copies pixels of the window to the corner of a surface.
    Copy {
        from: Area,
        to: SurfaceId,
    },
    /// Puts what [`Frame::below`] shows at `area` under what a surface holds.
    Below {
        to: SurfaceId,
        // Only a film on Windows is below the window.
        #[cfg_attr(not(windows), allow(dead_code))]
        place: u32,
    },
    Shapes {
        target: SurfaceId,
        first: u32,
        count: u32,
        texture: Texture,
        blend: Blend,
        /// No pixel is near an edge or a clip.
        is_inside: bool,
        /// The pixels they cover.
        area: Area,
    },
    Quad(Quad),
    Dust {
        target: SurfaceId,
        picture: Rc<Capture>,
        /// The slot of the [`DustInput`].
        place: u32,
        /// How many grains there are.
        count: u32,
        blend: Blend,
        /// The pixels they can be at.
        area: Area,
    },
    /// Fills every level of `output`: the first from `source`, the others from the one before.
    Chain {
        source: SurfaceId,
        output: SurfaceId,
        mirror: u32,
        size: [u32; 2],
        levels: Vec<(u32, [u32; 2])>,
    },
}

/// The draws of one frame and the data they read.
#[derive(Default)]
pub(crate) struct Frame {
    pub shapes: Vec<ShapeInstance>,
    pub clips: Vec<ClipRow>,
    pub elements: Vec<ElementRow>,
    pub slots: Vec<Slot>,
    pub surfaces: Vec<Surface>,
    pub commands: Vec<Command>,
    pub below: Option<Rc<dyn Below>>,
    /// Whether some of it shows what is behind it, as glass does.
    pub is_clear: bool,
}

impl Frame {
    fn slot<T: Words>(&mut self, value: T) -> u32 {
        self.slots.push([0; SLOT_WORDS]);
        let index = self.slots.len() - 1;
        self.write(index as u32, value);
        index as u32
    }

    fn write<T: Words>(&mut self, slot: u32, value: T) {
        const { assert!(size_of::<T>() <= size_of::<Slot>() && align_of::<T>() == 4) };
        // SAFETY: `Words` promises plain 32-bit numbers, and they fit into the slot.
        unsafe { self.slots[slot as usize].as_mut_ptr().cast::<T>().write(value) };
    }

    fn surface(&mut self, format: Format, origin: [f32; 2], size: [u32; 2], levels: u32) -> SurfaceId {
        let target = self.slot([0u32; 4]);
        self.surfaces.push(Surface { format, size: [1, 1], levels, target });
        let id = self.surfaces.len() - 1;
        self.place_surface(id, origin, size);
        id
    }

    fn place_surface(&mut self, id: SurfaceId, origin: [f32; 2], size: [u32; 2]) {
        /// Sizes are rounded up, so a shape that grows does not need a new texture on every frame.
        const STEP: u32 = 64;
        let size = match self.surfaces[id].format {
            Format::Chain => size,
            _ => size.map(|side| side.max(1).next_multiple_of(STEP)),
        };
        self.surfaces[id].size = size;
        let target = self.surfaces[id].target;
        self.write(target, [origin[0], origin[1], size[0] as f32, size[1] as f32]);
    }

    /// Everything the frame reads or draws on in the window.
    pub fn touched(&self) -> Area {
        let areas = self.commands.iter().flat_map(|command| [command.seen(), command.drawn()]);
        areas.flatten().fold(Area::default(), Area::union)
    }

    /// The part of a surface's texture that is in use, in parts of the texture.
    fn used(&self, id: SurfaceId, size: [u32; 2]) -> [f32; 4] {
        let full = self.surfaces[id].size;
        [0.0, 0.0, size[0] as f32 / full[0] as f32, size[1] as f32 / full[1] as f32]
    }

    fn region(&self, picture: Picture) -> Region {
        let used = self.used(picture.surface, picture.size);
        let [left, top, right, bottom] = picture.window_rect();
        Region {
            atlas_rect: used,
            sample_rect: used,
            frame_min: [left as f32, top as f32],
            frame_max: [right as f32, bottom as f32],
        }
    }
}

/// Texels that show a part of the window, `scale` of them to a pixel.
#[derive(Clone, Copy, Debug)]
struct Picture {
    surface: SurfaceId,
    /// Where the first texel lies, counted in texels from the window's corner.
    origin: [i32; 2],
    size: [u32; 2],
    scale: f64,
}

impl Picture {
    fn window_rect(self) -> [f64; 4] {
        let [x, y] = self.origin.map(f64::from);
        let [width, height] = self.size.map(f64::from);
        [x / self.scale, y / self.scale, (x + width) / self.scale, (y + height) / self.scale]
    }

    fn texels(self) -> Area {
        let [left, top] = self.origin;
        Area { left, top, right: left + self.size[0] as i32, bottom: top + self.size[1] as i32 }
    }

    fn area(self) -> Area {
        let [left, top, right, bottom] = self.window_rect();
        Area::around(Rect::from_edges(left, top, right, bottom))
    }
}

#[derive(Clone, Copy, Debug)]
struct Clips {
    first: u32,
    count: u32,
    /// Pixels none of them cuts.
    inside: Area,
}

impl Default for Clips {
    fn default() -> Self {
        Self { first: 0, count: 0, inside: EVERYWHERE }
    }
}

const EVERYWHERE: Area = Area { left: i32::MIN, top: i32::MIN, right: i32::MAX, bottom: i32::MAX };

/// Pixels a rounded rectangle covers wholly, as one rectangle: the rows or the columns between its corners.
fn inside(matrix: Affine, bounds: Rect, radii: CornerRadii) -> Area {
    if matrix.b != 0.0 || matrix.c != 0.0 {
        return Area::default();
    }
    let drawn = matrix.bounding_box(bounds);
    let (scale_x, scale_y) = matrix.axis_scales();
    let [top_left, bottom_left, bottom_right, top_right] = radii.values();
    let radius = top_left.max(bottom_left).max(bottom_right).max(top_right) * CORNER_REACH;
    let within = |by_x: f64, by_y: f64| {
        const SLACK: f64 = 1e-3;
        // An edge between two pixels is as soft as a pixel, and one on a pixel's edge is not.
        let low = |edge: f64, by: f64| {
            let edge = edge + by;
            if by == 0.0 && (edge - edge.round()).abs() < SLACK { edge.round() } else { edge.ceil() + 1.0 }
        };
        let high = |edge: f64, by: f64| -low(-edge, by);
        Area {
            left: low(drawn.min_x(), by_x) as i32,
            top: low(drawn.min_y(), by_y) as i32,
            right: high(drawn.max_x(), by_x) as i32,
            bottom: high(drawn.max_y(), by_y) as i32,
        }
    };
    let (rows, columns) = (within(0.0, radius * scale_y), within(radius * scale_x, 0.0));
    let count = |area: Area| u64::from(area.width()) * u64::from(area.height());
    if count(rows) >= count(columns) { rows } else { columns }
}

/// What the layers above a layer decide for it.
#[derive(Clone, Copy)]
struct Place {
    opacity: f64,
    clips: Clips,
    /// Pixels outside of it are not seen.
    cull: Area,
    /// The colour text ends up with when a filter gives it another one than it is drawn in.
    ink: Option<[f32; 4]>,
}

/// About what [`Filter::VibrantColorMatrix`] makes of whatever is drawn, over a grey ground.
fn ink(matrix: &ColorMatrix) -> [f32; 4] {
    let channel = |row: usize| {
        let [red, green, blue, alpha] = matrix.row(row);
        (0.5 * (red + green + blue) + alpha + matrix.0[5 * row + 4]).clamp(0.0, 1.0)
    };
    [channel(0), channel(1), channel(2), 1.0]
}

/// A surface layers are being drawn into.
struct Group {
    surface: Option<SurfaceId>,
    drawn: Area,
    isolated: bool,
    scope: u64,
    /// Slots of draws that read the surface before it was finished, with the area they cover.
    readers: Vec<(u32, Area)>,
}

struct BehindSnap {
    scope: u64,
    area: Area,
    picture: Picture,
}

/// A shape field that was drawn earlier in the frame. Nothing draws over it later.
struct FieldSnap {
    /// Its elements in the frame.
    rows: std::ops::Range<usize>,
    /// The bits of its smoothness and Gaussian radius.
    blur: [u64; 2],
    area: Area,
    surface: SurfaceId,
}

struct CaptureSnap {
    scope: u64,
    area: Area,
    scale_bits: u64,
    source_area: Area,
    picture: Picture,
}

const MAX_SNAP_CACHE: usize = 8;

/// Finds the texels of a glyph: the font size in points, the display scale and the variant for a
/// fraction of a pixel, and how many times finer than the display it is. Returns the tile and where its corner lies from the origin.
pub(crate) type GlyphSource<'a> =
    dyn FnMut(&Glyph, u8, u8) -> Option<(gpui::AtlasTile, gpui::Point<gpui::DevicePixels>)> + 'a;

pub(crate) struct FrameBuilder<'a> {
    frame: Frame,
    groups: Vec<Group>,
    next_scope: u64,
    behind_cache: Vec<BehindSnap>,
    capture_cache: Vec<CaptureSnap>,
    field_cache: Vec<FieldSnap>,
    /// The part of the window that may be read and drawn.
    window: Area,
    /// Physical pixels per point of the display.
    display_scale: f64,
    /// What glass sees below everything, where the window is clear.
    ground: Option<Color>,
    glyphs: &'a mut GlyphSource<'a>,
    /// Layers a portal shows instead of their own place.
    moved: Vec<usize>,
    portals: Vec<usize>,
}

/// How strongly a glass edge above a layer has to reach: blur sigmas kept by the chain.
fn blur_reach(radius: f64) -> f64 {
    2.8 * radius
}

/// Builds the draws of `root`, whose superlayer's points `placement` maps to window pixels.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build<'a>(
    root: &Layer,
    placement: Affine,
    window_size: [u32; 2],
    visible: Area,
    display_scale: f64,
    ground: Option<Color>,
    below: Option<Rc<dyn Below>>,
    root_opacity: f64,
    glyphs: &'a mut GlyphSource<'a>,
) -> Frame {
    let whole = Area { left: 0, top: 0, right: window_size[0] as i32, bottom: window_size[1] as i32 };
    let mut frame = Frame { below, ..Default::default() };
    let target = frame.slot([0.0, 0.0, window_size[0] as f32, window_size[1] as f32]);
    frame.surfaces.push(Surface { format: Format::Color, size: window_size, levels: 1, target });
    let mut builder = FrameBuilder {
        frame,
        groups: Vec::new(),
        next_scope: 1,
        behind_cache: Vec::new(),
        capture_cache: Vec::new(),
        field_cache: Vec::new(),
        window: visible.intersection(whole),
        display_scale,
        ground,
        glyphs,
        moved: Vec::new(),
        portals: Vec::new(),
    };
    builder.find_moved(root);
    let place =
        Place { opacity: root_opacity.clamp(0.0, 1.0), clips: Clips::default(), cull: builder.window, ink: None };
    if !place.cull.is_empty() {
        builder.child(root, placement, place);
    }
    builder.frame
}

impl FrameBuilder<'_> {
    fn find_moved(&mut self, layer: &Layer) {
        if layer.hidden() {
            return;
        }
        if let LayerRole::Portal(portal) = layer.role()
            && portal.hides_source()
            && let Some(source) = portal.source()
        {
            self.moved.push(source.id());
        }
        layer.with_mask(|mask| {
            if let Some(mask) = mask {
                self.find_moved(mask);
            }
        });
        layer.with_sublayers(|sublayers| {
            for sublayer in sublayers {
                self.find_moved(sublayer);
            }
        });
    }

    fn scope(&self) -> u64 {
        self.groups.iter().rev().find(|group| group.isolated).map_or(0, |group| group.scope)
    }

    fn target(&mut self) -> SurfaceId {
        if let Some(group) = self.groups.last() {
            if let Some(surface) = group.surface {
                return surface;
            }
            let surface = self.frame.surface(Format::Color, [0.0, 0.0], [1, 1], 1);
            self.frame.commands.push(Command::Clear(surface));
            self.groups.last_mut().expect("group checked above").surface = Some(surface);
            return surface;
        }
        WINDOW
    }

    /// Notes that something was drawn at `area`.
    fn touch(&mut self, area: Area) {
        if let Some(group) = self.groups.last_mut() {
            group.drawn = group.drawn.union(area);
        }
        if !self.behind_cache.is_empty() || !self.capture_cache.is_empty() {
            let scope = self.scope();
            self.behind_cache.retain(|snap| !(snap.scope == scope && !snap.area.intersection(area).is_empty()));
            self.capture_cache.retain(|snap| !(snap.scope == scope && !snap.source_area.intersection(area).is_empty()));
        }
    }

    /// Draws a layer in its own place.
    fn child(&mut self, layer: &Layer, parent: Affine, place: Place) {
        if layer.hidden() || !layer.draws_in_parent() || self.moved.contains(&layer.id()) {
            return;
        }
        self.layer(layer, parent.after(layer.placement()), place);
    }

    fn layer(&mut self, layer: &Layer, matrix: Affine, place: Place) {
        let opacity = place.opacity * layer.opacity().clamp(0.0, 1.0);
        if opacity <= 0.0 || place.cull.is_empty() || matrix.inverse().is_none() {
            return;
        }
        let place = Place { opacity, ..place };
        let mode = layer.compositing_mode();
        let mask = if layer.has_mask() { layer.mask() } else { None };
        let backdrop = matches!(layer.role(), LayerRole::Backdrop(_));
        let has_filters = !backdrop && layer.has_filters();

        if has_filters {
            let light_vibrancy = layer.with_filters(|filters| match &filters[..] {
                [Filter::VibrantColorMatrix { matrix: colors, clamp_limit, preserves_hue }]
                    if mask.is_none() && mode == CompositingMode::SourceOver =>
                {
                    only_light(layer).map(|(field, light, own)| {
                        let vibrancy =
                            Vibrancy { matrix: *colors, clamp_limit: *clamp_limit, preserves_hue: *preserves_hue };
                        (field, light, own, vibrancy)
                    })
                }
                _ => None,
            });
            if let Some((field, light, own, vibrancy)) = light_vibrancy {
                self.light(&field, light, matrix.after(own), place, Some(vibrancy));
                return;
            }
        }
        let grouped = has_filters
            || mask.is_some()
            || (layer.isolates() && needs_isolation(layer))
            || mode == CompositingMode::DestinationIn
            || (mode != CompositingMode::SourceOver && (backdrop || layer.has_sublayers()))
            || (opacity < 1.0 && drawn_parts(layer, 2) > 1);
        if !grouped {
            self.contents(layer, matrix, place, mode);
            return;
        }

        let (scale_x, scale_y) = matrix.axis_scales();
        let scale = scale_x.max(scale_y);
        let (reach, colored) = if has_filters {
            layer.with_filters(|filters| {
                let reach = filters.iter().map(|filter| filter_reach(filter) * scale).sum::<f64>();
                let colored = filters.iter().find_map(|filter| match filter {
                    Filter::VibrantColorMatrix { matrix, .. } => Some(ink(matrix)),
                    _ => None,
                });
                (reach, colored)
            })
        } else {
            (0.0, None)
        };
        let inner = Place {
            opacity: 1.0,
            clips: Clips::default(),
            cull: place.cull.outset(reach.ceil().min(4096.0) as i32),
            ink: colored.or(place.ink),
        };
        self.open(layer.isolates());
        self.contents(layer, matrix, inner, CompositingMode::SourceOver);
        // A displacement repeats the edge of what it reads, and the group is cropped to what was drawn.
        if has_filters
            && layer.with_filters(|filters| filters.iter().any(|filter| matches!(filter, Filter::Displacement { .. })))
            && let Some(group) = self.groups.last_mut()
            && !group.drawn.is_empty()
        {
            group.drawn = group.drawn.outset(1);
        }
        let Some(mut picture) = self.close() else { return };

        let mut vibrancy = None;
        if has_filters {
            let applied = layer.with_filters(|filters| {
                for filter in filters {
                    if let Filter::VibrantColorMatrix { matrix, clamp_limit, preserves_hue } = filter {
                        vibrancy = Some(Vibrancy {
                            matrix: *matrix,
                            clamp_limit: *clamp_limit,
                            preserves_hue: *preserves_hue,
                        });
                        continue;
                    }
                    match self.filtered(picture, filter, layer, matrix, place.cull) {
                        Some(result) => picture = result,
                        None => return false,
                    }
                }
                true
            });
            if !applied {
                return;
            }
        }
        let mask = match mask {
            Some(mask) => match self.picture_of(&mask, matrix.after(mask.placement()), place.cull) {
                Some(mask) => Some(mask),
                None => return,
            },
            None => None,
        };
        match vibrancy {
            Some(vibrancy) => {
                let coverage = match mask {
                    Some(mask) => {
                        let area = picture.area().intersection(mask.area());
                        if area.is_empty() {
                            return;
                        }
                        let masked = self.new_picture(area);
                        self.surface_quad(masked.surface, picture, Some(mask), area, Blend::Replace, OPAQUE);
                        masked
                    }
                    None => picture,
                };
                self.vibrant(coverage, place, vibrancy);
            }
            None => self.composite(picture, mask, place, mode),
        }
    }

    /// Draws a layer into a surface of its own.
    fn picture_of(&mut self, layer: &Layer, matrix: Affine, cull: Area) -> Option<Picture> {
        self.open(true);
        self.layer(layer, matrix, Place { opacity: 1.0, clips: Clips::default(), cull, ink: None });
        self.close()
    }

    /// The layer's own drawing and its sublayers, on whatever is the target.
    fn contents(&mut self, layer: &Layer, matrix: Affine, place: Place, mode: CompositingMode) {
        match layer.role() {
            LayerRole::Backdrop(backdrop) => return self.backdrop(&backdrop, matrix, place),
            LayerRole::Sdf(field) => {
                if let SdfEffect::KeyFillHighlight(light) = field.effect() {
                    self.light(&field, light, matrix, place, None);
                }
                return;
            }
            LayerRole::SdfElement(_) => return,
            LayerRole::Plain | LayerRole::Portal(_) => {}
        }
        let bounds = layer.bounds();
        let radii = layer.corner_radii();
        let curve = layer.corner_curve();
        let blend = Blend::Mode(mode);
        let shadow = layer.shadow();
        let mut inner_shadow = None;
        if shadow.opacity > 0.0 && shadow.color.alpha > 0.0 {
            let inside = shadow.placement == ShadowPlacement::Inside;
            let (kind, reach, moved) = if inside {
                (ShapeKind::InnerShadow, 0.0, matrix)
            } else {
                let moved = matrix.after(Affine::translation(shadow.offset.x, shadow.offset.y));
                (ShapeKind::Shadow, 3.0 * shadow.radius, moved)
            };
            let punches_out = u32::from(shadow.placement == ShadowPlacement::Around);
            let color = shadow.color.premultiplied(place.opacity * shadow.opacity);
            let draw = ShapeDraw {
                parameters: [
                    shadow.radius.max(1e-3) as f32,
                    punches_out as f32,
                    shadow.offset.x as f32,
                    shadow.offset.y as f32,
                ],
                reach,
                corners: Some((radii, curve)),
                blend,
                ..ShapeDraw::new(kind, bounds, moved, color)
            };
            if inside {
                inner_shadow = Some(draw);
            } else {
                self.shape(draw, place);
            }
        }
        let background = layer.background();
        if background.alpha > 0.0 {
            self.shape(
                ShapeDraw {
                    corners: Some((radii, curve)),
                    blend,
                    ..ShapeDraw::new(ShapeKind::Fill, bounds, matrix, background.premultiplied(place.opacity))
                },
                place,
            );
        }
        if let Some(shadow) = inner_shadow {
            self.shape(shadow, place);
        }
        let has_contents = layer.has_contents();
        let portal = match layer.role() {
            LayerRole::Portal(portal) => Some(portal),
            _ => None,
        };
        if !has_contents && !layer.has_sublayers() && portal.is_none() {
            return;
        }
        let (clips_len, shapes_len, cmds_len) =
            (self.frame.clips.len(), self.frame.shapes.len(), self.frame.commands.len());
        let mut inner = place;
        if layer.masks_to_bounds() {
            let Some(clipped) = self.clipped(place, matrix, bounds, radii, curve) else { return };
            inner = clipped;
        }
        if has_contents {
            layer.with_contents(|contents| self.own_contents(contents, bounds, matrix, inner, blend));
        }
        layer.with_sublayers(|sublayers| {
            for sublayer in sublayers {
                self.child(sublayer, matrix, inner);
            }
        });
        if let Some(portal) = portal {
            self.portal(&portal, matrix, inner);
        }
        if self.frame.shapes.len() == shapes_len && self.frame.commands.len() == cmds_len {
            self.frame.clips.truncate(clips_len);
        }
    }

    fn portal(&mut self, portal: &PortalLayer, matrix: Affine, place: Place) {
        // A portal met again inside its own source would never end.
        if self.portals.contains(&portal.id()) {
            return;
        }
        if let Some(source) = portal.source() {
            self.portals.push(portal.id());
            self.layer(&source, matrix.after(portal.source_placement(&source)), place);
            self.portals.pop();
        }
    }

    fn own_contents(&mut self, contents: &Contents, bounds: Rect, matrix: Affine, place: Place, blend: Blend) {
        match contents {
            Contents::None => {}
            Contents::Image { data, tint } => {
                let source = [0.0, 0.0, data.width as f32, data.height as f32];
                let (kind, color) = match tint {
                    Some(tint) => (ShapeKind::Template, tint.premultiplied(place.opacity)),
                    None => (ShapeKind::Image, [place.opacity as f32; 4]),
                };
                self.shape(
                    ShapeDraw {
                        source,
                        texture: Texture::Image(data.clone()),
                        blend,
                        ..ShapeDraw::new(kind, bounds, matrix, color)
                    },
                    place,
                );
            }
            Contents::Capture(capture) => {
                let [width, height] = capture.size.get().map(|side| side as f32);
                self.shape(
                    ShapeDraw {
                        source: [0.0, 0.0, width, height],
                        texture: Texture::Capture(capture.clone()),
                        blend,
                        ..ShapeDraw::new(ShapeKind::Image, bounds, matrix, [place.opacity as f32; 4])
                    },
                    place,
                );
            }
            Contents::Dust(dust) => self.dust(dust, matrix.bounding_box(bounds).center(), place, blend),
            Contents::Gradient { colors, start, end } => {
                let at = |part: Point| {
                    point(bounds.origin.x + part.x * bounds.size.width, bounds.origin.y + part.y * bounds.size.height)
                };
                let (start, end) = (at(*start), at(*end));
                self.shape(
                    ShapeDraw {
                        source: [start.x as f32, start.y as f32, end.x as f32, end.y as f32],
                        end_color: colors[1].premultiplied(place.opacity),
                        blend,
                        ..ShapeDraw::new(ShapeKind::Gradient, bounds, matrix, colors[0].premultiplied(place.opacity))
                    },
                    place,
                );
            }
            Contents::Text { glyphs, color, fineness } => {
                let color = color.premultiplied(place.opacity);
                for glyph in glyphs.iter() {
                    self.glyph(glyph, matrix, color, *fineness, place, blend);
                }
            }
        }
    }

    /// What is left of a picture whose middle was at `middle`.
    fn dust(&mut self, dust: &Dust, middle: Point, place: Place, blend: Blend) {
        /// The most points a second that a grain goes aside, and that it rises.
        const AWAY: f64 = 50.0;
        const RISES: f64 = 50.0;
        let [width, height] = dust.picture.size.get();
        let (size, scale) = ([width, height].map(f64::from), self.display_scale);
        let origin = [middle.x - size[0] / 2.0, middle.y - size[1] / 2.0].map(f64::round);
        let away = AWAY * dust.age * scale + 1.0;
        let area = Area::around(Rect::from_edges(
            origin[0] - away,
            origin[1] - away - RISES * dust.age * scale,
            origin[0] + size[0] + away,
            origin[1] + size[1] + away,
        ));
        let area = area.intersection(place.cull);
        if area.is_empty() || width == 0 || height == 0 || dust.age >= Dust::LASTS {
            return;
        }
        self.touch(area);
        // A single pixel would be gone as soon as it gets smaller.
        let grain = scale.round().max(2.0) as u32;
        let columns = width.div_ceil(grain);
        let place = self.frame.slot(DustInput {
            origin: origin.map(|v| v as f32),
            size: size.map(|v| v as f32),
            scale: scale as f32,
            grain: grain as f32,
            columns,
            seed: dust.seed,
            age: dust.age.max(0.0) as f32,
            opacity: place.opacity as f32,
            first_clip: place.clips.first,
            clip_count: place.clips.count,
        });
        let target = self.target();
        let count = columns * height.div_ceil(grain);
        self.frame.commands.push(Command::Dust { target, picture: dust.picture.clone(), place, count, blend, area });
    }

    fn glyph(&mut self, glyph: &Glyph, matrix: Affine, color: [f32; 4], fineness: u8, place: Place, blend: Blend) {
        let origin = matrix.apply(glyph.origin);
        // Conservatively cull glyphs well outside the visible clip before hitting the glyph atlas.
        let (sx, sy) = matrix.axis_scales();
        let pad_x = glyph.size * sx * 2.5 + 4.0;
        let pad_y = glyph.size * sy * 2.5 + 4.0;
        let cull = place.cull;
        if origin.x + pad_x < f64::from(cull.left)
            || origin.x - pad_x > f64::from(cull.right)
            || origin.y + pad_y < f64::from(cull.top)
            || origin.y - pad_y > f64::from(cull.bottom)
        {
            return;
        }
        let scale = self.display_scale;
        // Text that is only moved keeps its pixels sharp. Everything else is sampled.
        let upright =
            matrix.b == 0.0 && matrix.c == 0.0 && (matrix.a - scale).abs() < 1e-6 && (matrix.d - scale).abs() < 1e-6;
        let quarter = if upright { (origin.x * 4.0).round() } else { 0.0 };
        let variant = quarter.rem_euclid(4.0) as u8;
        let fineness = if upright { 1 } else { fineness };
        let Some((tile, corner)) = (self.glyphs)(glyph, variant, fineness) else { return };
        let scale = scale * f64::from(fineness);
        let texels = tile.bounds;
        let (left, top) = (texels.origin.x.0 as f32, texels.origin.y.0 as f32);
        let (width, height) = (f64::from(texels.size.width.0), f64::from(texels.size.height.0));
        let corner = point(f64::from(corner.x.0), f64::from(corner.y.0));
        let (rect, matrix) = if upright {
            let at = point((quarter / 4.0).floor() + corner.x, origin.y.round() + corner.y);
            (rect(at.x, at.y, width, height), Affine::IDENTITY)
        } else {
            let at = glyph.origin + point(corner.x / scale, corner.y / scale);
            (rect(at.x, at.y, width / scale, height / scale), matrix)
        };
        let kind = if glyph.is_emoji { ShapeKind::Emoji } else { ShapeKind::Mask };
        self.shape(
            ShapeDraw {
                source: [left, top, left + width as f32, top + height as f32],
                texture: Texture::Atlas(tile.texture_id),
                exact: upright,
                end_color: place.ink.unwrap_or(color),
                blend,
                ..ShapeDraw::new(kind, rect, matrix, color)
            },
            place,
        );
    }

    fn shape(&mut self, draw: ShapeDraw, place: Place) {
        let (scale_x, scale_y) = draw.matrix.axis_scales();
        // Half a pixel more on every side for the soft edge.
        let soft = if draw.exact { 0.0 } else { 1.0 };
        let outset = [draw.reach + soft / scale_x, draw.reach + soft / scale_y];
        let bounds = draw.rect;
        let outer = Rect::from_edges(
            bounds.min_x() - outset[0],
            bounds.min_y() - outset[1],
            bounds.max_x() + outset[0],
            bounds.max_y() + outset[1],
        );
        let area = Area::around(draw.matrix.bounding_box(outer)).intersection(place.cull);
        if area.is_empty() || bounds.is_empty() {
            return;
        }
        self.touch(area);
        let (radii, curve) = draw.corners.unwrap_or((CornerRadii::all(0.0), CornerCurve::Circular));
        let radii = fitted(radii, bounds.size);
        let blends = corner_blends(radii, bounds.size);
        let instance = ShapeInstance {
            rect: [bounds.min_x(), bounds.min_y(), bounds.max_x(), bounds.max_y()].map(|v| v as f32),
            matrix: linear(draw.matrix),
            offset: [draw.matrix.tx as f32, draw.matrix.ty as f32],
            outset: outset.map(|v| v as f32),
            radii: radii.values().map(|v| v as f32),
            blend_x: blends[0],
            blend_y: blends[1],
            color: draw.color,
            end_color: draw.end_color,
            source: draw.source,
            parameters: draw.parameters,
            kind: draw.kind as u32,
            continuous: u32::from(curve == CornerCurve::Continuous),
            first_clip: place.clips.first,
            clip_count: place.clips.count,
            part: area.edges(),
        };
        let is_even = matches!(draw.kind, ShapeKind::Fill | ShapeKind::Image | ShapeKind::Gradient);
        let whole = if is_even { inside(draw.matrix, bounds, radii) } else { Area::default() };
        match area.split(whole.intersection(place.clips.inside)) {
            Some((middle, around)) => {
                self.instance(instance, middle, draw.texture.clone(), draw.blend, true);
                for part in around.into_iter().filter(|part| !part.is_empty()) {
                    self.instance(instance, part, draw.texture.clone(), draw.blend, false);
                }
            }
            None => self.instance(instance, area, draw.texture, draw.blend, false),
        }
    }

    /// Draws the pixels of a shape that lie in `area`, together with the shapes before it where that works.
    fn instance(&mut self, shape: ShapeInstance, area: Area, own: Texture, blend: Blend, is_inside: bool) {
        let index = self.frame.shapes.len() as u32;
        self.frame.shapes.push(ShapeInstance { part: area.edges(), ..shape });
        let target = self.target();
        if let Some(Command::Shapes { target: on, first, count, texture, blend: with, is_inside: of, area: covered }) =
            self.frame.commands.last_mut()
            && (*on, *with, *of) == (target, blend, is_inside)
            && *first + *count == index
        {
            let nothing_yet = matches!(texture, Texture::None);
            if nothing_yet || matches!(own, Texture::None) || texture.same(&own) {
                if nothing_yet {
                    *texture = own;
                }
                *count += 1;
                *covered = covered.union(area);
                return;
            }
        }
        self.frame.commands.push(Command::Shapes {
            target,
            first: index,
            count: 1,
            texture: own,
            blend,
            is_inside,
            area,
        });
    }

    /// Adds a clip to those of `place`. Nothing is left to see when it returns `None`.
    fn clipped(
        &mut self,
        place: Place,
        matrix: Affine,
        bounds: Rect,
        radii: CornerRadii,
        curve: CornerCurve,
    ) -> Option<Place> {
        let cull = place.cull.intersection(Area::around(matrix.bounding_box(bounds)));
        if cull.is_empty() || bounds.is_empty() {
            return None;
        }
        let radii = fitted(radii, bounds.size);
        let whole = inside(matrix, bounds, radii);
        if cull.intersection(whole) == cull {
            return Some(Place { cull, ..place });
        }
        let center = bounds.center();
        let inverse = Affine::translation(-center.x, -center.y).after(matrix.inverse()?);
        let blends = corner_blends(radii, bounds.size);
        let first = self.frame.clips.len() as u32;
        for index in place.clips.first..place.clips.first + place.clips.count {
            self.frame.clips.push(self.frame.clips[index as usize]);
        }
        self.frame.clips.push(ClipRow {
            matrix: linear(inverse),
            offset: [inverse.tx as f32, inverse.ty as f32],
            half_size: [(bounds.size.width * 0.5) as f32, (bounds.size.height * 0.5) as f32],
            radii: radii.values().map(|v| v as f32),
            blend_x: blends[0],
            blend_y: blends[1],
            continuous: u32::from(curve == CornerCurve::Continuous),
            padding: [0; 3],
        });
        let inside = place.clips.inside.intersection(whole);
        Some(Place { clips: Clips { first, count: place.clips.count + 1, inside }, cull, ..place })
    }

    fn open(&mut self, isolated: bool) {
        let scope = if isolated {
            let id = self.next_scope;
            self.next_scope += 1;
            id
        } else {
            self.scope()
        };
        self.groups.push(Group { surface: None, drawn: Area::default(), isolated, scope, readers: Vec::new() });
    }

    /// Ends the group opened last. Nothing is returned when nothing was drawn.
    fn close(&mut self) -> Option<Picture> {
        let group = self.groups.pop().expect("every group is closed once");
        if group.isolated {
            self.behind_cache.retain(|snap| snap.scope != group.scope);
            self.capture_cache.retain(|snap| snap.scope != group.scope);
        }
        let surface = group.surface?;
        let area = group.drawn;
        if area.is_empty() {
            return None;
        }
        let size = [area.width(), area.height()];
        self.frame.place_surface(surface, area.origin(), size);
        for (slot, reader) in group.readers {
            let input = SurfaceInput {
                rect: reader.edges(),
                origin: area.origin(),
                limits: area.own_edges(),
                color: OPAQUE,
                ..Default::default()
            };
            self.frame.write(slot, input);
        }
        Some(Picture { surface, origin: [area.left, area.top], size, scale: 1.0 })
    }

    fn new_picture(&mut self, area: Area) -> Picture {
        let size = [area.width(), area.height()];
        let surface = self.frame.surface(Format::Color, area.origin(), size, 1);
        Picture { surface, origin: [area.left, area.top], size, scale: 1.0 }
    }

    /// The quad that covers `area`, for programs that read nothing else of it.
    fn quad_place(&mut self, area: Area) -> u32 {
        self.frame.slot(SurfaceInput { rect: area.edges(), ..Default::default() })
    }

    fn surface_quad(
        &mut self,
        target: SurfaceId,
        picture: Picture,
        mask: Option<Picture>,
        area: Area,
        blend: Blend,
        color: [f32; 4],
    ) {
        self.surface_quad_clipped(target, picture, mask, area, blend, color, Clips::default());
    }

    fn surface_quad_clipped(
        &mut self,
        target: SurfaceId,
        picture: Picture,
        mask: Option<Picture>,
        area: Area,
        blend: Blend,
        color: [f32; 4],
        clips: Clips,
    ) {
        let edges = |picture: Picture| [0.0, 0.0, picture.size[0] as f32, picture.size[1] as f32];
        let split = area.split(clips.inside).filter(|_| mask.is_none());
        if let Some((middle, around)) = split
            && clips.count > 0
        {
            self.surface_quad_clipped(target, picture, mask, middle, blend, color, Clips::default());
            for part in around.into_iter().filter(|part| !part.is_empty()) {
                self.surface_quad_clipped(
                    target,
                    picture,
                    mask,
                    part,
                    blend,
                    color,
                    Clips { inside: Area::default(), ..clips },
                );
            }
            return;
        }
        let program = match (picture.scale == 1.0, split.is_some()) {
            (true, false) => &shaders::SURFACE_PS,
            (true, true) => &shaders::SURFACE_INSIDE_PS,
            (false, false) => &shaders::ENLARGED_PS,
            (false, true) => &shaders::ENLARGED_INSIDE_PS,
        };
        let place = self.frame.slot(SurfaceInput {
            rect: area.edges(),
            origin: picture.origin.map(|v| v as f32),
            limits: edges(picture),
            second_origin: mask.map_or([picture.scale as f32; 2], |mask| mask.origin.map(|v| v as f32)),
            second_limits: mask.map_or([0.0; 4], edges),
            color,
            masking: mask.is_some().into(),
            first_clip: clips.first,
            clip_count: clips.count,
            ..Default::default()
        });
        let mut textures = InlineList::from_iter([(0, picture.surface)]);
        if let Some(mask) = mask {
            textures.push((1, mask.surface));
        }
        self.frame.commands.push(Command::Quad(Quad {
            target,
            program,
            blend,
            place,
            textures,
            slots: InlineList::from_iter([(3, place)]),
            area,
        }));
    }

    fn composite(&mut self, picture: Picture, mask: Option<Picture>, place: Place, mode: CompositingMode) {
        let mut area = picture.area().intersection(place.cull);
        if mode == CompositingMode::DestinationIn {
            // Where there is no source, nothing of the destination stays.
            area = self.groups.last().map_or(self.window, |group| group.drawn);
        } else if let Some(mask) = mask {
            area = area.intersection(mask.area());
        }
        if area.is_empty() {
            return;
        }
        let target = self.target();
        self.touch(area);
        let color = [place.opacity as f32; 4];
        self.surface_quad_clipped(target, picture, mask, area, Blend::Mode(mode), color, place.clips);
    }

    /// Draws what is behind `coverage` through a colour matrix.
    fn vibrant(&mut self, coverage: Picture, place: Place, vibrancy: Vibrancy) {
        let area = coverage.area().intersection(place.cull).intersection(self.window);
        let Some(behind) = self.behind(area) else { return };
        let input = SurfaceInput {
            second_origin: coverage.origin.map(|v| v as f32),
            second_limits: [0.0, 0.0, coverage.size[0] as f32, coverage.size[1] as f32],
            ..vibrancy.input(area, behind, place)
        };
        let target = self.target();
        self.touch(area);
        let place = self.frame.slot(input);
        self.frame.commands.push(Command::Quad(Quad {
            target,
            program: &shaders::BACKDROP_MATRIX_PS,
            blend: Blend::Mode(CompositingMode::SourceOver),
            place,
            textures: InlineList::from_iter([(0, behind.surface), (1, coverage.surface)]),
            slots: InlineList::from_iter([(3, place)]),
            area,
        }));
    }

    fn put_under(&mut self, target: SurfaceId, area: Area, color: Color) {
        let first = self.frame.shapes.len() as u32;
        self.frame.shapes.push(ShapeInstance {
            rect: [area.left, area.top, area.right, area.bottom].map(|edge| edge as f32),
            matrix: [1.0, 0.0, 0.0, 1.0],
            offset: [0.0; 2],
            // The edge is soft, and lies outside of what is seen.
            outset: [1.0; 2],
            radii: [0.0; 4],
            blend_x: [0.0; 4],
            blend_y: [0.0; 4],
            color: color.premultiplied(1.0),
            end_color: [0.0; 4],
            source: [0.0; 4],
            parameters: [0.0; 4],
            kind: ShapeKind::Fill as u32,
            continuous: 0,
            first_clip: 0,
            clip_count: 0,
            part: area.edges(),
        });
        self.frame.commands.push(Command::Shapes {
            target,
            first,
            count: 1,
            texture: Texture::None,
            blend: Blend::Under,
            is_inside: true,
            area,
        });
    }

    /// What is drawn so far at `area`, in a surface that can be read.
    fn behind(&mut self, area: Area) -> Option<Picture> {
        let area = area.intersection(self.window);
        if area.is_empty() {
            return None;
        }
        let scope = self.scope();
        if let Some(snap) = self.behind_cache.iter().find(|snap| snap.scope == scope && snap.area == area) {
            return Some(snap.picture);
        }
        let picture = self.new_picture(area);
        let start = self.groups.iter().rposition(|group| group.isolated);
        match start {
            Some(_) => self.frame.commands.push(Command::Clear(picture.surface)),
            None => {
                self.frame.commands.push(Command::Copy { from: area, to: picture.surface });
                if let Some(ground) = self.ground {
                    self.put_under(picture.surface, area, ground);
                } else if self.frame.below.is_some() {
                    let second_origin = self.frame.surfaces[WINDOW].size.map(|side| side as f32);
                    let place =
                        self.frame.slot(SurfaceInput { rect: area.edges(), second_origin, ..Default::default() });
                    self.frame.commands.push(Command::Below { to: picture.surface, place });
                }
            }
        }
        for index in start.unwrap_or(0)..self.groups.len() {
            let group = &mut self.groups[index];
            let Some(group_surface) = group.surface else { continue };
            // How large the group gets is not known before it is closed.
            let slot = self.frame.slot(SurfaceInput::default());
            group.readers.push((slot, area));
            self.frame.commands.push(Command::Quad(Quad {
                target: picture.surface,
                program: &shaders::SURFACE_PS,
                blend: Blend::Mode(CompositingMode::SourceOver),
                place: slot,
                textures: InlineList::from_iter([(0, group_surface)]),
                slots: InlineList::from_iter([(3, slot)]),
                area,
            }));
        }
        if self.behind_cache.len() >= MAX_SNAP_CACHE {
            self.behind_cache.remove(0);
        }
        self.behind_cache.push(BehindSnap { scope, area, picture });
        Some(picture)
    }

    /// What is behind `region`, at a lower resolution. `displaced` keeps every texel inside of it.
    fn capture(&mut self, region: Rect, scale: f64, displaced: bool) -> Option<Picture> {
        let region = region.intersection(self.window.rect());
        if region.is_empty() {
            return None;
        }
        let scaled =
            rect(region.min_x() * scale, region.min_y() * scale, region.size.width * scale, region.size.height * scale);
        let area = if displaced {
            let (left, top) = (scaled.min_x().ceil() as i32, scaled.min_y().ceil() as i32);
            Area {
                left,
                top,
                right: (scaled.max_x().floor() as i32).max(left + 1),
                bottom: (scaled.max_y().floor() as i32).max(top + 1),
            }
        } else {
            Area::around(scaled)
        };
        if area.is_empty() {
            return None;
        }
        if scale >= 1.0 {
            return self.behind(area);
        }
        let scope = self.scope();
        let scale_bits = scale.to_bits();
        if let Some(snap) = self
            .capture_cache
            .iter()
            .find(|snap| snap.scope == scope && snap.area == area && snap.scale_bits == scale_bits)
        {
            return Some(snap.picture);
        }
        let taps = if scale >= 0.5 {
            1
        } else if scale >= 0.25 {
            2
        } else {
            4
        };
        let margin = f64::from((0.5 / scale).ceil() as i32 + taps);
        let needed = rect(
            f64::from(area.left) / scale,
            f64::from(area.top) / scale,
            f64::from(area.width()) / scale,
            f64::from(area.height()) / scale,
        );
        let source_area = Area::around(needed.outset(margin));
        let source = self.behind(source_area)?;
        let mut input = DownsampleInput {
            scale: [(1.0 / scale) as f32; 2],
            offset: [
                (f64::from(area.left) / scale - f64::from(source.origin[0])) as f32,
                (f64::from(area.top) / scale - f64::from(source.origin[1])) as f32,
            ],
            limits: [0.0, 0.0, source.size[0] as f32, source.size[1] as f32],
            count: 1,
            ..Default::default()
        };
        if taps == 2 {
            let d = (2.0 - 4.0 * scale).min(1.0).sqrt() as f32;
            input.count = 4;
            input.taps = [[d, d, 0.0, 0.0], [-d, d, 0.0, 0.0], [d, -d, 0.0, 0.0], [-d, -d, 0.0, 0.0]];
        } else if taps == 4 {
            let e = (0.5 + 0.5 * (2.0 - 8.0 * scale).min(1.0).sqrt()) as f32;
            let f = 3.0 * e;
            input.count = 16;
            input.taps = [[e, e, 0.0, 0.0], [e, f, 0.0, 0.0], [f, e, 0.0, 0.0], [f, f, 0.0, 0.0]];
        }
        let size = [area.width(), area.height()];
        // The surface starts at its own corner: the shader wants its texels, not the window's.
        let surface = self.frame.surface(Format::Color, [0.0, 0.0], size, 1);
        let place =
            self.frame.slot(SurfaceInput { rect: [0.0, 0.0, size[0] as f32, size[1] as f32], ..Default::default() });
        let slot = self.frame.slot(input);
        self.frame.commands.push(Command::Quad(Quad {
            target: surface,
            program: &shaders::DOWNSAMPLE_PS,
            blend: Blend::Replace,
            place,
            textures: InlineList::from_iter([(0, source.surface)]),
            slots: InlineList::from_iter([(4, slot)]),
            area,
        }));
        let picture = Picture { surface, origin: [area.left, area.top], size, scale };
        if self.capture_cache.len() >= MAX_SNAP_CACHE {
            self.capture_cache.remove(0);
        }
        self.capture_cache.push(CaptureSnap {
            scope,
            area,
            scale_bits,
            source_area: source_area.intersection(self.window),
            picture,
        });
        Some(picture)
    }

    /// A picture blurred at every width up to the largest radius, in its own texels.
    fn chain(&mut self, picture: Picture, radii: BlurRadii) -> Option<Chain> {
        let size = picture.size.map(f64::from);
        let layout = chain_layout(size, picture.origin.map(f64::from), radii)?;
        let surface = self.frame.surface(Format::Chain, [0.0, 0.0], layout.size, layout.levels);
        let used = self.frame.used(picture.surface, picture.size);
        let edges = picture.size.map(|v| v as f32);
        let mirror = self.frame.slot(MirrorInput {
            input: Region { atlas_rect: used, sample_rect: used, frame_min: [0.0; 2], frame_max: edges },
            origin: layout.origin.map(|v| v as f32),
            clamp_min: [0.0; 2],
            clamp_max: edges.map(|v| v - 1.0),
            width: layout.size[0],
            height: layout.size[1],
            skips_base: layout.skips_base.into(),
        });
        let mut levels = Vec::new();
        for level in 1..layout.levels {
            let size = layout.size.map(|side| (side >> level).max(1));
            let texel = size.map(|side| (1.0 / side as f32).to_bits());
            levels.push((self.frame.slot([texel[0], texel[1], size[0], size[1]]), size));
        }
        self.frame.commands.push(Command::Chain {
            source: picture.surface,
            output: surface,
            mirror,
            size: layout.size,
            levels,
        });
        Some(Chain { surface, layout })
    }

    fn backdrop(&mut self, layer: &BackdropLayer, matrix: Affine, place: Place) {
        self.frame.is_clear = true;
        layer.with_filters(|filters| {
            match filters {
                [Filter::GlassBackground { inputs, shape }] => {
                    return self.glass(layer, matrix, place, GlassStage::Background(inputs), shape);
                }
                [Filter::GlassForeground { inputs, shape }] => {
                    if inputs.is_visible() {
                        self.glass(layer, matrix, place, GlassStage::Foreground(inputs), shape);
                    }
                    return;
                }
                _ => {}
            }
            let (scale_x, scale_y) = matrix.axis_scales();
            let reach = filters.iter().map(filter_reach).sum::<f64>().max(layer.margin()) * scale_x.max(scale_y);
            let seen = place.cull.outset(reach.ceil().min(4096.0) as i32);
            let region = matrix.bounding_box(layer.bounds().outset(layer.margin())).intersection(seen.rect());
            let Some(mut picture) = self.capture(region, layer.scale(), false) else { return };
            // A blur works on the texels there are, everything else on pixels.
            let blurs = matches!(filters.first(), Some(Filter::Blur { .. }));
            let full = Filter::ColorMatrix(ColorMatrix::IDENTITY);
            let (first, others) = filters.split_at(usize::from(blurs));
            for filter in
                first.iter().chain((picture.scale != 1.0 && !others.is_empty()).then_some(&full)).chain(others)
            {
                match self.filtered(picture, filter, layer, matrix, seen) {
                    Some(result) => picture = result,
                    None => return,
                }
            }
            let clipped = self.clipped(place, matrix, layer.bounds(), layer.corner_radii(), layer.corner_curve());
            if let Some(place) = clipped {
                self.composite(picture, None, place, CompositingMode::SourceOver);
            }
        });
    }

    /// Runs one filter. The result has a texel for every pixel.
    fn filtered(
        &mut self,
        picture: Picture,
        filter: &Filter,
        layer: &Layer,
        matrix: Affine,
        seen: Area,
    ) -> Option<Picture> {
        let (scale_x, scale_y) = matrix.axis_scales();
        let input = self.frame.region(picture);
        let whole = picture.area();
        match filter {
            Filter::ColorMatrix(colors) => {
                let columns = std::array::from_fn(|column| std::array::from_fn(|row| colors.0[5 * row + column]));
                /// `kColorOperationMatrix4x4Bias`: over straight colours.
                const STRAIGHT: u32 = 4;
                let slot = self.frame.slot(ColorMatrixInput { input, columns, color: OPAQUE, operation: STRAIGHT });
                self.filter_quad(
                    whole,
                    &shaders::COLOR_MATRIX_PS,
                    InlineList::from_iter([(0, picture.surface)]),
                    (3, slot),
                )
            }
            Filter::Blur { radius } => Some(self.blurred(
                picture,
                [radius * scale_x * picture.scale, radius * scale_y * picture.scale],
                matches!(layer.role(), LayerRole::Backdrop(_)),
                seen,
            )),
            Filter::Displacement { amount, map } => {
                let placement = matrix.after(layer.placement_in_root().inverse()?).after(map.placement_in_root());
                let map = self.displacement_map(map, placement, seen)?;
                let area = map.area().intersection(seen);
                if area.is_empty() {
                    return None;
                }
                let map_region = self.frame.region(map);
                let slot = self.frame.slot(DisplacementInput {
                    input,
                    map: map_region,
                    amount: [(amount * scale_x) as f32, (amount * scale_y) as f32],
                    has_map: 1,
                });
                let textures = InlineList::from_iter([(0, picture.surface), (1, map.surface)]);
                self.filter_quad(area, &shaders::DISPLACEMENT_MAP_PS, textures, (7, slot))
            }
            // Glass is only for backdrops, vibrancy is part of compositing.
            Filter::GlassBackground { .. } | Filter::GlassForeground { .. } | Filter::VibrantColorMatrix { .. } => {
                Some(picture)
            }
        }
    }

    /// IPR's `BlurFilter`: a Gaussian over texels, one axis after the other. What is outside of the
    /// picture is empty, or left out of the average where a capture ends.
    fn blurred(&mut self, mut picture: Picture, sigmas: [f64; 2], normalizes_edges: bool, seen: Area) -> Picture {
        for (axis, sigma) in sigmas.into_iter().enumerate() {
            if sigma <= 0.0 {
                continue;
            }
            let reach = blur_reach(sigma).ceil().min(4096.0) as i32;
            let mut area = picture.texels();
            if !normalizes_edges {
                let spread = [reach + 1, 0];
                let grown = Area {
                    left: area.left - spread[axis],
                    right: area.right + spread[axis],
                    top: area.top - spread[1 - axis],
                    bottom: area.bottom + spread[1 - axis],
                };
                // The other axis still reads what is out of sight.
                area = if axis == 0 { grown } else { grown.intersection(seen) };
            }
            let result = Picture { scale: picture.scale, ..self.new_picture(area) };
            let place = self.quad_place(area);
            let mut words = [0u32; 10];
            words[..2].copy_from_slice(&picture.origin.map(|v| (v as f32).to_bits()));
            words[2..4].copy_from_slice(&picture.size.map(|v| (v as f32).to_bits()));
            words[4 + axis] = 1.0f32.to_bits();
            words[6] = (sigma as f32).to_bits();
            words[7] = reach as u32;
            words[8] = normalizes_edges.into();
            let slot = self.frame.slot(words);
            self.frame.commands.push(Command::Quad(Quad {
                target: result.surface,
                program: &shaders::GAUSSIAN_BLUR_PS,
                blend: Blend::Replace,
                place,
                textures: InlineList::from_iter([(0, picture.surface)]),
                slots: InlineList::from_iter([(6, slot)]),
                area,
            }));
            picture = result;
        }
        picture
    }

    fn filter_quad(
        &mut self,
        area: Area,
        program: &'static Program,
        textures: InlineList<(u32, SurfaceId), 2>,
        slot: (u32, u32),
    ) -> Option<Picture> {
        let result = self.new_picture(area);
        let place = self.quad_place(area);
        self.frame.commands.push(Command::Quad(Quad {
            target: result.surface,
            program,
            blend: Blend::Replace,
            place,
            textures,
            slots: InlineList::from_iter([slot]),
            area,
        }));
        Some(result)
    }

    fn displacement_map(&mut self, map: &Layer, matrix: Affine, seen: Area) -> Option<Picture> {
        let LayerRole::Sdf(layer) = map.role() else {
            return self.picture_of(map, matrix, seen);
        };
        let SdfEffect::Displacement { height, curvature, angle, mask_offset } = layer.effect() else {
            return None;
        };
        let field = Field::new(&layer);
        let area = field_area(&field, matrix, (-mask_offset).max(0.0)).intersection(seen);
        if area.is_empty() {
            return None;
        }
        let (field_input, texture) = self.field_input(&field, matrix, area)?;
        let size = [area.width(), area.height()];
        let surface = self.frame.surface(Format::Field, area.origin(), size, 1);
        let place = self.quad_place(area);
        let mut words = [0.0f32; 42];
        // SAFETY: a `FieldInput` is 36 words long and made of numbers.
        let field_words: [f32; 36] = unsafe { std::mem::transmute(field_input) };
        words[..36].copy_from_slice(&field_words);
        words[36] = height as f32;
        words[37] = curvature.clamp(0.0, 1.0) as f32;
        words[38] = layer.effect_offset() as f32;
        words[39] = mask_offset as f32;
        words[40] = angle.cos() as f32;
        words[41] = angle.sin() as f32;
        let slot = self.frame.slot(words);
        self.frame.commands.push(Command::Quad(Quad {
            target: surface,
            program: &shaders::DISPLACEMENT_PS,
            blend: Blend::Replace,
            place,
            textures: InlineList::from_iter(texture.map(|texture| (3, texture))),
            slots: InlineList::from_iter([(5, slot)]),
            area,
        }));
        Some(Picture { surface, origin: [area.left, area.top], size, scale: 1.0 })
    }

    /// How a shader gets at a field: computed on the spot, or from a texture of `area`.
    fn field_input(&mut self, field: &Field, matrix: Affine, area: Area) -> Option<(FieldInput, Option<SurfaceId>)> {
        if let Some(element) = field.single() {
            return Some((FieldInput::inline(element, matrix)?, None));
        }
        let (scale_x, scale_y) = matrix.axis_scales();
        let pad = if field.gaussian_radius > 0.0 {
            (blur_reach(field.gaussian_radius) * scale_x.max(scale_y)).ceil() as i32
        } else {
            0
        };
        let tex_area = area.outset(pad);
        let (texture, tex_area) = self.field_texture(field, matrix, tex_area)?;
        let edges = tex_area.own_edges();
        let input = FieldInput {
            atlas_rect: edges,
            sample_rect: edges,
            frame_min: tex_area.origin(),
            frame_max: [tex_area.right as f32, tex_area.bottom as f32],
            present: 1,
            ..Default::default()
        };
        Some((input, Some(texture)))
    }

    /// Draws a field, or finds one that this frame has already: a glass, what it bends and its lit edge all read
    /// the same shape. Comes with the pixels the texture is of, which are at least `area`.
    fn field_texture(&mut self, field: &Field, matrix: Affine, area: Area) -> Option<(SurfaceId, Area)> {
        let first = self.frame.elements.len();
        self.frame.elements.extend(field.elements.iter().filter_map(|e| ElementRow::new(e, matrix)));
        let count = self.frame.elements.len() - first;
        if count == 0 {
            return None;
        }
        let blur = [field.smoothness, field.gaussian_radius].map(f64::to_bits);
        let rows = &self.frame.elements[first..];
        let known = self.field_cache.iter().find(|snap| {
            snap.blur == blur
                && snap.area.intersection(area) == area
                && snap.rows.len() == count
                && self.frame.elements[snap.rows.clone()].iter().zip(rows).all(|(known, row)| known.covers(row))
        });
        if let Some(snap) = known {
            let found = (snap.surface, snap.area);
            self.frame.elements.truncate(first);
            return Some(found);
        }
        let surface = self.new_field_texture(field, matrix, area, first as u32, count as u32);
        self.field_cache.push(FieldSnap { rows: first..first + count, blur, area, surface });
        Some((surface, area))
    }

    fn new_field_texture(&mut self, field: &Field, matrix: Affine, area: Area, first: u32, count: u32) -> SurfaceId {
        let size = [area.width(), area.height()];
        let place = self.quad_place(area);
        let pass = |builder: &mut Self, program, source: Option<SurfaceId>, slot: Option<(u32, u32)>| {
            let surface = builder.frame.surface(Format::Field, area.origin(), size, 1);
            builder.frame.commands.push(Command::Quad(Quad {
                target: surface,
                program,
                blend: Blend::Replace,
                place,
                textures: InlineList::from_iter(source.map(|source| (0, source))),
                slots: InlineList::from_iter(slot),
                area,
            }));
            surface
        };
        let drawn = self.frame.slot([first, count, (field.smoothness as f32).to_bits()]);
        let mut surface = pass(self, &shaders::FIELD_PS, None, Some((3, drawn)));
        let (scale_x, scale_y) = matrix.axis_scales();
        let sigmas = [field.gaussian_radius * scale_x, field.gaussian_radius * scale_y];
        if sigmas[0] <= 0.05 {
            return surface;
        }
        let full = self.frame.surfaces[surface].size;
        for (axis, sigma) in sigmas.into_iter().enumerate() {
            let mut step = [0.0f32; 2];
            step[axis] = 1.0 / full[axis] as f32;
            let radius = (crate::field::GAUSSIAN_REACH * sigma).ceil() as u32;
            let slot = self.frame.slot([step[0].to_bits(), step[1].to_bits(), (sigma as f32).to_bits(), radius]);
            surface = pass(self, &shaders::FIELD_BLUR_PS, Some(surface), Some((5, slot)));
        }
        pass(self, &shaders::FIELD_RESOLVE_PS, Some(surface), None)
    }

    /// The lit edge of a field, over what is there or changing its colours.
    fn light(&mut self, layer: &SdfLayer, light: Highlight, matrix: Affine, place: Place, vibrancy: Option<Vibrancy>) {
        let field = Field::new(layer);
        let area = field_area(&field, matrix, (-layer.effect_offset()).max(0.0))
            .intersection(place.cull)
            .intersection(self.window);
        if area.is_empty() || light.amount <= 0.0 {
            return;
        }
        let Some((input, texture)) = self.field_input(&field, matrix, area) else { return };
        let behind = match vibrancy {
            Some(_) => self.behind(area),
            None => None,
        };
        let surface_input = match (vibrancy, behind) {
            (Some(vibrancy), Some(behind)) => vibrancy.input(area, behind, place),
            _ => SurfaceInput {
                rect: area.edges(),
                color: [place.opacity as f32; 4],
                first_clip: place.clips.first,
                clip_count: place.clips.count,
                ..Default::default()
            },
        };
        let slot = self.frame.slot(HighlightInput::new(&light, input, layer.effect_offset(), field.is_uneven()));
        let quad = self.frame.slot(surface_input);
        let target = self.target();
        self.touch(area);
        let mut textures = InlineList::from_iter(texture.map(|texture| (5, texture)));
        if let Some(behind) = behind {
            textures.push((0, behind.surface));
        }
        self.frame.commands.push(Command::Quad(Quad {
            target,
            program: if vibrancy.is_some() { &shaders::HIGHLIGHT_PS } else { &shaders::LIGHT_PS },
            blend: Blend::Mode(CompositingMode::SourceOver),
            place: quad,
            textures,
            slots: InlineList::from_iter([(3, quad), (4, slot)]),
            area,
        }));
    }

    fn glass(&mut self, layer: &BackdropLayer, matrix: Affine, place: Place, stage: GlassStage, shape: &SdfLayer) {
        let Some(from_root) = layer.placement_in_root().inverse() else { return };
        let window = matrix.after(from_root).after(shape.placement_in_root());
        let field = Field::new(shape);
        if field.elements.is_empty() || window.inverse().is_none() {
            return;
        }
        let (scale_x, scale_y) = matrix.axis_scales();
        let largest = scale_x.max(scale_y);
        let mut draw = GlassDraw::default();

        let single = field.single().and_then(|element| {
            let to_window = element.from_window(window)?.inverse()?;
            Some((element, to_window))
        });
        let covered = match single {
            Some((element, to_window)) => {
                let covered = match stage {
                    GlassStage::Background(inputs) => place_lit_element(&mut draw, element, inputs, field.outer),
                    GlassStage::Foreground(_) => place_element(&mut draw, element, 0.0),
                };
                to_window.bounding_box(covered)
            }
            None => matrix.bounding_box(match stage {
                GlassStage::Background(inputs) => inputs.covered(layer.bounds()),
                GlassStage::Foreground(_) => layer.bounds(),
            }),
        };
        let seen = Area::around(covered).intersection(place.cull).intersection(self.window);
        if seen.is_empty() {
            return;
        }

        // What lies further away than the margin is never read.
        let margin = match stage {
            GlassStage::Background(_) => layer.margin(),
            GlassStage::Foreground(inputs) => inputs.outset(),
        };
        let around = seen.outset((margin * largest).ceil().clamp(0.0, 4096.0) as i32);
        let read = matrix.bounding_box(layer.bounds().outset(margin));
        let region = read.intersection(around.rect());
        let Some(picture) = self.capture(region, layer.scale(), true) else { return };
        let radii = match stage {
            GlassStage::Background(inputs) => inputs.blur_radii(),
            GlassStage::Foreground(_) => BlurRadii { smallest: 0.0, largest: 0.0, fill: false },
        };
        let to_texels = largest * picture.scale;
        let radii =
            BlurRadii { smallest: radii.smallest * to_texels, largest: radii.largest * to_texels, fill: radii.fill };
        let (source, per_pixel, size, offset) = match self.chain(picture, radii) {
            Some(chain) => {
                let shrink = if chain.layout.skips_base { 0.5 } else { 1.0 };
                draw.source_clamp = [0.0, 0.0, 1.0, 1.0];
                (chain.surface, picture.scale * shrink, chain.layout.size, chain.layout.origin.map(|v| v * shrink))
            }
            None => {
                let size = self.frame.surfaces[picture.surface].size;
                let [width, height] = size.map(|v| v as f32);
                let [right, bottom] = picture.size.map(|v| v as f32 - 0.5);
                draw.source_clamp = [0.5 / width, 0.5 / height, right / width, bottom / height];
                (picture.surface, picture.scale, size, [0.0; 2])
            }
        };
        let shrink = per_pixel / picture.scale;
        let shift: [f64; 2] = std::array::from_fn(|i| offset[i] - f64::from(picture.origin[i]) * shrink);
        let [width, height] = size.map(f64::from);
        draw.source_map = [
            (per_pixel / width) as f32,
            (per_pixel / height) as f32,
            (shift[0] / width) as f32,
            (shift[1] / height) as f32,
        ];
        draw.source_texture_map = draw.source_map;
        draw.quad = seen.edges();
        draw.edr_scale = 1.0;
        draw.opacity = place.opacity as f32;
        draw.first_clip = place.clips.first;
        draw.clip_count = place.clips.count;

        let source_space = SourceSpace { scale: per_pixel as f32, size: size.map(|side| side as f32) };
        let mut textures = InlineList::from_iter([(0, source)]);
        let space = match single {
            Some((element, _)) => {
                let Some(input) = FieldInput::inline(element, window) else { return };
                draw.field = input;
                ShapeSpace::Element(element.placement)
            }
            None => {
                let shifts = match stage {
                    GlassStage::Background(inputs) => {
                        let shadow = inputs.shadow_offset;
                        shadow.x.abs().max(shadow.y.abs()).max(inputs.ring_offset.abs())
                    }
                    GlassStage::Foreground(_) => 0.0,
                } + blur_reach(field.gaussian_radius);
                let area = seen.outset((shifts * largest).ceil() as i32 + 1);
                let Some((texture, area)) = self.field_texture(&field, window, area) else { return };
                let full = self.frame.surfaces[texture].size.map(|v| v as f32);
                let [left, top] = area.origin();
                draw.shape_map = [1.0 / full[0], 1.0 / full[1], -left / full[0], -top / full[1]];
                draw.shape_clamp = [
                    0.5 / full[0],
                    0.5 / full[1],
                    (area.width() as f32 - 0.5) / full[0],
                    (area.height() as f32 - 0.5) / full[1],
                ];
                textures.push((1, texture));
                ShapeSpace::Texture(full)
            }
        };
        let on_element = matches!(space, ShapeSpace::Element(_));
        let (program, mut slots) = match stage {
            GlassStage::Background(inputs) => {
                let packed = pack(inputs, window, source_space, space);
                let programs = if on_element {
                    &shaders::GLASS_BACKGROUND_ELEMENT_PS
                } else {
                    &shaders::GLASS_BACKGROUND_FIELD_PS
                };
                let slots = InlineList::from_iter([
                    (4, self.frame.slot(packed.uniforms)),
                    (5, self.frame.slot(packed.extension)),
                ]);
                (&programs[packed.variant], slots)
            }
            GlassStage::Foreground(inputs) => {
                // The shader measures a move to the side in heights and one up in widths, so the
                // split of the colours depends on the size of IPR's picture. This is that size.
                let own = [read.size.width, read.size.height].map(|side| (side.ceil() as u32).next_multiple_of(64));
                let to_own: [f32; 2] = std::array::from_fn(|i| source_space.size[i] / own[i] as f32);
                let [x, y, left, top] = draw.source_map;
                draw.source_map = [x * to_own[0], y * to_own[1], left * to_own[0], top * to_own[1]];
                draw.source_texture_map = [1.0 / to_own[0], 1.0 / to_own[1], 0.0, 0.0];
                let own = SourceSpace { size: own.map(|side| side as f32), ..source_space };
                let slots = InlineList::from_iter([(7, self.frame.slot(pack_foreground(inputs, window, own)))]);
                let program = if on_element {
                    &shaders::GLASS_FOREGROUND_ELEMENT_PS
                } else {
                    &shaders::GLASS_FOREGROUND_FIELD_PS
                };
                (program, slots)
            }
        };
        let target = self.target();
        self.touch(seen);
        let quad = self.quad_place(seen);
        slots.push((6, self.frame.slot(draw)));
        self.frame.commands.push(Command::Quad(Quad {
            target,
            program,
            blend: Blend::Mode(CompositingMode::SourceOver),
            place: quad,
            textures,
            slots,
            area: seen,
        }));
    }
}

const OPAQUE: [f32; 4] = [1.0; 4];

/// The two draws of one glass, which read what is behind it in the same way.
#[derive(Clone, Copy)]
enum GlassStage<'a> {
    Background(&'a GlassInputs),
    Foreground(&'a ForegroundInputs),
}

struct Chain {
    surface: SurfaceId,
    layout: ChainLayout,
}

#[derive(Clone, Copy)]
struct Vibrancy {
    matrix: ColorMatrix,
    clamp_limit: f32,
    preserves_hue: bool,
}

impl Vibrancy {
    fn input(self, area: Area, behind: Picture, place: Place) -> SurfaceInput {
        SurfaceInput {
            rect: area.edges(),
            origin: behind.origin.map(|v| v as f32),
            limits: [0.0, 0.0, behind.size[0] as f32, behind.size[1] as f32],
            color: [place.opacity as f32; 4],
            red: self.matrix.row(0),
            green: self.matrix.row(1),
            blue: self.matrix.row(2),
            alpha: self.matrix.row(3),
            bias: self.matrix.bias(),
            clamp_limit: self.clamp_limit,
            preserves_hue: self.preserves_hue.into(),
            first_clip: place.clips.first,
            clip_count: place.clips.count,
            ..Default::default()
        }
    }
}

struct ShapeDraw {
    kind: ShapeKind,
    rect: Rect,
    matrix: Affine,
    color: [f32; 4],
    end_color: [f32; 4],
    source: [f32; 4],
    parameters: [f32; 4],
    /// How far it is drawn past `rect`, in points.
    reach: f64,
    corners: Option<(CornerRadii, CornerCurve)>,
    texture: Texture,
    /// The rectangle lies on whole pixels.
    exact: bool,
    blend: Blend,
}

impl ShapeDraw {
    fn new(kind: ShapeKind, rect: Rect, matrix: Affine, color: [f32; 4]) -> Self {
        Self {
            kind,
            rect,
            matrix,
            color,
            end_color: [0.0; 4],
            source: [0.0; 4],
            parameters: [0.0; 4],
            reach: 0.0,
            corners: None,
            texture: Texture::None,
            exact: false,
            blend: Blend::Mode(CompositingMode::SourceOver),
        }
    }
}

/// How far a filter moves or spreads pixels, in points.
fn filter_reach(filter: &Filter) -> f64 {
    match filter {
        Filter::Blur { radius } => blur_reach(*radius),
        Filter::Displacement { amount, .. } => amount.abs(),
        _ => 0.0,
    }
}

/// The pixels around the shapes of a field, `reach` points further than their edges.
fn field_area(field: &Field, matrix: Affine, reach: f64) -> Area {
    let reach = reach + 0.25 * field.smoothness + 0.5 * field.gaussian_radius;
    let mut area = Rect::default();
    for element in &field.elements {
        let half = element.half_size.map(|v| v / element.scale + reach / element.scale);
        let own = rect(element.center.x - half[0], element.center.y - half[1], 2.0 * half[0], 2.0 * half[1]);
        area = area.union(matrix.after(element.placement).bounding_box(own));
    }
    if area.is_empty() { Area::default() } else { Area::around(area).outset(1) }
}

fn has_rounded_corners(radii: CornerRadii) -> bool {
    radii.top_left > 0.0 || radii.top_right > 0.0 || radii.bottom_left > 0.0 || radii.bottom_right > 0.0
}

/// Whether an `isolates(true)` layer actually needs an offscreen render target.
/// Keeping isolation for rounded clips with >=2 drawn parts preserves corner-AA seam behavior.
fn needs_isolation(layer: &Layer) -> bool {
    if layer.hidden() || layer.opacity() <= 0.0 {
        return false;
    }
    if matches!(layer.role(), LayerRole::Backdrop(_) | LayerRole::Portal(_)) {
        return true;
    }
    if layer.compositing_mode() != CompositingMode::SourceOver {
        return true;
    }
    if layer.with_filters(|filters| filters.iter().any(|f| matches!(f, Filter::VibrantColorMatrix { .. }))) {
        return true;
    }
    if layer.masks_to_bounds() && has_rounded_corners(layer.corner_radii()) && drawn_parts(layer, 2) >= 2 {
        return true;
    }
    layer.with_sublayers(|sublayers| sublayers.iter().any(|sub| sub.draws_in_parent() && needs_isolation(sub)))
}

/// The light a layer consists of, with its place in the layer.
fn only_light(layer: &Layer) -> Option<(SdfLayer, Highlight, Affine)> {
    if let LayerRole::Sdf(field) = layer.role() {
        let SdfEffect::KeyFillHighlight(light) = field.effect() else { return None };
        return Some((field, light, Affine::IDENTITY));
    }
    if !matches!(layer.role(), LayerRole::Plain) || drawn_own(layer) || layer.masks_to_bounds() {
        return None;
    }
    layer.with_sublayers(|sublayers| {
        let [only] = sublayers else { return None };
        if only.hidden() || !only.draws_in_parent() || only.opacity() != 1.0 || only.has_mask() || only.has_filters() {
            return None;
        }
        let (field, light, inner) = only_light(only)?;
        Some((field, light, only.placement().after(inner)))
    })
}

fn drawn_own(layer: &Layer) -> bool {
    layer.background().alpha > 0.0
        || (layer.shadow().opacity > 0.0 && layer.shadow().color.alpha > 0.0)
        || layer.has_contents()
}

/// How many things a layer draws that could overlap, counted up to `limit`.
fn drawn_parts(layer: &Layer, limit: u32) -> u32 {
    if layer.hidden() || layer.opacity() <= 0.0 {
        return 0;
    }
    match layer.role() {
        LayerRole::Backdrop(_) | LayerRole::Sdf(_) => return 1,
        LayerRole::SdfElement(_) => return 0,
        LayerRole::Portal(_) => return limit,
        LayerRole::Plain => {}
    }
    let mut parts = u32::from(layer.background().alpha > 0.0)
        + u32::from(layer.shadow().opacity > 0.0 && layer.shadow().color.alpha > 0.0)
        // Glyphs of one text do not overlap in a way that shows.
        + u32::from(layer.has_contents());
    if parts < limit {
        layer.with_sublayers(|sublayers| {
            for sublayer in sublayers {
                if parts >= limit {
                    break;
                }
                if sublayer.draws_in_parent() {
                    parts += drawn_parts(sublayer, limit - parts);
                }
            }
        });
    }
    parts
}

/// Radii that fit into the sides they share.
fn fitted(radii: CornerRadii, size: Size) -> CornerRadii {
    let ratio = |side: f64, sum: f64| if sum > side && sum > 0.0 { side / sum } else { 1.0 };
    let scale = ratio(size.width, radii.top_left + radii.top_right)
        .min(ratio(size.width, radii.bottom_left + radii.bottom_right))
        .min(ratio(size.height, radii.top_left + radii.bottom_left))
        .min(ratio(size.height, radii.top_right + radii.bottom_right));
    radii.map(|radius| (radius * scale).max(0.0))
}

/// For every corner how circular it is along x and along y.
fn corner_blends(radii: CornerRadii, size: Size) -> [[f32; 4]; 2] {
    let top = circular_blend(size.width, radii.top_left + radii.top_right) as f32;
    let bottom = circular_blend(size.width, radii.bottom_left + radii.bottom_right) as f32;
    let left = circular_blend(size.height, radii.top_left + radii.bottom_left) as f32;
    let right = circular_blend(size.height, radii.top_right + radii.bottom_right) as f32;
    [[top, bottom, bottom, top], [left, left, right, right]]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layer::SdfElementLayer;

    fn draws(root: &Layer) -> Frame {
        let visible = Area { left: 0, top: 0, right: 400, bottom: 300 };
        build(root, Affine::IDENTITY, [400, 300], visible, 1.0, None, None, 1.0, &mut |_, _, _| None)
    }

    fn filled(frame: Rect) -> Layer {
        let layer = Layer::new();
        layer.set_frame(frame);
        layer.set_background(Color::WHITE);
        layer
    }

    #[test]
    fn plain_layers_share_one_draw() {
        let root = Layer::new();
        for index in 0..5 {
            root.add_sublayer(&filled(rect(20.0 * f64::from(index), 0.0, 10.0, 10.0)));
        }
        let frame = draws(&root);
        assert_eq!(frame.shapes.len(), 5);
        assert!(matches!(frame.commands[..], [Command::Shapes { first: 0, count: 5, .. }]));
    }

    #[test]
    fn layers_out_of_sight_are_left_out() {
        let root = Layer::new();
        root.add_sublayer(&filled(rect(500.0, 0.0, 10.0, 10.0)));
        let clip = Layer::new();
        clip.set_frame(rect(0.0, 0.0, 50.0, 50.0));
        clip.set_masks_to_bounds(true);
        clip.add_sublayer(&filled(rect(60.0, 0.0, 10.0, 10.0)));
        root.add_sublayer(&clip);
        assert!(draws(&root).commands.is_empty());
    }

    #[test]
    fn overlapping_parts_fade_together() {
        let faded = filled(rect(10.0, 10.0, 50.0, 50.0));
        faded.set_opacity(0.5);
        assert_eq!(draws(&faded).surfaces.len(), 1, "a single fill needs no surface");
        faded.add_sublayer(&filled(rect(0.0, 0.0, 20.0, 20.0)));
        let frame = draws(&faded);
        assert_eq!(frame.surfaces.len(), 2);
        assert!(matches!(frame.commands.last(), Some(Command::Quad(quad)) if quad.target == WINDOW));
    }

    #[test]
    fn glass_reads_the_window_before_it_draws() {
        let element = SdfElementLayer::new();
        element.set_frame(rect(50.0, 50.0, 100.0, 40.0));
        element.set_corner_radius(20.0);
        let shape = SdfLayer::new();
        shape.set_draws_in_parent(false);
        shape.add_sublayer(&element);
        let backdrop = BackdropLayer::new();
        backdrop.set_frame(rect(50.0, 50.0, 100.0, 40.0));
        backdrop.set_scale(0.5);
        let inputs = GlassInputs { blur_radius: 5.0, blur_opacities: [1.0; 4], ..Default::default() };
        backdrop.set_filters(vec![Filter::GlassBackground { inputs: Box::new(inputs), shape: shape.clone() }]);
        let root = Layer::new();
        root.add_sublayer(&shape);
        root.add_sublayer(&backdrop);
        let frame = draws(&root);
        let [Command::Copy { from, .. }, Command::Quad(shrink), Command::Chain { .. }, Command::Quad(glass)] =
            &frame.commands[..]
        else {
            panic!("copy, shrink, blur, glass")
        };
        assert!(from.left <= 50 && from.right >= 150);
        assert_eq!(shrink.program.name, "DOWNSAMPLE_PS");
        assert_eq!(glass.target, WINDOW);
    }

    /// How often a frame draws a field for two glasses, the second of which is `wider`.
    fn fields_of_two(wider: f64) -> usize {
        let root = Layer::new();
        for more in [0.0, wider] {
            let element = SdfElementLayer::new();
            element.set_frame(rect(0.0, 0.0, 100.0 + more, 40.0));
            element.set_corner_radius(20.0);
            let shape = SdfLayer::new();
            shape.set_frame(rect(50.0, 50.0, 100.0, 40.0));
            shape.set_draws_in_parent(false);
            shape.set_gaussian_radius(4.0);
            shape.add_sublayer(&element);
            let backdrop = BackdropLayer::new();
            backdrop.set_frame(rect(50.0, 50.0, 100.0, 40.0));
            let inputs = GlassInputs { blur_radius: 5.0, blur_opacities: [1.0; 4], ..Default::default() };
            backdrop.set_filters(vec![Filter::GlassBackground { inputs: Box::new(inputs), shape: shape.clone() }]);
            root.add_sublayer(&shape);
            root.add_sublayer(&backdrop);
        }
        let is_field = |command: &&Command| matches!(command, Command::Quad(quad) if quad.program.name == "FIELD_PS");
        draws(&root).commands.iter().filter(is_field).count()
    }

    #[test]
    fn a_shape_is_drawn_once_for_all_that_read_it() {
        assert_eq!(fields_of_two(0.0), 1);
        assert_eq!(fields_of_two(8.0), 2, "another shape is another field");
    }

    #[test]
    fn a_field_stands_in_for_one_that_ends_sooner() {
        let row = ElementRow { grow: 55.0, half_size: [50.0, 20.0], ..Default::default() };
        assert!(ElementRow { grow: 150.0, ..row }.covers(&row));
        assert!(!row.covers(&ElementRow { grow: 150.0, ..row }));
        assert!(!ElementRow { half_size: [51.0, 20.0], ..row }.covers(&row));
    }
}
