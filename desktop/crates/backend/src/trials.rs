//! How it went with the sources that were played on this computer. The best one is chosen with that: what its
//! connection carries, what its graphics chip decodes, and which add-ons and releases did well. None of it leaves it.

use crate::keep;
use crate::sources::Source;
use polar_app::playback::{MatchContext, SourceRecord};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// What a connection is taken for until something was played, in megabits a second.
const USUAL_MBPS: f64 = 50.0;
/// What was long ago counts half as much after so many milliseconds.
const HALF_LIFE: f64 = 7.0 * 86_400_000.0;
/// Failures this close to each other are one bad moment.
const MOMENT: u64 = 30 * 60_000;
/// So many add-ons and so many groups are remembered.
const MOST: usize = 200;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Trial {
    tries: f64,
    starts: f64,
    fails: f64,
    /// Played to the end.
    through: f64,
    /// Started with chapters.
    chaptered: f64,
    start_ms: f64,
    last_fail: Option<u64>,
    in_a_row: u32,
    /// When it was played last, in milliseconds.
    at: u64,
}

impl Trial {
    /// As it counts at `now`.
    fn aged(&self, now: u64) -> Self {
        let part = 0.5_f64.powf(now.saturating_sub(self.at) as f64 / HALF_LIFE);
        let [tries, starts, fails, through, chaptered, start_ms] =
            [self.tries, self.starts, self.fails, self.through, self.chaptered, self.start_ms]
                .map(|count| count * part);
        Self { tries, starts, fails, through, chaptered, start_ms, at: now, ..self.clone() }
    }
}

impl From<Trial> for SourceRecord {
    fn from(trial: Trial) -> Self {
        Self {
            tries: trial.tries,
            starts: trial.starts,
            fails: trial.fails,
            through: trial.through,
            start_ms: trial.start_ms,
            last_fail: trial.last_fail,
            recent_fails: (trial.in_a_row > 1).then_some(trial.in_a_row),
            chaptered: trial.chaptered,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Known {
    addons: HashMap<String, Trial>,
    groups: HashMap<String, Trial>,
    mbps: Option<f64>,
    /// Whether the graphics chip decodes a format, such as `hevc` or `hevc 4k`.
    chip: BTreeMap<String, bool>,
}

#[derive(Default)]
pub struct Trials {
    file: PathBuf,
    known: Mutex<Known>,
}

impl Trials {
    pub(crate) fn open(folder: &Path) -> Self {
        let file = folder.join("sources.json");
        let known = std::fs::read(&file).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
        Self { file, known: Mutex::new(known) }
    }

    fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change(&self, change: impl FnOnce(&mut Known)) {
        let mut known = self.known();
        let before = known.clone();
        change(&mut known);
        if *known != before
            && let Err(error) = keep::write_json(&self.file, &*known)
        {
            tracing::warn!("how a source did was not saved: {error}");
        }
    }

    fn count(&self, source: &Source, change: impl Fn(&mut Trial)) {
        // What is on this computer says nothing about where it came from.
        if source.file.is_some() {
            return;
        }
        let now = keep::now() * 1000;
        self.change(|known| {
            let addon = (&mut known.addons, Some(&source.addon));
            for (trials, name) in [addon, (&mut known.groups, source.group.as_ref())] {
                let Some(name) = name else { continue };
                let mut trial = trials.get(name).map(|trial| trial.aged(now)).unwrap_or_default();
                change(&mut trial);
                trial.at = now;
                trials.insert(name.clone(), trial);
                while trials.len() > MOST {
                    let Some(oldest) = trials.iter().min_by_key(|(_, trial)| trial.at).map(|(name, _)| name.clone())
                    else {
                        break;
                    };
                    trials.remove(&oldest);
                }
            }
        });
    }

    /// A source plays, so many milliseconds after it was asked for.
    pub fn started(&self, source: &Source, after: u64, has_chapters: bool) {
        self.count(source, |trial| {
            trial.tries += 1.0;
            trial.starts += 1.0;
            trial.start_ms += after.min(120_000) as f64;
            trial.chaptered += f64::from(u8::from(has_chapters));
            trial.in_a_row = 0;
        });
    }

    /// A source did not play. Only to be told once another one did, as it may have been the connection.
    pub fn failed(&self, source: &Source) {
        let now = keep::now() * 1000;
        self.count(source, |trial| {
            trial.tries += 1.0;
            trial.fails += 1.0;
            let is_again = trial.last_fail.is_some_and(|last| now.saturating_sub(last) <= MOMENT);
            trial.in_a_row = if is_again { trial.in_a_row + 1 } else { 1 };
            trial.last_fail = Some(now);
        });
    }

    pub fn played_through(&self, source: &Source) {
        self.count(source, |trial| trial.through += 1.0);
    }

    /// A film came with so many megabits a second. The connection carries at least that. A slower one may only have
    /// come from a slow place, so it counts for less.
    pub fn measured(&self, mbps: f64) {
        if mbps.is_finite() && mbps > 0.0 {
            self.change(|known| {
                known.mbps =
                    Some(known.mbps.map_or(mbps, |was| if mbps > was { mbps } else { was + 0.2 * (mbps - was) }));
            });
        }
    }

    /// What decodes films of a `format` as mpv calls it, that are so wide and high.
    pub fn decoded(&self, format: &str, [wide, high]: [u32; 2], by_chip: bool) {
        if matches!(format, "hevc" | "av1") {
            self.change(|known| _ = known.chip.insert(chip_key(format, wide > 2560 || high > 1440), by_chip));
        }
    }

    /// Adds all of this to what is known about a search. `spares_chip` is a user who has the processor decode films.
    pub(crate) fn inform(&self, context: &mut MatchContext, spares_chip: bool) {
        let known = self.known();
        let chip = |format, is_large| {
            if spares_chip { Some(false) } else { known.chip.get(&chip_key(format, is_large)).copied() }
        };
        let records = |trials: &HashMap<String, Trial>| {
            trials.iter().map(|(name, trial)| (name.clone(), trial.aged(context.now_ms).into())).collect()
        };
        context.addon_history = records(&known.addons);
        context.group_history = records(&known.groups);
        context.connection_mbps = Some(known.mbps.unwrap_or(USUAL_MBPS));
        let device = &mut context.device;
        (device.hevc, device.hevc_4k) = (chip("hevc", false), chip("hevc", true));
        (device.av1, device.av1_4k) = (chip("av1", false), chip("av1", true));
    }
}

fn chip_key(format: &str, is_large: bool) -> String {
    if is_large { format!("{format} 4k") } else { format.to_owned() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(addon: &str, group: &str) -> Source {
        Source { addon: addon.into(), group: Some(group.into()), ..Source::default() }
    }

    fn context(trials: &Trials) -> MatchContext {
        let mut context = MatchContext { now_ms: keep::now() * 1000, ..MatchContext::default() };
        trials.inform(&mut context, false);
        context
    }

    #[test]
    fn what_was_played_is_known_at_the_next_start() {
        let folder = std::env::temp_dir().join(format!("polarity-trials-{}", std::process::id()));
        let trials = Trials::open(&folder);
        let (good, bad) = (source("Files", "GOOD"), source("Files", "BAD"));
        for _ in 0..3 {
            trials.started(&good, 900, true);
            trials.played_through(&good);
            trials.failed(&bad);
        }
        trials.started(&Source { file: Some("film.mkv".into()), ..source("Disk", "DISK") }, 1, true);
        trials.decoded("hevc", [3840, 1390], true);
        trials.decoded("av1", [1920, 1080], false);
        trials.decoded("h264", [1920, 1080], true);

        let known = context(&Trials::open(&folder));
        let near = |count: f64, wanted: f64| (count - wanted).abs() < 0.01;
        let (good, bad) = (&known.group_history["GOOD"], &known.group_history["BAD"]);
        assert!(
            near(good.starts, 3.0) && near(good.through, 3.0) && near(good.chaptered, 3.0) && good.last_fail.is_none()
        );
        assert!(near(bad.fails, 3.0) && bad.recent_fails == Some(3));
        assert!(near(known.addon_history["Files"].tries, 6.0));
        assert!(!known.addon_history.contains_key("Disk"), "a file is no source of an add-on");
        assert_eq!((known.device.hevc, known.device.hevc_4k), (None, Some(true)));
        assert_eq!((known.device.av1, known.device.av1_4k), (Some(false), None));
        std::fs::remove_dir_all(folder).ok();
    }

    #[test]
    fn a_connection_is_as_fast_as_it_was_seen_to_be() {
        let folder = std::env::temp_dir().join(format!("polarity-speed-{}", std::process::id()));
        let trials = Trials::open(&folder);
        assert_eq!(context(&trials).connection_mbps, Some(USUAL_MBPS));
        trials.measured(20.0);
        assert_eq!(context(&trials).connection_mbps, Some(20.0));
        trials.measured(300.0);
        assert_eq!(context(&trials).connection_mbps, Some(300.0));
        trials.measured(50.0);
        assert_eq!(context(&trials).connection_mbps, Some(250.0), "that was a slow place");
        trials.measured(f64::NAN);
        assert_eq!(context(&trials).connection_mbps, Some(250.0));
        std::fs::remove_dir_all(folder).ok();
    }

    #[test]
    fn old_trials_fade() {
        let trial = Trial { tries: 4.0, fails: 4.0, at: 1_000, ..Trial::default() };
        let later = trial.aged(1_000 + HALF_LIFE as u64);
        assert!((later.tries - 2.0).abs() < 1e-6 && (later.fails - 2.0).abs() < 1e-6);
    }

    #[test]
    fn a_user_can_have_the_processor_decode() {
        let mut context = MatchContext::default();
        Trials::default().inform(&mut context, true);
        assert_eq!((context.device.hevc, context.device.av1_4k), (Some(false), Some(false)));
    }
}
