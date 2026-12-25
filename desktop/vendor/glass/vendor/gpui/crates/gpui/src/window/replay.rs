use crate::scene::{PaintOperation, Primitive};
use crate::text_system::LineLayoutIndex;
use crate::window::frame_records::FrameRecordId;
use crate::{
    AnyElement, App, AvailableSpace, Bounds, ContentMask, EntityId, GlobalElementId, Pixels, Size,
    TextStyle, Window,
};
use gpui_util::collections::FxHashSet;
use std::ops::Range;

struct ViewRecording {
    record: FrameRecordId,
    prepaint_layouts: (u64, Range<LineLayoutIndex>),
    paint_layouts: (u64, Range<LineLayoutIndex>),
    cache_key: ViewCacheKey,
    /// Reads from both phases, restored during prepaint replay so the window stays subscribed.
    accessed_entities: FxHashSet<EntityId>,
}

#[derive(PartialEq)]
struct ViewCacheKey {
    bounds: Bounds<Pixels>,
    content_mask: ContentMask<Pixels>,
    text_style: TextStyle,
    rem_size: Pixels,
    /// Stored as bits so that a NaN opacity still matches itself.
    opacity_bits: u32,
}

/// What an element painted, for [`Window::paint_again`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Painted(FrameRecordId);

impl Window {
    /// Prepaints an element so that what it paints with [`Self::paint_kept`] can be painted once more.
    pub fn prepaint_kept<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> (Painted, R) {
        self.invalidator.debug_assert_prepaint();
        let (record, result) = self.record_prepaint(f);
        (Painted(record), result)
    }

    /// Paints what was prepainted with [`Self::prepaint_kept`] in this frame.
    pub fn paint_kept<R>(&mut self, painted: Painted, f: impl FnOnce(&mut Self) -> R) -> R {
        self.invalidator.debug_assert_paint();
        self.record_paint(painted.0, f)
    }

    /// Paints what an element painted in the frame before, at the same place and without anything
    /// that can be clicked. The element does not have to be there any more. Returns whether that
    /// was still known, which it is for one frame after the element was seen last.
    pub fn paint_again(&mut self, painted: Painted) -> bool {
        self.invalidator.debug_assert_paint();
        if !self.rendered_frame.records.has_output(painted.0) {
            return false;
        }
        let mut operations = std::mem::take(&mut self.rendered_frame.scratch_replay_ops);
        operations.clear();
        self.rendered_frame
            .records
            .copy_output(painted.0, &mut operations);
        for operation in operations.drain(..) {
            match operation {
                // Such a view can only be at one place.
                PaintOperation::Primitive(Primitive::NativeView(_)) => {}
                PaintOperation::Primitive(primitive) => {
                    self.rendered_frame.insert_primitive(primitive)
                }
                PaintOperation::AnimatedSprite(sprite, animation) => self
                    .rendered_frame
                    .insert_animated_sprite(sprite, animation),
                PaintOperation::StartLayer | PaintOperation::FlatLayer(_) => {
                    self.rendered_frame.push_layer()
                }
                PaintOperation::EndLayer => self.rendered_frame.pop_layer(),
                PaintOperation::Child(()) => {}
            }
        }
        self.rendered_frame.scratch_replay_ops = operations;
        true
    }

    /// Paints as if no element around this one were see-through, for a picture that fades as a whole.
    pub fn with_full_opacity<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        self.invalidator.debug_assert_paint();
        let opacity = std::mem::replace(&mut self.element_opacity, 1.0);
        let result = f(self);
        self.element_opacity = opacity;
        result
    }

    #[inline(never)]
    pub(crate) fn prepaint_view(
        &mut self,
        entity_id: EntityId,
        global_id: Option<&GlobalElementId>,
        bounds: Bounds<Pixels>,
        element: &mut Option<AnyElement>,
        cx: &mut App,
        render: &mut dyn FnMut(&mut Window, &mut App) -> AnyElement,
    ) -> Option<AnyElement> {
        self.set_view_id(entity_id);
        self.with_rendered_view(entity_id, |window| {
            if let Some(mut element) = element.take() {
                element.prepaint(window, cx);
                return Some(element);
            }

            window.with_element_state_mut::<ViewRecording, _>(global_id.unwrap(), |slot, window| {
                let cache_key = ViewCacheKey {
                    bounds,
                    content_mask: window.content_mask(),
                    text_style: window.text_style(),
                    rem_size: window.rem_size(),
                    opacity_bits: window.element_opacity().to_bits(),
                };

                if let Some(recording) = slot.as_ref()
                    && window.rendered_frame.records.is_reusable(recording.record)
                    && recording.cache_key == cache_key
                    && window.outer_groups_match(recording.record)
                    && !window.dirty_views.contains(&entity_id)
                    && !window.refreshing
                    && !window.is_a11y_active()
                {
                    window.reuse_prepaint_record(recording.record);
                    cx.replay_accessed_entities(&recording.accessed_entities);
                    return None;
                }

                let layout_start = window.text_system.layout_index();
                let (record, (element, accessed_entities)) = window.record_prepaint(|window| {
                    cx.detect_accessed_entities(|cx| {
                        let mut element = render(window, cx);
                        element.layout_as_root(
                            Size::<AvailableSpace>::from(bounds.size),
                            window,
                            cx,
                        );
                        element.prepaint_at(bounds.origin, window, cx);
                        element
                    })
                });
                let prepaint_layouts = (
                    window.rendered_frame.records.generation(),
                    layout_start..window.text_system.layout_index(),
                );

                *slot = Some(ViewRecording {
                    record,
                    prepaint_layouts,
                    paint_layouts: (0, LineLayoutIndex::default()..LineLayoutIndex::default()),
                    cache_key,
                    accessed_entities,
                });
                Some(element)
            })
        })
    }

    #[inline(never)]
    pub(crate) fn paint_view(
        &mut self,
        entity_id: EntityId,
        cached: bool,
        global_id: Option<&GlobalElementId>,
        element: &mut Option<AnyElement>,
        cx: &mut App,
    ) {
        self.with_rendered_view(entity_id, |window| {
            if window.is_inspector_picking(cx) || !cached {
                element.as_mut().unwrap().paint(window, cx);
                return;
            }

            window.with_element_state_mut::<ViewRecording, _>(
                global_id.unwrap(),
                |recording, window| {
                    let recording = recording.as_mut().unwrap();
                    let opacity_bits = window.element_opacity().to_bits();

                    // Hover and drag-over styles use the current frame's hit test, which isn't
                    // known until prepaint finishes. Keep the opacity that actually produced the
                    // output and schedule a correction if replay used a different opacity.
                    if let Some(element) = element {
                        let layout_start = window.text_system.layout_index();
                        let accessed_entities = window.record_paint(recording.record, |window| {
                            let ((), accessed_entities) =
                                cx.detect_accessed_entities(|cx| element.paint(window, cx));
                            accessed_entities
                        });
                        recording.accessed_entities.extend(accessed_entities);
                        recording.paint_layouts = (
                            window.rendered_frame.records.generation(),
                            layout_start..window.text_system.layout_index(),
                        );
                        recording.cache_key.opacity_bits = opacity_bits;
                    } else {
                        window.reuse_paint_record(
                            recording.record,
                            &mut recording.prepaint_layouts,
                            &mut recording.paint_layouts,
                        );
                        window.rebind_reused_outer_groups(recording.record, cx);
                        if recording.cache_key.opacity_bits != opacity_bits {
                            window.request_animation_frame();
                        }
                    }
                },
            );
        });
    }
}
