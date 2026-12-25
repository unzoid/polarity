use super::*;
use crate::testing::bench;
const SIZE: Size = size(240.0, 34.0);

#[gpui::test]
fn pausing_after_a_flick_discards_its_velocity(cx: &mut gpui::TestAppContext) {
    let mut b = bench(cx, SIZE, |cx| Slider::new(0.5, cx));
    b.press(120.0, 17.0);
    b.drag(150.0, 17.0);
    b.wait(0.25);
    b.release(150.0, 17.0);
    assert_eq!(b.read(Slider::value), 0.625);
}

#[gpui::test]
fn accesskit_gets_the_range_name_and_actions(cx: &mut gpui::TestAppContext) {
    let mut b = bench(cx, SIZE, |cx| Slider::new(0.5, cx));
    b.update(|s, cx| s.set_accessibility_label("Volume", cx));
    let node = b.accessible_node(gpui::Role::Slider);
    assert_eq!(node.label(), Some("Volume"));
    assert_eq!(node.numeric_value(), Some(0.5));
    assert_eq!(node.min_numeric_value(), Some(0.0));
    assert_eq!(node.max_numeric_value(), Some(1.0));
    assert!(node.supports_action(gpui::AccessibleAction::Increment));
    assert!(node.supports_action(gpui::AccessibleAction::Decrement));
    assert!(node.supports_action(gpui::AccessibleAction::SetValue));
}

#[gpui::test]
fn keyboard_follows_layout_and_clamps_at_the_ends(cx: &mut gpui::TestAppContext) {
    let mut b = bench(cx, SIZE, |cx| Slider::new(0.5, cx));
    let events = b.told::<ValueChanged<f64>>();
    b.click(120.0, 17.0);
    b.keys("right");
    b.update(|s, cx| s.set_right_to_left(true, cx));
    b.keys("right end up home");
    assert_eq!(&*events.borrow(), &[ValueChanged(0.51), ValueChanged(0.5), ValueChanged(1.0), ValueChanged(0.0)]);
}

#[gpui::test]
fn grab_the_thumb_and_drag_beyond_its_bounds(cx: &mut gpui::TestAppContext) {
    let mut b = bench(cx, SIZE, |cx| Slider::new(0.5, cx));
    assert_eq!(b.read(|s| s.nominal), rect(0.0, 14.0, 240.0, 6.0));
    let events = b.told::<ValueChanged<f64>>();
    b.press(20.0, 17.0);
    assert!(!b.read(Slider::is_tracking));
    b.release(20.0, 17.0);
    b.press(120.0, 17.0);
    b.wait(0.4);
    assert!(b.read(|s| s.overlay().is_some()));
    b.drag(180.0, 17.0);
    b.drag(360.0, 17.0);
    b.wait(1.0);
    assert_eq!(&*events.borrow(), &[ValueChanged(0.75), ValueChanged(1.0)]);
    let clip = b.read(|s| s.clip.bounds().size);
    assert!(clip.width > 240.0 && clip.width < 249.0 && clip.height < 6.0);
    b.release(360.0, 17.0);
    b.wait(2.0);
    assert_eq!(b.read(|s| s.clip.bounds().size), size(240.0, 6.0));
    assert_eq!(b.read(|s| s.lens.rect()), rect(203.0, 5.0, 37.0, 24.0));
    assert!(!b.is_moving());
}

#[gpui::test]
fn thumbless_mouse_press_seeks_and_defers_event(cx: &mut gpui::TestAppContext) {
    let mut b = bench(cx, SIZE, |cx| Slider::new(0.0, cx));
    b.update(|s, cx| {
        s.set_style(SliderStyle::Thumbless, cx);
        s.set_continuous(false);
        s.set_right_to_left(true, cx);
    });
    let events = b.told::<ValueChanged<f64>>();
    b.press(60.0, 17.0);
    b.wait(2.0);
    assert_eq!(b.read(Slider::value), 0.75);
    assert_eq!(b.read(|s| s.bar.position().x), 150.0);
    assert!((b.read(|s| s.clip.bounds().size.height) - 16.8).abs() < 1e-6);
    assert!(events.borrow().is_empty());
    b.release(60.0, 17.0);
    b.wait(2.0);
    assert_eq!(&*events.borrow(), &[ValueChanged(0.75)]);
    assert!(!b.is_moving());
}

#[gpui::test]
fn range_changes_snap_and_never_emit(cx: &mut gpui::TestAppContext) {
    let mut b = bench(cx, SIZE, |cx| Slider::new(0.5, cx));
    let events = b.told::<ValueChanged<f64>>();
    b.update(|s, cx| {
        s.set_minimum_value(10.0, cx);
        assert_eq!((s.value(), s.maximum_value(), s.normalized()), (10.0, 10.0, 0.0));
        s.set_maximum_value(90.0, cx);
        s.set_value(50.0, true, cx);
    });
    b.wait(0.1);
    assert!(b.read(|s| s.position.value > 0.0 && s.position.value < 0.5));
    b.wait(1.0);
    assert_eq!(b.read(|s| s.position.value), 0.5);
    b.update(|s, cx| {
        s.set_maximum_value(-3.0, cx);
        s.set_enabled(false, cx);
    });
    b.click(18.0, 17.0);
    assert_eq!(b.read(|s| (s.minimum_value(), s.value())), (-3.0, -3.0));
    assert!(events.borrow().is_empty());
    assert!(!b.is_moving());
}

#[gpui::test]
fn rtl_drag_and_release_projection(cx: &mut gpui::TestAppContext) {
    let mut b = bench(cx, SIZE, |cx| Slider::new(0.5, cx));
    b.update(|s, cx| {
        s.set_right_to_left(true, cx);
        s.set_continuous(false);
    });
    let events = b.told::<ValueChanged<f64>>();
    b.press(120.0, 17.0);
    b.drag(90.0, 17.0);
    assert_eq!(b.read(Slider::value), 0.625);
    assert!(events.borrow().is_empty());
    b.release(90.0, 17.0);
    assert_eq!(&*events.borrow(), &[ValueChanged(1.0)]);
    b.wait(2.0);
    assert_eq!(b.read(|s| s.lens.rect().min_x()), 0.0);
}

#[gpui::test]
fn endpoint_images_reserve_space_and_swap_in_rtl(cx: &mut gpui::TestAppContext) {
    let mut b = bench(cx, SIZE, |cx| Slider::new(0.5, cx));
    let image = Artwork::new(
        std::rc::Rc::new(uiui_render::layer::ImageData { width: 20, height: 24, pixels: vec![255; 20 * 24 * 4] }),
        2.0,
    );
    b.update(|s, cx| {
        s.set_value_images(Some(image.clone()), None, cx);
        s.set_thumb_image(Some(image), cx);
    });
    b.wait(0.05);
    assert_eq!(b.read(|s| s.nominal), rect(21.0, 14.0, 219.0, 6.0));
    assert_eq!(b.read(|s| s.lens.rect().size), size(10.0, 12.0));
    b.update(|s, cx| {
        s.set_right_to_left(true, cx);
        s.set_thumb_tint(Some(DynamicColor::GREEN), cx);
    });
    b.wait(0.05);
    assert_eq!(b.read(|s| s.icons[0].position().x), 235.0);
    assert_eq!(b.read(|s| s.lens.rect().size), THUMB);
}
