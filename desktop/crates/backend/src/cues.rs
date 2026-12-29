//! What is said in a film, and when. It says where a line begins that somebody missed, and finds one by its words.
//!
//! mpv tells the lines of a file of subtitles at once, and those inside a film as it reads them. Versions before 0.42
//! tell only the one that is seen now, so those are kept as they come.

use std::ops::Range;

/// What mpv has to tell for this, besides `sub-text`, which has to come before them.
pub const WATCHED: &[&str] = &["sub-start", "sub-end"];

/// Something that is written, by the clock of its file. Pictures of words have no text.
#[derive(Clone, Debug, PartialEq)]
pub struct Cue {
    pub from: f64,
    pub to: f64,
    pub text: String,
}

/// Where the film goes back to, and until when it is said again.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    pub from: f64,
    pub until: f64,
    /// Where the line ends that is said again.
    pub ends: f64,
}

/// Nobody has understood wrongly what began only just now. They mean the line before.
const HEARD: f64 = 0.8;
/// A voice often begins a little before its words are written.
const LEAD: f64 = 0.3;
/// After the last word, so that nothing changes while somebody speaks.
const TAIL: f64 = 0.25;
/// A line that began longer ago than this is not the one that was missed.
const REACH: f64 = 12.0;
/// How far back it goes if nobody knows where a line begins.
const BLIND: f64 = 6.0;
/// Two parts of one sentence are not further apart, and there are not more of them.
const JOINED: f64 = 0.6;
const PARTS: usize = 3;
/// What is said now is heard to its end, but not longer than this.
const LONGEST: f64 = 4.0;

/// Whether `next` goes on with the sentence of `cue`.
fn goes_on(cue: &Cue, next: &Cue) -> bool {
    let last = cue.text.trim_end().trim_end_matches(['"', '”', '’', '»', ')']).chars().next_back();
    let first =
        next.text.trim_start_matches(|sign: char| !sign.is_alphanumeric() && !matches!(sign, '…' | '.')).chars().next();
    let is_open = last.is_some_and(|sign| matches!(sign, ',' | ';' | ':' | '-' | '–' | '—' | '،' | '、' | '，'));
    let is_within = first.is_some_and(|sign| sign.is_lowercase() || matches!(sign, '…' | '.'));
    let gap = next.from - cue.to;
    (-0.1..=JOINED).contains(&gap) && (is_open || is_within)
}

/// What to say again for somebody who is at `at`. `cues` are in order, `delay` is how late they are shown, and it never
/// goes back before `floor`.
pub fn plan(cues: &[Cue], delay: f64, at: f64, floor: f64) -> Plan {
    let own = at - delay;
    // What is said now ends before anything changes.
    let now = cues.iter().filter(|cue| cue.from <= own && own < cue.to).map(|cue| cue.to).fold(own, f64::max);
    let next = cues.iter().map(|cue| cue.from).find(|from| *from > now).unwrap_or(f64::INFINITY);
    let until = (now + TAIL).min(next.max(now)).min(own + LONGEST) + delay;
    let heard = cues.partition_point(|cue| cue.from <= own - HEARD);
    let Some(mut first) = heard.checked_sub(1).filter(|index| cues[*index].from >= own - REACH) else {
        let from = (at - BLIND).max(floor).min(at);
        return Plan { from, until, ends: at };
    };
    let mut last = first;
    while first > 0 && last - first + 1 < PARTS && goes_on(&cues[first - 1], &cues[first]) {
        first -= 1;
    }
    while last + 1 < cues.len() && last - first + 1 < PARTS && goes_on(&cues[last], &cues[last + 1]) {
        last += 1;
    }
    let begins = cues[first].from;
    let before = first.checked_sub(1).map_or(f64::NEG_INFINITY, |index| cues[index].to);
    let lead = (begins - before).clamp(0.08, LEAD);
    let ends = cues[last].to;
    let after = cues.get(last + 1).map_or(f64::INFINITY, |cue| cue.from);
    Plan { from: (begins - lead + delay).max(floor).min(at), until, ends: (ends + TAIL).min(after.max(ends)) + delay }
}

/// Without what a file says about its look, and on one line.
pub fn plain(text: &str) -> String {
    let (mut out, mut inside) = (String::with_capacity(text.len()), None);
    let text = text.replace("\\N", "\n").replace("\\n", "\n").replace("\\h", " ");
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        match (inside, letter) {
            (Some(end), letter) if letter == end => inside = None,
            (Some(_), _) => {}
            (None, '{') if letters.peek() == Some(&'\\') => inside = Some('}'),
            (None, '<') if letters.peek().is_some_and(|next| next.is_ascii_alphabetic() || *next == '/') => {
                inside = Some('>')
            }
            (None, letter) => out.push(letter),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Letters as they are typed in a hurry, and where each was in the text.
#[derive(Clone, Debug, Default)]
struct Folded {
    letters: Vec<char>,
    at: Vec<usize>,
}

fn folded(text: &str) -> Folded {
    let mut all = Folded::default();
    for (at, letter) in text.char_indices() {
        // `Don't` and `dont` are one.
        if matches!(letter, '\'' | '’' | '‘' | '\u{200b}'..='\u{200f}' | '\u{300}'..='\u{36f}') {
            continue;
        }
        if !letter.is_alphanumeric() && !is_mark(letter) {
            if all.letters.last().is_some_and(|last| *last != ' ') {
                all.letters.push(' ');
                all.at.push(at);
            }
            continue;
        }
        for small in letter.to_lowercase() {
            let bare: &[char] = match small {
                'à'..='å' | 'ā' | 'ă' | 'ą' => &['a'],
                'ç' | 'ć' | 'č' => &['c'],
                'ď' | 'đ' | 'ð' => &['d'],
                'è'..='ë' | 'ē' | 'ė' | 'ę' | 'ě' => &['e'],
                'ğ' => &['g'],
                'ì'..='ï' | 'ī' | 'į' | 'ı' => &['i'],
                'ł' | 'ľ' => &['l'],
                'ñ' | 'ń' | 'ň' => &['n'],
                'ò'..='ö' | 'ø' | 'ō' | 'ő' => &['o'],
                'ř' => &['r'],
                'ś' | 'ş' | 'š' | 'ș' => &['s'],
                'ť' | 'ţ' | 'ț' => &['t'],
                'ù'..='ü' | 'ū' | 'ů' | 'ű' => &['u'],
                'ý' | 'ÿ' => &['y'],
                'ź' | 'ż' | 'ž' => &['z'],
                'ß' => &['s', 's'],
                'æ' => &['a', 'e'],
                'œ' => &['o', 'e'],
                'ё' => &['е'],
                '\u{307}' => &[],
                _ => &[],
            };
            let whole = [small];
            let letters = if bare.is_empty() && small != '\u{307}' { &whole[..] } else { bare };
            all.letters.extend(letters);
            all.at.extend(letters.iter().map(|_| at));
        }
    }
    all
}

/// Signs that are part of a word in Hindi, Thai and Arabic, and no letters of their own.
fn is_mark(letter: char) -> bool {
    matches!(letter, '\u{64b}'..='\u{65f}' | '\u{900}'..='\u{903}' | '\u{93a}'..='\u{94f}' | '\u{e31}' | '\u{e34}'..='\u{e3a}' | '\u{e47}'..='\u{e4e}')
}

/// A line with the words somebody looks for, and which part of it that is, in bytes.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub index: usize,
    pub part: Range<usize>,
}

/// All lines, ready to be looked through with each letter that is typed.
#[derive(Debug, Default)]
pub struct Index(Vec<Folded>);

impl Index {
    pub fn new(cues: &[Cue]) -> Self {
        Self(cues.iter().map(|cue| folded(&cue.text)).collect())
    }

    /// The lines with these words in a row, in the order of the film. Words may go on in the next line.
    pub fn find(&self, words: &str) -> Vec<Found> {
        let wanted = folded(words).letters;
        let wanted = wanted.strip_suffix(&[' ']).unwrap_or(&wanted);
        if wanted.is_empty() {
            return Vec::new();
        }
        let place = |letters: &[char]| letters.windows(wanted.len()).position(|part| part == wanted);
        let end = |line: &Folded, last: usize| line.at.get(last + 1).copied();
        let mut found = Vec::new();
        for (index, line) in self.0.iter().enumerate() {
            if let Some(first) = place(&line.letters) {
                let part = line.at[first]..end(line, first + wanted.len() - 1).unwrap_or(usize::MAX);
                found.push(Found { index, part });
                continue;
            }
            // Only what begins in this one and ends in the next.
            let Some(next) = self.0.get(index + 1) else { continue };
            let own = line.letters.strip_suffix(&[' ']).unwrap_or(&line.letters);
            let tail = own.len().saturating_sub(wanted.len());
            let head = next.letters.len().min(wanted.len());
            let both: Vec<char> = own[tail..].iter().chain(&[' ']).chain(&next.letters[..head]).copied().collect();
            if let Some(first) = place(&both).filter(|first| tail + first < own.len() && place(&next.letters).is_none())
            {
                found.push(Found { index, part: line.at[tail + first]..usize::MAX });
            }
        }
        found
    }
}

/// Lines that were seen one after another, for a version of mpv that tells no others.
#[derive(Default)]
pub struct Heard {
    cues: Vec<Cue>,
    now: (Option<f64>, Option<f64>, String),
}

impl Heard {
    pub fn forget(&mut self) {
        *self = Self::default();
    }

    pub fn text(&mut self, text: Option<&str>) {
        self.now.2 = text.map(plain).unwrap_or_default();
    }

    pub fn from(&mut self, from: Option<f64>) {
        self.now.0 = from;
        self.keep();
    }

    pub fn to(&mut self, to: Option<f64>) {
        self.now.1 = to;
        self.keep();
    }

    fn keep(&mut self) {
        let (Some(from), Some(to), text) = &self.now else { return };
        // Of pictures of words, mpv tells the times between them.
        if to <= from || text.is_empty() {
            return;
        }
        let cue = Cue { from: *from, to: *to, text: text.clone() };
        let at = self.cues.partition_point(|known| known.from < cue.from - 0.001);
        match self.cues.get_mut(at) {
            Some(known) if (known.from - cue.from).abs() <= 0.001 => *known = cue,
            _ => self.cues.insert(at, cue),
        }
    }

    /// Those that mpv tells, or else those that were seen.
    pub fn with(&self, told: Vec<Cue>) -> Vec<Cue> {
        if told.is_empty() { self.cues.clone() } else { in_order(told) }
    }
}

fn in_order(mut cues: Vec<Cue>) -> Vec<Cue> {
    cues.retain(|cue| cue.to > cue.from);
    cues.iter_mut().for_each(|cue| cue.text = plain(&cue.text));
    cues.sort_by(|one, other| one.from.total_cmp(&other.from));
    cues.dedup();
    cues
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(from: f64, to: f64, text: &str) -> Cue {
        Cue { from, to, text: text.into() }
    }

    fn talk() -> Vec<Cue> {
        vec![
            cue(10.0, 12.0, "Where were you?"),
            cue(14.0, 16.0, "I was at the harbour,"),
            cue(16.2, 18.0, "waiting for the boat."),
            cue(18.5, 20.5, "It never came."),
            cue(60.0, 62.0, "Good morning."),
        ]
    }

    fn near(one: f64, other: f64) -> bool {
        (one - other).abs() < 1e-6
    }

    #[test]
    fn a_missed_line_begins_where_its_sentence_does() {
        let talk = talk();
        let of = |at: f64| plan(&talk, 0.0, at, 0.0);
        assert!(near(of(12.5).from, 9.7), "it is over, and was the last one");
        assert!(near(of(17.5).from, 13.7), "both parts of the sentence");
        assert!(near(of(18.9).from, 13.7), "the next one has only just begun");
        assert!(near(of(19.4).from, 18.2));
        assert!(near(of(40.0).from, 34.0), "that was too long ago to be meant");
        assert!(near(of(3.0).from, 0.0) && near(of(0.2).from, 0.0), "the film has a beginning");
        assert!(near(plan(&[], 0.0, 50.0, 0.0).from, 44.0));
        assert!(near(plan(&talk, 0.0, 12.5, 11.0).from, 11.0), "never into an opening that was skipped");
    }

    #[test]
    fn nothing_changes_while_somebody_speaks() {
        let talk = talk();
        let until = |at: f64| plan(&talk, 0.0, at, 0.0).until;
        assert!(near(until(12.5), 12.75), "nobody speaks");
        assert!(near(until(14.9), 16.2), "to the end of the line, and not into the next");
        assert!(near(until(18.9), 20.75));
        assert!(near(plan(&[cue(0.0, 90.0, "♪")], 0.0, 20.0, 0.0).until, 24.0), "a song is not waited for");
        assert!(near(plan(&talk, 0.0, 17.5, 0.0).ends, 18.25));
    }

    #[test]
    fn late_lines_are_missed_as_late() {
        let late = plan(&talk(), 1.5, 14.0, 0.0);
        assert!(near(late.from, 11.2) && near(late.until, 14.25), "{late:?}");
    }

    #[test]
    fn a_second_wish_goes_back_by_one_more() {
        let talk = talk();
        let first = plan(&talk, 0.0, 19.4, 0.0);
        let second = plan(&talk, 0.0, first.from, 0.0);
        assert!(near(second.from, 13.7), "{second:?}");
        assert!(near(plan(&talk, 0.0, second.from, 0.0).from, 9.7));
    }

    #[test]
    fn words_are_plain() {
        assert_eq!(
            plain("{\\i1}Well{\\i0}, I\\Nnever <i>said</i> that. 3 < 4 {x}"),
            "Well, I never said that. 3 < 4 {x}"
        );
    }

    #[test]
    fn a_line_is_found_as_it_is_remembered() {
        let mut film = talk();
        film.push(cue(70.0, 72.0, "Don’t go to the CAFÉ, Zoë!"));
        film.push(cue(80.0, 82.0, "船は来なかった。"));
        let index = Index::new(&film);
        let of = |words: &str| index.find(words).into_iter().map(|found| found.index).collect::<Vec<_>>();
        assert_eq!((of("dont go"), of("cafe zoe"), of("HARBOUR"), of("来な")), (vec![5], vec![5], vec![1], vec![6]));
        assert_eq!(of("harbour waiting for"), [1], "it goes on in the next line");
        assert_eq!(of("w"), [0, 1, 2], "in the order of the film");
        assert_eq!((of(""), of("  ?"), of("goodbye")), (vec![], vec![], vec![]));
        let part = index.find("cafe")[0].part.clone();
        assert_eq!(&film[5].text[part], "CAFÉ");
    }

    #[test]
    fn what_was_seen_is_kept_once() {
        let mut heard = Heard::default();
        for _ in 0..2 {
            for cue in &talk()[..2] {
                heard.text(Some(&cue.text));
                heard.from(Some(cue.from));
                heard.to(Some(cue.to));
                heard.text(None);
                heard.from(None);
                heard.to(None);
            }
        }
        assert_eq!(heard.with(Vec::new()), talk()[..2]);
        assert_eq!(heard.with(vec![cue(5.0, 6.0, "a\nb")]), [cue(5.0, 6.0, "a b")]);
    }

    #[test]
    fn a_whole_film_is_looked_through_at_once() {
        let film: Vec<_> = (0..6000)
            .map(|at| cue(at as f64, at as f64 + 0.9, "Somebody says something about the boat again."))
            .collect();
        let index = Index::new(&film);
        let begun = std::time::Instant::now();
        assert!(index.find("nothing like it").is_empty());
        eprintln!("6000 lines in {:?}", begun.elapsed());
    }
}
