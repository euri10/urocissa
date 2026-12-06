//! Auto is a projection of current Florence labels, never another guess. Only
//! source-qualified owner reviews count; authored vetoes and User tags win.
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, atomic::Ordering},
};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use super::{VERSION, allowed, service};
use crate::{
    operations::tag_feedback::{canonical_rejections, concept_id, rejections_for},
    public::db::{
        tree::{TREE, VERSION_COUNT_TIMESTAMP},
        write_behind::WRITE_BEHIND,
    },
    storage::{DataStore, auto_tags::StoredAutoTag, store::RecordValue},
};

pub const POLICY: &str = "suggested-owner-promotion-v1";
// The existing 5+5 example support becomes ten distinct explicit reviews; no
// requirement to manufacture negatives. Keep the owner's >=85% precision floor.
pub const MIN_REVIEWS: usize = 10;
pub const MIN_PRECISION: usize = 85;
// .32: frozen worker still labels one known spider Insect. .34: it misses a
// previously correct Bird on the frozen co-occurrence set. No votes override
// these holds, and no ancestor/competing-species inference can bypass them.
const REGRESSION_HOLDS: &[&str] = &["insect", "bird"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Gate {
    pub accepted: usize,
    pub rejected: usize,
    pub minimum_reviews: usize,
    pub minimum_precision: usize,
    pub paused: bool,
    pub regression_hold: bool,
    pub promoted: bool,
}

impl Gate {
    fn new(concept: &str, accepted: usize, rejected: usize, paused: bool) -> Self {
        let regression_hold = REGRESSION_HOLDS.contains(&concept);
        let reviewed = accepted + rejected;
        Self {
            accepted,
            rejected,
            minimum_reviews: MIN_REVIEWS,
            minimum_precision: MIN_PRECISION,
            paused,
            regression_hold,
            promoted: !paused
                && !regression_hold
                && reviewed >= MIN_REVIEWS
                && accepted * 100 >= reviewed * MIN_PRECISION,
        }
    }

    #[expect(
        clippy::cast_precision_loss,
        reason = "Display ratio only; the promotion gate uses exact integer comparisons"
    )]
    pub fn precision(&self) -> f32 {
        let reviewed = self.accepted + self.rejected;
        if reviewed == 0 {
            0.0
        } else {
            self.accepted as f32 / reviewed as f32
        }
    }
}

#[derive(Default)]
pub struct Snapshot {
    counts: HashMap<String, (usize, usize)>,
    paused: HashSet<String>,
}

impl Snapshot {
    pub fn read(store: &DataStore) -> Result<Self> {
        let (reviews, paused) = store.suggestion_feedback()?;
        let mut effective = HashMap::<(String, String), bool>::new();
        for authored in reviews {
            let crate::storage::suggestion_feedback::ReviewedSuggestion {
                photo,
                review,
                current_thumbnail_version,
                tags,
                rejections,
            } = authored;
            if review.version != VERSION || !allowed(&review.label) {
                continue;
            }
            if current_thumbnail_version != review.thumbnail_version {
                continue;
            }
            let concept = concept_id(&review.label);
            let rejected = canonical_rejections(rejections).contains(&concept);
            // Cross-check the authored record even after a rollback to a reader
            // which does not know this provenance table. Removal/reject wins;
            // clearing a veto or losing a confirmed tag never adds a positive.
            let accepted = if rejected {
                false
            } else if review.accepted && tags.iter().any(|tag| concept_id(tag) == concept) {
                true
            } else {
                continue;
            };
            effective
                .entry((photo, concept))
                .and_modify(|old| *old &= accepted)
                .or_insert(accepted);
        }
        let mut counts = HashMap::<String, (usize, usize)>::new();
        for ((_, concept), accepted) in effective {
            let count = counts.entry(concept).or_default();
            if accepted {
                count.0 += 1;
            } else {
                count.1 += 1;
            }
        }
        Ok(Self { counts, paused })
    }

    pub fn gate(&self, concept: &str) -> Gate {
        let (accepted, rejected) = self.counts.get(concept).copied().unwrap_or_default();
        Gate::new(concept, accepted, rejected, self.paused.contains(concept))
    }
}

// ponytail: one snapshot per authored library revision, rather than scanning
// every review for every image in a parallel gallery response. Never persist
// derived counts; restarting (including after rollback) rechecks authored data.
static CACHE: Mutex<Option<(i64, Arc<Snapshot>)>> = Mutex::new(None);

pub fn invalidate() {
    *CACHE.lock().unwrap() = None;
}

pub fn snapshot() -> Result<Arc<Snapshot>> {
    let mut cache = CACHE.lock().unwrap();
    let revision = VERSION_COUNT_TIMESTAMP.load(Ordering::Acquire);
    if let Some((old, snapshot)) = &*cache
        && *old == revision
    {
        return Ok(Arc::clone(snapshot));
    }
    let snapshot = Arc::new(Snapshot::read(TREE.store)?);
    if revision == VERSION_COUNT_TIMESTAMP.load(Ordering::Acquire) {
        *cache = Some((revision, Arc::clone(&snapshot)));
    }
    Ok(snapshot)
}

#[derive(Default)]
pub struct Projection {
    pub suggested: Vec<String>,
    pub auto: Vec<StoredAutoTag>,
}

/// Exactly one tier per canonical label; only explicit emitted names can be
/// promoted. In particular, an implied parent isn't a reviewed prediction.
pub fn project(
    labels: &[String],
    evidence: &Snapshot,
    excluded: impl Fn(&str) -> bool,
) -> Projection {
    let mut result = Projection::default();
    let mut seen = HashSet::new();
    for label in labels.iter().filter(|label| allowed(label)) {
        let concept = concept_id(label);
        if excluded(&concept) || !seen.insert(concept.clone()) {
            continue;
        }
        let gate = evidence.gate(&concept);
        if gate.promoted {
            result.auto.push(StoredAutoTag {
                concept,
                label: label.clone(),
                confidence: gate.precision(),
                displayed: true,
            });
        } else {
            result.suggested.push(label.clone());
        }
    }
    result
}

pub struct PhotoProjection {
    pub enabled: bool,
    pub pending: bool,
    pub projection: Projection,
    pub rejected: Vec<String>,
}

pub fn for_photo(id: &str, version: u32) -> Result<PhotoProjection> {
    let enabled = TREE.store.auto_tag_settings()?.enabled(id)?;
    let row = if enabled {
        service()
            .map(|service| service.current(id, version))
            .transpose()?
            .flatten()
    } else {
        None
    };
    let pending = enabled && row.is_none();
    let mut result = PhotoProjection {
        enabled,
        pending,
        projection: Projection::default(),
        rejected: Vec::new(),
    };
    if let Some(row) = row {
        let durable = TREE.store.reader()?.get(id)?.map(RecordValue::into_value);
        let authored = WRITE_BEHIND
            .logical_record(id, durable)
            .map(|record| {
                record
                    .tag()
                    .iter()
                    .map(|tag| concept_id(tag))
                    .collect::<HashSet<_>>()
            })
            .unwrap_or_default();
        let rejected = rejections_for(id)?;
        let evidence = snapshot()?;
        result.projection = project(&row.labels, &evidence, |id| {
            authored.contains(id) || rejected.iter().any(|r| r == id)
        });
        result.rejected = row
            .labels
            .into_iter()
            .filter(|label| allowed(label) && rejected.contains(&concept_id(label)))
            .collect();
    }
    Ok(result)
}

#[cfg(test)]
mod tests;
