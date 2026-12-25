//! The tree of layers a view hierarchy draws with. It mirrors the scene of IPR (MIT, Copyright (c)
//! 2026 ktiays), the renderer UiUi is written against.

use crate::color::Color;
use crate::filter::Filter;
use crate::geometry::{Affine, CornerRadii, Point, Rect, point, rect};
use std::cell::{Cell, Ref, RefCell};
use std::fmt;
use std::ops::Deref;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

static NEXT_IMAGE_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_CAPTURE_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CornerCurve {
    #[default]
    Circular,
    Continuous,
}

/// How a layer's picture is combined with what is below it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CompositingMode {
    #[default]
    SourceOver,
    DestinationOut,
    DestinationIn,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShadowPlacement {
    #[default]
    Below,
    /// Leaves out what the layer itself covers.
    Around,
    /// Falls from the layer's edge onto the layer.
    Inside,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    pub color: Color,
    pub opacity: f64,
    /// The Gaussian's standard deviation, in points.
    pub radius: f64,
    pub offset: Point,
    pub placement: ShadowPlacement,
}

impl Default for Shadow {
    fn default() -> Self {
        Self {
            color: Color::BLACK,
            opacity: 0.0,
            radius: 3.0,
            offset: point(0.0, 0.0),
            placement: ShadowPlacement::Below,
        }
    }
}

/// Premultiplied BGRA pixels, top row first.
pub struct ImageData {
    pub width: u32,
    pub height: u32,
    pixels: RefCell<Vec<u8>>,
    #[cfg_attr(all(target_os = "windows", not(feature = "wgpu")), allow(dead_code))]
    id: u64,
    alive: Arc<AtomicBool>,
}

impl ImageData {
    pub fn new(width: u32, height: u32, pixels: Vec<u8>) -> Self {
        Self {
            width,
            height,
            pixels: RefCell::new(pixels),
            id: NEXT_IMAGE_ID.fetch_add(1, Ordering::Relaxed),
            alive: Arc::new(AtomicBool::new(true)),
        }
    }

    /// Logical BGRA byte size (`4 * width * height`), invariant even after CPU pixels
    /// are released following GPU upload on unified-memory platforms.
    pub fn byte_len(&self) -> usize {
        4usize
            .saturating_mul(self.width as usize)
            .saturating_mul(self.height as usize)
    }

    /// Borrows the CPU pixel buffer (empty once released after GPU upload on macOS).
    pub fn pixels(&self) -> Ref<'_, [u8]> {
        Ref::map(self.pixels.borrow(), Vec::as_slice)
    }

    #[cfg(any(not(target_os = "windows"), feature = "wgpu"))]
    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    #[cfg(any(not(target_os = "windows"), feature = "wgpu"))]
    pub(crate) fn alive_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.alive)
    }

    /// Releases the CPU pixel buffer after it has been uploaded to the GPU.
    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn release_pixels(&self) {
        let mut pixels = self.pixels.borrow_mut();
        if !pixels.is_empty() {
            *pixels = Vec::new();
        }
    }
}

impl Drop for ImageData {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::Release);
    }
}

impl fmt::Debug for ImageData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ImageData({}x{})", self.width, self.height)
    }
}

/// What GPUI painted during [`crate::capture`], for layers to show.
#[derive(Debug)]
pub struct Capture {
    /// In pixels.
    pub(crate) size: Cell<[u32; 2]>,
    #[cfg_attr(all(target_os = "windows", not(feature = "wgpu")), allow(dead_code))]
    id: u64,
    alive: Arc<AtomicBool>,
}

impl Default for Capture {
    fn default() -> Self {
        Self {
            size: Cell::new([0, 0]),
            id: NEXT_CAPTURE_ID.fetch_add(1, Ordering::Relaxed),
            alive: Arc::new(AtomicBool::new(true)),
        }
    }
}

impl Capture {
    #[cfg(any(not(target_os = "windows"), feature = "wgpu"))]
    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    #[cfg(any(not(target_os = "windows"), feature = "wgpu"))]
    pub(crate) fn alive_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.alive)
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::Release);
    }
}

/// A picture that falls to dust, as a message does that is deleted in Telegram.
#[derive(Clone, Debug)]
pub struct Dust {
    pub picture: Rc<Capture>,
    /// How long ago it was whole, in seconds.
    pub age: f64,
    /// Two with different numbers don't fall apart in the same way.
    pub seed: u32,
}

impl Dust {
    /// From here on one sees what is behind it.
    pub const THINS: f64 = 0.4;
    /// Nothing is left of it after so many seconds.
    pub const LASTS: f64 = 2.33;
}

/// One glyph, placed by its baseline origin in the layer's points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glyph {
    pub font: gpui::FontId,
    pub id: gpui::GlyphId,
    pub origin: Point,
    pub size: f64,
    pub is_emoji: bool,
}

#[derive(Clone, Debug, Default)]
pub enum Contents {
    #[default]
    None,
    /// Stretched over the bounds. With a tint only the image's alpha is used.
    Image { data: Rc<ImageData>, tint: Option<Color> },
    /// Stretched over the bounds.
    Capture(Rc<Capture>),
    /// Not stretched. The picture was in the middle of the bounds, and its dust flies beyond them.
    Dust(Dust),
    Text {
        glyphs: Rc<[Glyph]>,
        color: Color,
        /// While the text is scaled or turned, its glyphs are drawn this many times finer than the display.
        fineness: u8,
    },
    /// From the first colour at `start` to the second at `end`, both in parts of the bounds.
    Gradient { colors: [Color; 2], start: Point, end: Point },
}

/// What a shape field is drawn as.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum SdfEffect {
    /// Only read by filters.
    #[default]
    Output,
    /// A map for [`Filter::Displacement`]: the bend of a glass edge `height` points wide.
    Displacement {
        height: f64,
        curvature: f64,
        angle: f64,
        mask_offset: f64,
    },
    KeyFillHighlight(Highlight),
}

/// Two opposite lights along the edge of a shape, each with a wide and faint second lobe.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Highlight {
    pub color: Color,
    pub height: f64,
    pub angle: f64,
    pub spread: f64,
    pub amount: f64,
    pub curvature: f64,
    pub diffuse_height_scale: f64,
    pub diffuse_amount_scale: f64,
    pub diffuse_spread_scale: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SdfOperation {
    #[default]
    Union,
    Subtraction,
}

#[derive(Default)]
struct Backdrop {
    scale: Cell<f64>,
    margin: Cell<f64>,
}

#[derive(Default)]
struct Sdf {
    smoothness: Cell<f64>,
    gaussian_radius: Cell<f64>,
    effect_offset: Cell<f64>,
    effect: Cell<SdfEffect>,
}

#[derive(Default)]
struct SdfElement {
    operation: Cell<SdfOperation>,
    ovalization: Cell<f64>,
}

#[derive(Default)]
struct Portal {
    source: RefCell<Weak<LayerData>>,
    hides_source: Cell<bool>,
    matches_position: Cell<bool>,
    matches_transform: Cell<bool>,
}

enum Kind {
    Plain,
    Backdrop(Backdrop),
    Sdf(Sdf),
    SdfElement(SdfElement),
    Portal(Portal),
}

macro_rules! properties {
    ($($(#[$doc:meta])* $name:ident, $set:ident: $type:ty = $default:expr;)*) => {
        pub struct LayerData {
            kind: Kind,
            superlayer: RefCell<Weak<LayerData>>,
            sublayers: RefCell<Vec<Layer>>,
            mask: RefCell<Option<Layer>>,
            contents: RefCell<Contents>,
            filters: RefCell<Vec<Filter>>,
            $($name: Cell<$type>,)*
        }

        impl Layer {
            fn with_kind(kind: Kind) -> Self {
                Self(Rc::new(LayerData {
                    kind,
                    superlayer: RefCell::default(),
                    sublayers: RefCell::default(),
                    mask: RefCell::default(),
                    contents: RefCell::default(),
                    filters: RefCell::default(),
                    $($name: Cell::new($default),)*
                }))
            }

            $(
                $(#[$doc])*
                pub fn $name(&self) -> $type {
                    self.0.$name.get()
                }

                pub fn $set(&self, value: $type) {
                    store(&self.0.$name, value);
                }
            )*
        }
    };
}

properties! {
    bounds, set_bounds: Rect = rect(0.0, 0.0, 0.0, 0.0);
    /// Where the anchor point lies in the superlayer.
    position, set_position: Point = point(0.0, 0.0);
    /// In parts of the bounds.
    anchor_point, set_anchor_point: Point = point(0.5, 0.5);
    transform, set_transform: Affine = Affine::IDENTITY;
    hidden, set_hidden: bool = false;
    /// Whether the superlayer draws this layer. A layer that is not drawn can still be read by a
    /// filter or a portal.
    draws_in_parent, set_draws_in_parent: bool = true;
    opacity, set_opacity: f64 = 1.0;
    background, set_background: Color = Color::CLEAR;
    corner_radii, set_corner_radii: CornerRadii = CornerRadii::all(0.0);
    corner_curve, set_corner_curve: CornerCurve = CornerCurve::Circular;
    masks_to_bounds, set_masks_to_bounds: bool = false;
    shadow, set_shadow: Shadow = Shadow::default();
    compositing_mode, set_compositing_mode: CompositingMode = CompositingMode::SourceOver;
    /// Draws the layer as a picture of its own, so nothing inside reads what is behind it.
    isolates, set_isolates: bool = false;
}

/// A shared handle to one layer. Clones refer to the same layer.
#[derive(Clone)]
pub struct Layer(Rc<LayerData>);

thread_local! {
    static REVISION: Cell<u64> = const { Cell::new(0) };
}

/// Moves on every change to any layer of this thread, so a host knows whether to draw again.
pub fn revision() -> u64 {
    REVISION.get()
}

fn changed() {
    REVISION.set(REVISION.get() + 1);
}

fn store<T: Copy + PartialEq>(cell: &Cell<T>, value: T) {
    if cell.get() != value {
        cell.set(value);
        changed();
    }
}

impl PartialEq for Layer {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl fmt::Debug for Layer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Layer({:p}, {:?})", Rc::as_ptr(&self.0), self.bounds())
    }
}

impl Default for Layer {
    fn default() -> Self {
        Self::new()
    }
}

/// What a layer is, for the code that draws it.
pub(crate) enum LayerRole {
    Plain,
    Backdrop(BackdropLayer),
    Sdf(SdfLayer),
    SdfElement(SdfElementLayer),
    Portal(PortalLayer),
}

impl Layer {
    pub fn new() -> Self {
        Self::with_kind(Kind::Plain)
    }

    pub(crate) fn role(&self) -> LayerRole {
        match self.0.kind {
            Kind::Plain => LayerRole::Plain,
            Kind::Backdrop(_) => LayerRole::Backdrop(BackdropLayer(self.clone())),
            Kind::Sdf(_) => LayerRole::Sdf(SdfLayer(self.clone())),
            Kind::SdfElement(_) => LayerRole::SdfElement(SdfElementLayer(self.clone())),
            Kind::Portal(_) => LayerRole::Portal(PortalLayer(self.clone())),
        }
    }

    pub(crate) fn id(&self) -> usize {
        Rc::as_ptr(&self.0) as usize
    }

    /// Places the untransformed bounds at `frame` in the superlayer.
    pub fn set_frame(&self, frame: Rect) {
        self.set_bounds(Rect { origin: self.bounds().origin, size: frame.size });
        let anchor = self.anchor_point();
        self.set_position(point(
            frame.origin.x + frame.size.width * anchor.x,
            frame.origin.y + frame.size.height * anchor.y,
        ));
    }

    pub fn set_corner_radius(&self, radius: f64) {
        self.set_corner_radii(CornerRadii::all(radius));
    }

    /// The layer's own points to those of its superlayer.
    pub fn placement(&self) -> Affine {
        self.placement_with(self.position(), self.anchor_point(), self.transform())
    }

    pub(crate) fn placement_with(&self, position: Point, anchor: Point, transform: Affine) -> Affine {
        let bounds = self.bounds();
        Affine::translation(position.x, position.y).after(transform).after(Affine::translation(
            -(bounds.origin.x + bounds.size.width * anchor.x),
            -(bounds.origin.y + bounds.size.height * anchor.y),
        ))
    }

    /// The layer's own points to those of the topmost layer above it.
    pub fn placement_in_root(&self) -> Affine {
        let mut placement = Affine::IDENTITY;
        let mut layer = self.clone();
        while let Some(superlayer) = layer.superlayer() {
            placement = layer.placement().after(placement);
            layer = superlayer;
        }
        placement
    }

    pub fn superlayer(&self) -> Option<Layer> {
        self.0.superlayer.borrow().upgrade().map(Layer)
    }

    pub fn sublayers(&self) -> Vec<Layer> {
        self.0.sublayers.borrow().clone()
    }

    pub(crate) fn with_sublayers<R>(&self, f: impl FnOnce(&[Layer]) -> R) -> R {
        f(&self.0.sublayers.borrow())
    }

    pub(crate) fn has_sublayers(&self) -> bool {
        !self.0.sublayers.borrow().is_empty()
    }

    pub fn add_sublayer(&self, layer: &Layer) {
        self.insert_sublayer(layer, usize::MAX);
    }

    /// `index` counts the sublayers without `layer`; one past the end appends.
    pub fn insert_sublayer(&self, layer: &Layer, index: usize) {
        layer.remove_from_superlayer();
        let mut sublayers = self.0.sublayers.borrow_mut();
        let index = index.min(sublayers.len());
        sublayers.insert(index, layer.clone());
        *layer.0.superlayer.borrow_mut() = Rc::downgrade(&self.0);
        changed();
    }

    pub fn remove_from_superlayer(&self) {
        if let Some(superlayer) = self.superlayer() {
            superlayer.0.sublayers.borrow_mut().retain(|layer| layer != self);
            *self.0.superlayer.borrow_mut() = Weak::new();
            changed();
        }
    }

    pub fn mask(&self) -> Option<Layer> {
        self.0.mask.borrow().clone()
    }

    pub(crate) fn has_mask(&self) -> bool {
        self.0.mask.borrow().is_some()
    }

    pub(crate) fn with_mask<R>(&self, f: impl FnOnce(Option<&Layer>) -> R) -> R {
        f(self.0.mask.borrow().as_ref())
    }

    /// The mask's alpha fades the layer. It is placed in the layer's own points.
    pub fn set_mask(&self, mask: Option<Layer>) {
        if *self.0.mask.borrow() != mask {
            *self.0.mask.borrow_mut() = mask;
            changed();
        }
    }

    pub fn contents(&self) -> Contents {
        self.0.contents.borrow().clone()
    }

    pub(crate) fn has_contents(&self) -> bool {
        !matches!(*self.0.contents.borrow(), Contents::None)
    }

    pub(crate) fn with_contents<R>(&self, f: impl FnOnce(&Contents) -> R) -> R {
        f(&self.0.contents.borrow())
    }

    pub fn set_contents(&self, contents: Contents) {
        *self.0.contents.borrow_mut() = contents;
        changed();
    }

    pub fn filters(&self) -> Vec<Filter> {
        self.0.filters.borrow().clone()
    }

    pub(crate) fn has_filters(&self) -> bool {
        !self.0.filters.borrow().is_empty()
    }

    pub(crate) fn with_filters<R>(&self, f: impl FnOnce(&[Filter]) -> R) -> R {
        f(&self.0.filters.borrow())
    }

    pub fn set_filters(&self, filters: Vec<Filter>) {
        if *self.0.filters.borrow() != filters {
            *self.0.filters.borrow_mut() = filters;
            changed();
        }
    }
}

macro_rules! special_layer {
    ($(#[$doc:meta])* $name:ident, $kind:ident) => {
        $(#[$doc])*
        #[derive(Clone, Debug, PartialEq)]
        pub struct $name(Layer);

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl Deref for $name {
            type Target = Layer;
            fn deref(&self) -> &Layer {
                &self.0
            }
        }

        impl $name {
            fn state(&self) -> &$kind {
                match &self.0.0.kind {
                    Kind::$kind(state) => state,
                    _ => unreachable!("a layer never changes its kind"),
                }
            }
        }
    };
}

special_layer! {
    /// Draws what is behind it, through its filters.
    BackdropLayer, Backdrop
}

impl BackdropLayer {
    pub fn new() -> Self {
        let layer = Self(Layer::with_kind(Kind::Backdrop(Backdrop::default())));
        layer.state().scale.set(1.0);
        layer
    }

    /// The resolution of the captured picture, between 0.01 and 1.
    pub fn scale(&self) -> f64 {
        self.state().scale.get()
    }

    pub fn set_scale(&self, scale: f64) {
        store(&self.state().scale, scale.clamp(0.01, 1.0));
    }

    /// How far past its bounds the layer reads.
    pub fn margin(&self) -> f64 {
        self.state().margin.get()
    }

    pub fn set_margin(&self, margin: f64) {
        store(&self.state().margin, margin);
    }
}

special_layer! {
    /// A field of distances to the shapes of the [`SdfElementLayer`]s inside it.
    SdfLayer, Sdf
}

impl SdfLayer {
    pub fn new() -> Self {
        Self(Layer::with_kind(Kind::Sdf(Sdf::default())))
    }

    /// How far shapes that touch flow into each other, in points.
    pub fn smoothness(&self) -> f64 {
        self.state().smoothness.get()
    }

    pub fn set_smoothness(&self, smoothness: f64) {
        store(&self.state().smoothness, smoothness);
    }

    /// The sigma of the blur over the whole field, in points.
    pub fn gaussian_radius(&self) -> f64 {
        self.state().gaussian_radius.get()
    }

    pub fn set_gaussian_radius(&self, radius: f64) {
        store(&self.state().gaussian_radius, radius.max(0.0));
    }

    /// Added to every distance before the effect reads it.
    pub fn effect_offset(&self) -> f64 {
        self.state().effect_offset.get()
    }

    pub fn set_effect_offset(&self, offset: f64) {
        store(&self.state().effect_offset, offset);
    }

    pub fn effect(&self) -> SdfEffect {
        self.state().effect.get()
    }

    pub fn set_effect(&self, effect: SdfEffect) {
        store(&self.state().effect, effect);
    }
}

special_layer! {
    /// One shape of a field: its bounds with its corners.
    SdfElementLayer, SdfElement
}

impl SdfElementLayer {
    pub fn new() -> Self {
        Self(Layer::with_kind(Kind::SdfElement(SdfElement::default())))
    }

    pub fn operation(&self) -> SdfOperation {
        self.state().operation.get()
    }

    pub fn set_operation(&self, operation: SdfOperation) {
        store(&self.state().operation, operation);
    }

    /// How far the edge's direction turns towards that of an ellipse, from 0 to 1.
    pub fn ovalization(&self) -> f64 {
        self.state().ovalization.get()
    }

    pub fn set_ovalization(&self, ovalization: f64) {
        store(&self.state().ovalization, ovalization);
    }
}

special_layer! {
    /// Draws another layer a second time.
    PortalLayer, Portal
}

impl PortalLayer {
    pub fn new() -> Self {
        Self(Layer::with_kind(Kind::Portal(Portal::default())))
    }

    pub fn source(&self) -> Option<Layer> {
        self.state().source.borrow().upgrade().map(Layer)
    }

    pub fn set_source(&self, source: Option<&Layer>) {
        *self.state().source.borrow_mut() = source.map_or_else(Weak::new, |layer| Rc::downgrade(&layer.0));
        changed();
    }

    /// Whether the source disappears from its own place.
    pub fn hides_source(&self) -> bool {
        self.state().hides_source.get()
    }

    pub fn set_hides_source(&self, hides: bool) {
        store(&self.state().hides_source, hides);
    }

    /// Draws the source where it is instead of in the middle of the portal.
    pub fn matches_position(&self) -> bool {
        self.state().matches_position.get()
    }

    pub fn set_matches_position(&self, matches: bool) {
        store(&self.state().matches_position, matches);
    }

    pub fn matches_transform(&self) -> bool {
        self.state().matches_transform.get()
    }

    pub fn set_matches_transform(&self, matches: bool) {
        store(&self.state().matches_transform, matches);
    }

    /// The source's own points to those of this portal.
    pub(crate) fn source_placement(&self, source: &Layer) -> Affine {
        let (anchor, bounds) = (source.anchor_point(), source.bounds());
        // Where the source lies, seen from the portal. Both can sit anywhere in the tree.
        let drawn = self
            .placement_in_root()
            .inverse()
            .map_or(Affine::IDENTITY, |inverse| inverse.after(source.placement_in_root()));
        let transform = if self.matches_transform() { Affine { tx: 0.0, ty: 0.0, ..drawn } } else { Affine::IDENTITY };
        if self.matches_position() {
            let at =
                point(bounds.origin.x + bounds.size.width * anchor.x, bounds.origin.y + bounds.size.height * anchor.y);
            return source.placement_with(drawn.apply(at), anchor, transform);
        }
        let own = self.bounds().size;
        let own_anchor = self.anchor_point();
        let position = point(own.width * own_anchor.x, own.height * own_anchor.y);
        source.placement_with(position, point(0.5, 0.5), transform)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_places_the_bounds_whatever_the_anchor_is() {
        let layer = Layer::new();
        layer.set_anchor_point(point(0.0, 1.0));
        layer.set_frame(rect(10.0, 20.0, 30.0, 40.0));
        assert_eq!(layer.placement().bounding_box(layer.bounds()), rect(10.0, 20.0, 30.0, 40.0));
    }

    #[test]
    fn adding_a_layer_elsewhere_moves_it() {
        let (first, second, child) = (Layer::new(), Layer::new(), Layer::new());
        first.add_sublayer(&child);
        second.add_sublayer(&child);
        assert!(first.sublayers().is_empty());
        assert_eq!(child.superlayer(), Some(second));
    }

    #[test]
    fn only_real_changes_move_the_revision() {
        let layer = Layer::new();
        layer.set_opacity(0.5);
        let before = revision();
        layer.set_opacity(0.5);
        assert_eq!(revision(), before);
        layer.set_opacity(0.6);
        assert_ne!(revision(), before);
    }

    #[test]
    fn a_matching_portal_draws_its_source_in_place() {
        let root = Layer::new();
        let source = Layer::new();
        source.set_frame(rect(40.0, 50.0, 10.0, 10.0));
        let portal = PortalLayer::new();
        portal.set_frame(rect(5.0, 6.0, 100.0, 100.0));
        portal.set_source(Some(&source));
        portal.set_matches_position(true);
        root.add_sublayer(&source);
        root.add_sublayer(&portal);
        let drawn = portal.placement().after(portal.source_placement(&source));
        assert_eq!(drawn.bounding_box(source.bounds()), rect(40.0, 50.0, 10.0, 10.0));
        portal.set_matches_position(false);
        let drawn = portal.placement().after(portal.source_placement(&source));
        assert_eq!(drawn.bounding_box(source.bounds()), rect(50.0, 51.0, 10.0, 10.0));
    }

    #[test]
    fn image_data_byte_len_survives_release_and_alive_flips_on_drop() {
        let image = ImageData::new(16, 8, vec![255; 16 * 8 * 4]);
        assert_eq!(image.byte_len(), 16 * 8 * 4);
        assert_eq!(image.pixels().len(), 16 * 8 * 4);
        let alive = Arc::clone(&image.alive);
        assert!(alive.load(Ordering::Acquire));

        image.release_pixels();
        assert!(image.pixels().is_empty());
        assert_eq!(image.byte_len(), 16 * 8 * 4);
        assert!(alive.load(Ordering::Acquire));

        drop(image);
        assert!(!alive.load(Ordering::Acquire));
    }

    #[test]
    fn capture_alive_flag_flips_on_drop() {
        let capture = Capture::default();
        let alive = Arc::clone(&capture.alive);
        assert!(alive.load(Ordering::Acquire));
        drop(capture);
        assert!(!alive.load(Ordering::Acquire));
    }
}
