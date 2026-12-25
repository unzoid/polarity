//! What sources can be narrowed to and sorted by, on the popover of the filters button.

use crate::design::color;
use crate::form::small;
use crate::quiet::chip;
use crate::scroll::{Scroll, Scrolls, measure, scroll_bar, ways};
use crate::sources::{FilterDelta, Sources};
use crate::steer::steer;
use gpui::{Context, FocusHandle, FontWeight, KeyDownEvent, SharedString, WeakEntity, Window, div, prelude::*, px};
use polarity_backend::choice::{Choice, Counts, Order, language};
use polarity_backend::say;
use polarity_backend::words::t;
use std::cell::Cell;
use std::rc::Rc;
use uiui::colors::DynamicColor;
use uiui::flow::flow;
use uiui::letters::morph;

pub const WIDTH: f32 = 400.0;
const INSET: f32 = 20.0;
/// How many of something are seen before somebody asks for more.
const FEW: usize = 8;

pub struct SourceFilters {
    sources: WeakEntity<Sources>,
    /// How high the popover is.
    visible: f32,
    scroll: Scroll,
    /// How high all of it is.
    height: Rc<Cell<f32>>,
    /// The sections that are shown whole.
    open: Vec<&'static str>,
    /// Cached sections rebuilt only when `Sources::revision()` changes.
    seen_revision: Option<u64>,
    cached_sections: Vec<(&'static str, Vec<Offer>)>,
    focus: FocusHandle,
}

/// One chip.
struct Offer {
    id: SharedString,
    name: SharedString,
    count: Option<usize>,
    is_chosen: bool,
    /// Incremental change applied after a click on it.
    delta: FilterDelta,
}

impl SourceFilters {
    pub fn new(sources: &gpui::Entity<Sources>, visible: f32, cx: &mut Context<Self>) -> Self {
        cx.observe(sources, |filters, sources, cx| {
            let rev = sources.read(cx).revision();
            if filters.seen_revision != Some(rev) {
                cx.notify();
            }
        })
        .detach();
        Self {
            sources: sources.downgrade(),
            visible,
            scroll: Scroll::default(),
            height: Rc::default(),
            open: Vec::new(),
            seen_revision: None,
            cached_sections: Vec::new(),
            focus: cx.focus_handle(),
        }
    }

    fn section(&self, name: &'static str, offers: &[Offer], window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        let all = offers.len();
        let is_open = self.open.contains(&name) || all <= FEW + 1;
        let chips: Vec<_> = offers
            .iter()
            .enumerate()
            .filter(|(index, offer)| is_open || *index < FEW || offer.is_chosen)
            .map(|(_, offer)| {
                let id = offer.id.clone();
                let leads_nowhere = offer.count == Some(0) && !offer.is_chosen;
                let delta = offer.delta.clone();
                let chip = chip(id.clone(), offer.name.clone(), offer.count, offer.is_chosen, window, cx)
                    .when(leads_nowhere, |chip| chip.opacity(0.4))
                    .on_click(cx.listener(move |filters, _, _, cx| {
                        let delta = delta.clone();
                        filters.sources.update(cx, |sources, cx| sources.apply_filter(delta, cx)).ok();
                    }));
                (id, chip)
            })
            .collect();
        let link = color(DynamicColor::SECONDARY_LABEL, window, cx);
        let label = color(DynamicColor::LABEL, window, cx);
        div()
            .flex()
            .flex_col()
            .gap(px(9.0))
            .child(small(name, window, cx).font_weight(FontWeight::MEDIUM))
            .child(flow(name).flex_row().flex_wrap().gap(px(7.0)).items(chips))
            .when(all > FEW + 1, |view| {
                let words = if is_open { t("Show fewer").to_owned() } else { say!("Show all {all}"; all = all) };
                view.child(
                    div()
                        .id((name, all))
                        .role(gpui::Role::Button)
                        .aria_label(words.clone())
                        .flex()
                        .text_size(px(13.0))
                        .line_height(px(18.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(link)
                        .hover(move |style| style.text_color(label))
                        .child(morph("words", words))
                        .on_click(cx.listener(move |filters, _, _, cx| {
                            if is_open {
                                filters.open.retain(|open| *open != name);
                            } else {
                                filters.open.push(name);
                            }
                            cx.notify();
                        })),
                )
            })
    }
}

/// Everything to choose from. A click on what is chosen takes it back.
fn sections(choice: &Choice, counts: &Counts) -> Vec<(&'static str, Vec<Offer>)> {
    let offer =
        |section: &'static str, name: SharedString, count: Option<usize>, is_chosen: bool, delta: FilterDelta| Offer {
            id: SharedString::from(format!("{section} {name}")),
            name,
            count,
            is_chosen,
            delta,
        };
    let any = |section: &'static str, is_chosen: bool, delta: FilterDelta| {
        offer(section, t("Any").into(), None, is_chosen, delta)
    };
    let sort_name = t("Sort by");
    let sort = Order::ALL
        .map(|order| offer(sort_name, order.title().into(), None, choice.order == order, FilterDelta::Order(order)));
    let mut all = vec![(sort_name, sort.into_iter().collect::<Vec<_>>())];
    if counts.languages.len() > 1 {
        let section = t("Audio");
        let offers = counts.languages.iter().map(|&(code, count)| {
            let is_chosen = choice.language == Some(code);
            offer(
                section,
                language(code).into(),
                Some(count),
                is_chosen,
                FilterDelta::Language((!is_chosen).then_some(code)),
            )
        });
        all.push((
            section,
            [any(section, choice.language.is_none(), FilterDelta::Language(None))].into_iter().chain(offers).collect(),
        ));
    }
    if counts.sizes.len() > 1 {
        let section = t("Size");
        let offers = counts.sizes.iter().map(|&(range, count)| {
            let is_chosen = choice.size == Some(range);
            offer(
                section,
                t(range.title).into(),
                Some(count),
                is_chosen,
                FilterDelta::Size((!is_chosen).then_some(range)),
            )
        });
        all.push((
            section,
            [any(section, choice.size.is_none(), FilterDelta::Size(None))].into_iter().chain(offers).collect(),
        ));
    }
    if !counts.features.is_empty() {
        let section = t("Features");
        let offers = counts.features.iter().map(|&(feature, count)| {
            let is_chosen = choice.features.contains(&feature);
            offer(section, feature.into(), (!is_chosen).then_some(count), is_chosen, FilterDelta::Feature(feature))
        });
        all.push((section, offers.collect()));
    }
    if counts.groups.len() > 1 {
        let section = t("Release");
        let offers = counts.groups.iter().map(|(group, count)| {
            let is_chosen = choice.group.as_ref() == Some(group);
            offer(
                section,
                group.clone().into(),
                Some(*count),
                is_chosen,
                FilterDelta::Group((!is_chosen).then(|| group.clone())),
            )
        });
        all.push((
            section,
            [any(section, choice.group.is_none(), FilterDelta::Group(None))].into_iter().chain(offers).collect(),
        ));
    }
    all
}

impl Scrolls for SourceFilters {
    fn scroll(&mut self) -> &mut Scroll {
        &mut self.scroll
    }
}

impl Render for SourceFilters {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rev = self.sources.read_with(cx, |sources, _| sources.revision()).ok();
        if rev != self.seen_revision {
            self.seen_revision = rev;
            self.cached_sections = self
                .sources
                .read_with(cx, |sources, _| sections(sources.choice(), sources.counts()))
                .unwrap_or_default();
        }
        let sections: Vec<_> =
            self.cached_sections.iter().map(|(name, offers)| (*name, self.section(name, offers, window, cx))).collect();
        self.scroll.set_limit(f64::from(self.height.get() - self.visible).max(0.0));
        if self.scroll.advance(cx.background_executor().now()) {
            window.request_animation_frame();
        }
        let offset = self.scroll.offset(window.scale_factor());
        let measure = measure(&self.height, cx);
        // Glass alone is too clear for this many words.
        let ground = color(DynamicColor::ELEVATED_SYSTEM_BACKGROUND, window, cx).opacity(0.82);
        div()
            .id("filters")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|filters, event: &KeyDownEvent, window, cx| {
                if !event.keystroke.modifiers.modified()
                    && steer(&mut filters.scroll, &event.keystroke.key, &filters.focus, window, cx)
                {
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(ground)
            .on_scroll(cx.listener(|filters, event: &gpui::ScrollEvent, _, cx| {
                let ([_, down], exact) = ways(&event.delta);
                if filters.scroll.wheel(down, exact, cx.background_executor().now()) {
                    cx.notify();
                }
            }))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(-offset))
                    .w(px(WIDTH))
                    .p(px(INSET))
                    .child(measure)
                    .child(flow("sections").gap(px(22.0)).items(sections)),
            )
            .child(scroll_bar(&mut self.scroll, [16.0, 16.0], window, cx))
    }
}
