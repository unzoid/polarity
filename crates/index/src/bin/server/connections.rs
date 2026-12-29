//! Build posting lists once. A request walks a bounded window per shared credit,
//! genre or year and interleaves those paths before returning concrete reasons.
use std::collections::{HashMap, HashSet};

use polar_addon::{Connection, IndexPage, Meta};
use polar_index::{curate, snapshot::Snapshot, PAGE_SIZE};

#[derive(Debug, Hash, Eq, PartialEq)]
struct Reason {
    kind: &'static str,
    value: String,
}

fn reasons(m: &Meta) -> Vec<Reason> {
    let mut out = Vec::new();
    for (kind, names, count) in [
        ("director", &m.director, 3),
        ("cast", &m.cast, 6),
        ("genre", &m.preview.genres, 6),
        ("studio", &m.details.studios, 2),
    ] {
        for name in names.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).take(count) {
            let reason = Reason { kind, value: name.to_owned() };
            if !out.contains(&reason) {
                out.push(reason);
            }
        }
    }
    if let Some(year) = m.preview.release_info.as_deref().and_then(|s| s.get(..4)) {
        if year.bytes().all(|c| c.is_ascii_digit()) {
            out.push(Reason { kind: "year", value: year.to_owned() });
        }
    }
    out
}

#[derive(Default)]
pub struct Connections {
    ids: Vec<String>,
    groups: HashMap<Reason, Vec<usize>>,
}

impl Connections {
    pub fn build(snapshot: &Snapshot, ty: &str) -> Self {
        let mut index = Self::default();
        let mut titles: Vec<_> = snapshot.titles().filter(|m| m.preview.ty == ty).collect();
        // Keep loading order out of the results. A credit with a tiny filmography
        // should be useful even when there are no ratings in the input.
        titles.sort_unstable_by_key(|m| &m.preview.id);
        for m in titles {
            let i = index.ids.len();
            index.ids.push(m.preview.id.clone());
            for reason in reasons(m) {
                index.groups.entry(reason).or_default().push(i);
            }
        }
        index
    }

    pub fn picks(&self, snapshot: &Snapshot, seed: &Meta) -> IndexPage {
        let mut choices = Vec::new();
        let rotation = curate::noise(curate::today(), &seed.preview.id);
        let mut seen = HashSet::from([seed.preview.id.as_str()]);
        let mut kinds = HashSet::new();
        let shared: Vec<_> = reasons(seed)
            .into_iter()
            .filter_map(|r| self.groups.get(&r).filter(|g| g.len() > 1).map(|g| (r, g)))
            .collect();
        // A shared credit is stronger evidence than a release year. Within
        // each path, prefer titles with other things in common too. The posting
        // lists are sorted by slot, so this never scans a whole genre.
        let affinity = |slot: &usize| {
            shared
                .iter()
                .filter(|(_, group)| group.binary_search(slot).is_ok())
                .map(|(r, _)| match r.kind {
                    "director" => 8,
                    "cast" => 5,
                    "studio" | "genre" => 3,
                    _ => 1,
                })
                .sum::<u32>()
        };
        for (r, group) in &shared {
            let offset = (rotation * group.len() as f64) as usize;
            let mut ids: Vec<_> = group[offset..].iter().chain(&group[..offset]).copied().take(64).collect();
            ids.sort_by_cached_key(|i| std::cmp::Reverse(affinity(i)));
            // First make a choice of distinct directions, then fill in the other shared credits.
            choices.push((!kinds.insert(r.kind), r, ids.into_iter()));
        }
        choices.sort_by_key(|(repeat, ..)| *repeat);
        let mut picks = IndexPage::default();
        loop {
            let before = picks.metas.len();
            for (_, reason, ids) in &mut choices {
                let Some(i) = ids.find(|&i| seen.insert(self.ids[i].as_str())) else { continue };
                if let Some(m) = snapshot.get(&seed.preview.ty, &self.ids[i]) {
                    picks.reasons.insert(
                        m.preview.id.clone(),
                        Connection { kind: reason.kind.into(), value: reason.value.clone() },
                    );
                    picks.metas.push(m.preview.clone());
                    if picks.metas.len() >= PAGE_SIZE as usize {
                        return picks;
                    }
                }
            }
            if picks.metas.len() == before {
                return picks;
            }
        }
    }
}
