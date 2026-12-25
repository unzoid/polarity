//! Puts the commands of frames that are drawn one after the other into the order that lets the
//! graphics card work without a pause.
//!
//! Glass copies what is behind it, blurs the copy and draws. The card finishes everything it has
//! begun whenever it goes from one of these to the next, which takes longer than the glass of a button
//! itself. So all copies that don't depend on each other are made together, then all blurs, then all
//! draws. Every command still sees what it would have seen in the order it was written down.

use crate::frame::{Area, Command, Frame, SurfaceId, WINDOW};
use std::ops::Range;

/// What the card does without a pause in between.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Copy,
    Draw,
    Blur,
}

const KINDS: [Kind; 3] = [Kind::Copy, Kind::Draw, Kind::Blur];

/// A command and the frame it belongs to, both by index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Step {
    pub frame: usize,
    pub command: usize,
}

#[cfg(test)]
#[derive(Debug)]
pub(crate) struct Turn {
    pub kind: Kind,
    pub steps: Vec<Step>,
}

/// The turns that last wrote and read a surface.
#[derive(Clone, Copy, Default)]
struct Uses {
    written: Option<usize>,
    read: Option<usize>,
}

impl Command {
    fn kind(&self) -> Kind {
        match self {
            Self::Copy { .. } => Kind::Copy,
            Self::Clear(_) | Self::Below { .. } | Self::Shapes { .. } | Self::Quad(_) | Self::Dust { .. } => Kind::Draw,
            Self::Chain { .. } => Kind::Blur,
        }
    }

    fn writes(&self) -> SurfaceId {
        match self {
            Self::Clear(surface) | Self::Copy { to: surface, .. } | Self::Below { to: surface, .. } => *surface,
            Self::Shapes { target, .. } | Self::Dust { target, .. } => *target,
            Self::Quad(quad) => quad.target,
            Self::Chain { output, .. } => *output,
        }
    }

    fn each_read(&self, mut each: impl FnMut(SurfaceId)) {
        match self {
            Self::Quad(quad) => quad.textures.iter().for_each(|(_, surface)| each(*surface)),
            Self::Chain { source, .. } => each(*source),
            Self::Clear(_) | Self::Copy { .. } | Self::Below { .. } | Self::Shapes { .. } | Self::Dust { .. } => {}
        }
    }

    /// Every surface the command needs, without the window.
    pub fn each_surface(&self, mut each: impl FnMut(SurfaceId)) {
        let written = self.writes();
        if written != WINDOW {
            each(written);
        }
        self.each_read(each);
    }

    /// The part of the window a command reads.
    pub fn seen(&self) -> Option<Area> {
        match self {
            Self::Copy { from, .. } => Some(*from),
            _ => None,
        }
    }

    /// The part of the window a command draws on.
    pub fn drawn(&self) -> Option<Area> {
        match self {
            Self::Shapes { target: WINDOW, area, .. } | Self::Dust { target: WINDOW, area, .. } => Some(*area),
            Self::Quad(quad) if quad.target == WINDOW => Some(quad.area),
            _ => None,
        }
    }
}

/// The first turn of a kind that is not before `turn`. Kinds take turns.
fn from(turn: usize, kind: Kind) -> usize {
    turn + (kind as usize + KINDS.len() - turn % KINDS.len()) % KINDS.len()
}

/// Reusable scratch buffers and output for scheduling one or more frames into GPU turns.
#[derive(Default)]
pub(crate) struct TurnList {
    pub steps: Vec<Step>,
    pub ranges: Vec<(Kind, Range<usize>)>,
    seen: Vec<(Area, usize)>,
    drawn: Vec<(Area, usize)>,
    order: Vec<(usize, usize, Step)>,
    uses: Vec<Uses>,
}

impl TurnList {
    pub fn build<'a>(&mut self, count: usize, frame_at: impl Fn(usize) -> &'a Frame) {
        self.steps.clear();
        self.ranges.clear();
        self.seen.clear();
        self.drawn.clear();
        self.order.clear();

        if count == 0 {
            return;
        }
        // Fast path: a single frame with only Draw commands executes in original order with zero sorting.
        if count == 1 {
            let frame = frame_at(0);
            if frame.commands.iter().all(|command| command.kind() == Kind::Draw) {
                self.uses.clear();
                self.uses.resize(frame.surfaces.len(), Uses::default());
                let mut cur_turn = 0usize;
                let mut start = 0usize;
                for (number, command) in frame.commands.iter().enumerate() {
                    let mut conflict = false;
                    command.each_read(|surface| {
                        if self.uses[surface].written == Some(cur_turn) {
                            conflict = true;
                        }
                    });
                    let written = command.writes();
                    if written != WINDOW && self.uses[written].read == Some(cur_turn) {
                        conflict = true;
                    }
                    if conflict {
                        self.ranges.push((Kind::Draw, start..self.steps.len()));
                        start = self.steps.len();
                        cur_turn += 1;
                    }
                    command.each_read(|surface| self.uses[surface].read = Some(cur_turn));
                    if written != WINDOW {
                        self.uses[written].written = Some(cur_turn);
                    }
                    self.steps.push(Step { frame: 0, command: number });
                }
                if start < self.steps.len() {
                    self.ranges.push((Kind::Draw, start..self.steps.len()));
                }
                return;
            }
        }

        let mut first_surface = 0;
        for index in 0..count {
            let frame = frame_at(index);
            self.uses.clear();
            self.uses.resize(frame.surfaces.len(), Uses::default());
            for (number, command) in frame.commands.iter().enumerate() {
                let kind = command.kind();
                // After something it depends on, or no earlier than a draw it covers: those keep their order.
                let (mut after, mut along) = (None, None);
                command.each_read(|surface| after = after.max(self.uses[surface].written));
                let written = command.writes();
                let before = |uses: &[(Area, usize)], area: Area| {
                    uses.iter().filter(|(other, _)| !other.intersection(area).is_empty()).map(|(_, turn)| *turn).max()
                };
                if let Some(area) = command.drawn() {
                    after = after.max(before(&self.seen, area));
                    along = along.max(before(&self.drawn, area));
                } else {
                    after = after.max(self.uses[written].read);
                    match self.uses[written].written {
                        Some(turn) if kind == Kind::Draw && KINDS[turn % KINDS.len()] == Kind::Draw => {
                            along = along.max(Some(turn));
                        }
                        other => after = after.max(other),
                    }
                }
                if let Some(area) = command.seen() {
                    after = after.max(before(&self.drawn, area));
                }

                let turn = from(after.map_or(0, |turn| turn + 1).max(along.unwrap_or(0)), kind);
                command.each_read(|surface| self.uses[surface].read = self.uses[surface].read.max(Some(turn)));
                let target = match command.drawn() {
                    Some(area) => {
                        self.drawn.push((area, turn));
                        WINDOW
                    }
                    None => {
                        self.uses[written].written = self.uses[written].written.max(Some(turn));
                        first_surface + written
                    }
                };
                if let Some(area) = command.seen() {
                    self.seen.push((area, turn));
                }
                self.order.push((turn, target, Step { frame: index, command: number }));
            }
            first_surface += frame.surfaces.len();
        }
        // What goes to one target stays in its order.
        self.order.sort_by_key(|(turn, target, _)| (*turn, *target));
        for steps in self.order.chunk_by(|(turn, ..), (next, ..)| turn == next) {
            let start = self.steps.len();
            self.steps.extend(steps.iter().map(|(.., step)| *step));
            self.ranges.push((KINDS[steps[0].0 % KINDS.len()], start..self.steps.len()));
        }
    }
}

/// The frames share nothing but the window.
#[cfg(test)]
pub(crate) fn turns(frames: &[&Frame]) -> Vec<Turn> {
    let mut list = TurnList::default();
    list.build(frames.len(), |i| frames[i]);
    list.ranges.into_iter().map(|(kind, range)| Turn { kind, steps: list.steps[range].to_vec() }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::{Blend, Format, InlineList, Quad, Surface, Texture};
    use uiui_shaders as shaders;

    fn area(left: i32, right: i32) -> Area {
        Area { left, top: 0, right, bottom: 10 }
    }

    fn quad(target: SurfaceId, reads: SurfaceId, area: Area) -> Command {
        Command::Quad(Quad {
            target,
            program: &shaders::SURFACE_PS,
            blend: Blend::Replace,
            place: 0,
            textures: InlineList::from_iter([(0, reads)]),
            slots: InlineList::default(),
            area,
        })
    }

    fn shapes(area: Area) -> Command {
        let blend = Blend::Replace;
        Command::Shapes { target: WINDOW, first: 0, count: 1, texture: Texture::None, blend, is_inside: false, area }
    }

    fn frame(commands: Vec<Command>) -> Frame {
        let surface = Surface { format: Format::Color, size: [1, 1], levels: 1, target: 0 };
        Frame { commands, surfaces: vec![surface; 3], ..Default::default() }
    }

    /// Reads a little more than it draws on, as glass does.
    fn glass(left: i32, right: i32) -> Frame {
        frame(vec![
            Command::Copy { from: area(left - 5, right + 5), to: 1 },
            Command::Chain { source: 1, output: 2, mirror: 0, size: [1, 1], levels: Vec::new() },
            quad(WINDOW, 2, area(left, right)),
        ])
    }

    fn told(frames: &[&Frame]) -> Vec<(Kind, Vec<(usize, usize)>)> {
        let steps = |turn: &Turn| turn.steps.iter().map(|step| (step.frame, step.command)).collect();
        turns(frames).iter().map(|turn| (turn.kind, steps(turn))).collect()
    }

    #[test]
    fn glass_that_lies_apart_takes_every_step_together() {
        let (a, b) = (glass(0, 50), glass(60, 100));
        let expected = vec![
            (Kind::Copy, vec![(0, 0), (1, 0)]),
            (Kind::Blur, vec![(0, 1), (1, 1)]),
            (Kind::Draw, vec![(0, 2), (1, 2)]),
        ];
        assert_eq!(told(&[&a, &b]), expected);
    }

    #[test]
    fn glass_sees_the_glass_below_it() {
        // The second one reads two pixels of the first.
        let (a, b, c) = (glass(0, 50), glass(53, 100), glass(200, 250));
        let expected = vec![
            (Kind::Copy, vec![(0, 0), (2, 0)]),
            (Kind::Blur, vec![(0, 1), (2, 1)]),
            (Kind::Draw, vec![(0, 2), (2, 2)]),
            (Kind::Copy, vec![(1, 0)]),
            (Kind::Blur, vec![(1, 1)]),
            (Kind::Draw, vec![(1, 2)]),
        ];
        assert_eq!(told(&[&a, &b, &c]), expected);
    }

    #[test]
    fn what_covers_a_place_later_is_not_seen_by_earlier_glass() {
        let (a, b) = (glass(0, 50), frame(vec![shapes(area(40, 60)), shapes(area(45, 70))]));
        let told = told(&[&a, &b]);
        assert_eq!(told.last(), Some(&(Kind::Draw, vec![(0, 2), (1, 0), (1, 1)])), "{told:?}");
    }

    #[test]
    fn draws_on_one_surface_keep_their_order_and_come_before_its_reader() {
        let a = frame(vec![
            Command::Clear(1),
            quad(1, 2, area(0, 9)),
            quad(1, 2, area(0, 9)),
            quad(WINDOW, 1, area(0, 9)),
            quad(1, 2, area(0, 9)),
        ]);
        let expected =
            vec![(Kind::Draw, vec![(0, 0), (0, 1), (0, 2)]), (Kind::Draw, vec![(0, 3)]), (Kind::Draw, vec![(0, 4)])];
        assert_eq!(told(&[&a]), expected);
    }
}
