//! Background materialization. HTTP readers never run inference or modify V6 records.
use std::{
    collections::HashMap,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use anyhow::{Context, Result, ensure};
use serde::Serialize;

pub mod explanation;

use super::{
    autotag::{AliasIndex, AutoTagEngine, BuiltinCatalog, PhotoInput, Placement, ScoreModel},
    embedding::client::{Embedder, ModelInfo},
};
use crate::{
    public::{db::tree::TREE, structure::object::ObjectType},
    storage::{
        auto_tags::{ConceptVectors, MaterializedTags, StoredAutoTag},
        embeddings::{EmbeddingStore, StoredEmbedding},
    },
};

#[derive(Clone, Debug, PartialEq, Eq)]
struct Input {
    version: u32,
    tags: Vec<String>,
    enabled: bool,
    rejections: Vec<String>,
}
type PhotoInputs = HashMap<String, Input>;
type TagCounts = Vec<(String, usize)>;

struct Prepared {
    model: String,
    engine: AutoTagEngine,
    base: super::autotag::Vocabulary,
    score: ScoreModel,
    aliases: AliasIndex,
    seen: HashMap<String, Input>,
    feedback: HashMap<String, Input>,
    learning_dirty: bool,
    learning_methods: HashMap<String, String>,
}

pub struct AutoTags {
    store: EmbeddingStore,
    catalog: BuiltinCatalog,
    prepared: Mutex<Option<Prepared>>,
    recalculation: Mutex<recalculation::RecalculationStatus>,
    recalculation_lock: Mutex<()>,
    input_revision: AtomicU64,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
#[expect(
    clippy::struct_field_names,
    reason = "Fields share the owner response Auto tags namespace"
)]
pub struct AutoTagStatus {
    pub auto_tags: Vec<StoredAutoTag>,
    pub auto_tags_enabled: bool,
    pub auto_tags_pending: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_tag_mode: Option<&'static str>,
}

impl AutoTags {
    /// Small-vector test fixtures explicitly omit real 768-dimensional public heads.
    #[cfg(test)]
    pub(crate) fn test_without_references(store: EmbeddingStore) -> Result<Self> {
        let mut tags = Self::new(store)?;
        tags.catalog.references.clear();
        Ok(tags)
    }

    #[cfg(test)]
    pub(crate) fn test_store(&self) -> EmbeddingStore {
        self.store.clone()
    }

    /// Search consumes every placement, never just the displayed chips.
    pub fn search_rows(&self) -> Result<Vec<(String, MaterializedTags)>> {
        let model = self.store.model()?;
        let rejected = super::tag_feedback::all_rejections()?;
        Ok(self
            .store
            .all_auto_tags()?
            .into_iter()
            .filter(|(_, row)| {
                row.enabled
                    && row.vocabulary_version == self.catalog.version
                    && model
                        .as_ref()
                        .is_some_and(|model| model.model_id == row.model_id)
            })
            .map(|(id, mut row)| {
                if let Some(concepts) = rejected.get(&id) {
                    row.tags.retain(|tag| !concepts.contains(&tag.concept));
                }
                (id, row)
            })
            .collect())
    }

    pub fn new(store: EmbeddingStore) -> Result<Self> {
        Ok(Self {
            store,
            catalog: BuiltinCatalog::embedded()?,
            prepared: Mutex::new(None),
            recalculation: Mutex::default(),
            recalculation_lock: Mutex::new(()),
            input_revision: AtomicU64::new(0),
        })
    }

    /// Cache key includes the immutable vocabulary release (thresholds and labels too).
    /// A failed text tower never prevents photo embeddings from being recorded.
    pub fn prepare(&self, model: &ModelInfo, embedder: &dyn Embedder) -> Result<()> {
        if self
            .prepared
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|p| p.model == model.model_id)
        {
            return Ok(());
        }
        ensure!(
            model.model_id == self.catalog.model_id,
            "Auto tags require a calibrated model"
        );
        let vectors = if let Some(cached) = self
            .store
            .concept_vectors(&model.model_id, &self.catalog.version)?
        {
            cached
        } else {
            let scale = model.logit_scale.context("tagger omitted logit scale")?;
            let bias = model.logit_bias.context("tagger omitted logit bias")?;
            let prompts = self.catalog.prompts();
            let mut vectors = Vec::new();
            for chunk in prompts.chunks(64) {
                let batch = embedder.embed_texts(chunk)?;
                ensure!(batch.len() == chunk.len(), "wrong Concept vector count");
                for vector in &batch {
                    vector.validate(model)?;
                }
                vectors.extend(batch.into_iter().map(|v| v.embedding));
            }
            let cached = ConceptVectors {
                scale,
                bias,
                vectors: self
                    .catalog
                    .concepts
                    .iter()
                    .map(|c| c.id.clone())
                    .zip(vectors)
                    .collect(),
            };
            // Validate before making a durable cache entry.
            self.catalog.clone().into_engine(
                &model.model_id,
                model.embedding_dim,
                cached.vectors.clone(),
                ScoreModel::new(scale, bias)?,
            )?;
            self.store
                .put_concept_vectors(&model.model_id, &self.catalog.version, &cached)?;
            cached
        };
        let engine = self.catalog.clone().into_engine(
            &model.model_id,
            model.embedding_dim,
            vectors.vectors,
            ScoreModel::new(vectors.scale, vectors.bias)?,
        )?;
        // Text inference must not hold the lock used by owner decision rematerialization.
        let mut prepared = self.prepared.lock().unwrap();
        *prepared = Some(Prepared {
            model: model.model_id.clone(),
            base: engine.vocabulary().clone(),
            score: ScoreModel::new(vectors.scale, vectors.bias)?,
            engine,
            aliases: AliasIndex::default(),
            seen: HashMap::new(),
            feedback: HashMap::new(),
            learning_dirty: true,
            learning_methods: HashMap::new(),
        });
        self.input_revision.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    pub fn reconcile(&self) -> Result<()> {
        let _run = self.recalculation_lock.lock().unwrap();
        self.reconcile_locked(false)
    }

    /// Missing vectors are remembered too: backfill must not re-read every pending
    /// photo after each new embedding. The writer invalidates only its completed ID.
    pub fn photo_embedded(&self, id: &str) {
        self.input_revision.fetch_add(1, Ordering::Relaxed);
        if let Some(prepared) = self.prepared.lock().unwrap().as_mut() {
            prepared.seen.remove(id);
            prepared.learning_dirty |= prepared.feedback.contains_key(id);
        }
    }

    fn materialize(
        &self,
        inputs: &PhotoInputs,
        counts: &[(String, usize)],
    ) -> Result<Option<recalculation::Changes>> {
        let mut guard = self.prepared.lock().unwrap();
        let Some(prepared) = guard.as_mut() else {
            return Ok(None);
        };
        let mut worked = self.refresh_learning(prepared, inputs)?;
        let aliases = AliasIndex::build(
            prepared.engine.vocabulary(),
            counts.iter().map(|(tag, count)| (tag.as_str(), *count)),
        );
        if prepared.aliases != aliases {
            prepared.engine.set_aliases(&aliases);
            prepared.aliases = aliases;
            prepared.seen.clear();
            worked = true;
        }
        worked |= prepared.seen.len() != inputs.len();
        let mut rows = Vec::new();
        let mut completed = Vec::new();
        let mut changes = recalculation::Changes::default();
        let pending: Vec<_> = inputs
            .iter()
            .filter(|(id, input)| prepared.seen.get(*id) != Some(*input))
            .collect();
        changes.considered_photos = pending.len();
        changes.model.clone_from(&prepared.model);
        // Read a bounded batch before scoring. Interleaving database page reads
        // with one GEMM scratch allocation per photo fragments worker heaps.
        for chunk in pending.chunks(256) {
            worked = true;
            let mut embedded = Vec::with_capacity(chunk.len());
            for &(id, input) in chunk {
                if let Some(embedding) = self
                    .store
                    .get(id, &prepared.model, 0)?
                    .filter(|e| e.thumbnail_version == input.version)
                {
                    embedded.push((id, input, embedding));
                }
                completed.push((id.clone(), input.clone()));
            }
            changes.scored_photos += embedded.len();
            for ((id, input, _), tags) in embedded.iter().zip(tag_batch(prepared, &embedded)) {
                let tags = tags?;
                changes.compare(self.store.auto_tags(id)?.as_ref(), &tags);
                rows.push((
                    (*id).clone(),
                    MaterializedTags {
                        enabled: input.enabled,
                        model_id: prepared.model.clone(),
                        vocabulary_version: self.catalog.version.clone(),
                        thumbnail_version: input.version,
                        tags,
                    },
                ));
            }
        }
        self.store.put_auto_tags(&rows)?;
        prepared.seen.retain(|id, _| inputs.contains_key(id));
        prepared.seen.extend(completed);
        Ok(worked.then_some(changes))
    }

    /// Keep Concept examples fitted for the existing learning/rollback path,
    /// but never materialize a parallel zero-shot/learned guess on a gallery
    /// using Suggested promotion. Owner reads project directly from the same
    /// source even while this disposable status cache is being refreshed.
    fn materialize_promotions(&self, inputs: &PhotoInputs) -> Result<recalculation::Changes> {
        use super::suggestions::{self, promotion};
        if let Some(prepared) = self.prepared.lock().unwrap().as_mut() {
            self.refresh_learning(prepared, inputs)?;
        }
        let service = suggestions::service().context("Suggested tags unavailable")?;
        let evidence = promotion::snapshot()?;
        let suggested = service.store.all()?.into_iter().collect::<HashMap<_, _>>();
        let previous = self
            .store
            .all_auto_tags()?
            .into_iter()
            .collect::<HashMap<_, _>>();
        let mut changes = recalculation::Changes {
            considered_photos: inputs.len(),
            model: suggestions::VERSION.to_owned(),
            ..Default::default()
        };
        let mut rows = Vec::with_capacity(inputs.len());
        for (id, input) in inputs {
            let current = suggested.get(id).filter(|row| {
                row.version == suggestions::VERSION && row.thumbnail_version == input.version
            });
            let tags = if input.enabled {
                if let Some(row) = current {
                    let authored = input
                        .tags
                        .iter()
                        .map(|tag| super::tag_feedback::concept_id(tag))
                        .collect::<std::collections::HashSet<_>>();
                    promotion::project(&row.labels, &evidence, |concept| {
                        authored.contains(concept)
                            || input.rejections.iter().any(|id| id == concept)
                    })
                    .auto
                } else {
                    Vec::new()
                }
            } else {
                Vec::new()
            };
            changes.scored_photos += usize::from(!input.enabled || current.is_some());
            changes.compare(previous.get(id), &tags);
            rows.push((
                id.clone(),
                MaterializedTags {
                    enabled: input.enabled,
                    model_id: suggestions::VERSION.into(),
                    vocabulary_version: promotion::POLICY.into(),
                    thumbnail_version: input.version,
                    tags,
                },
            ));
        }
        self.store.put_auto_tags(&rows)?;
        Ok(changes)
    }

    pub fn status(&self, id: &str, version: u32, enabled: bool) -> Result<AutoTagStatus> {
        if !enabled {
            return Ok(AutoTagStatus::default());
        }
        let model = self.store.model()?;
        let row = self.store.auto_tags(id)?.filter(|row| {
            row.enabled
                && row.thumbnail_version == version
                && row.vocabulary_version == self.catalog.version
                && model.as_ref().is_some_and(|m| m.model_id == row.model_id)
        });
        Ok(AutoTagStatus {
            auto_tags_pending: row.is_none(),
            auto_tags: row.map_or_else(Vec::new, |r| r.tags),
            auto_tags_enabled: true,
            ..Default::default()
        })
    }
}

fn tag_batch(
    prepared: &Prepared,
    embedded: &[(&String, &Input, StoredEmbedding)],
) -> Vec<Result<Vec<StoredAutoTag>>> {
    let names: Vec<_> = embedded
        .iter()
        .map(|(_, input, _)| {
            (
                input.tags.iter().map(String::as_str).collect::<Vec<_>>(),
                input
                    .rejections
                    .iter()
                    .map(String::as_str)
                    .collect::<Vec<_>>(),
            )
        })
        .collect();
    let photos: Vec<_> = embedded
        .iter()
        .zip(&names)
        .map(
            |((_, input, embedding), (user_tags, rejections))| PhotoInput {
                embedding: &embedding.vector,
                user_tags,
                rejections,
                auto_tags_off: !input.enabled,
            },
        )
        .collect();
    prepared
        .engine
        .tag_library(&photos)
        .into_iter()
        .map(|result| {
            Ok(result?
                .into_iter()
                .map(|tag| StoredAutoTag {
                    concept: tag.concept.to_owned(),
                    label: tag.label.to_owned(),
                    confidence: tag.confidence,
                    displayed: tag.placement == Placement::Displayed,
                })
                .collect())
        })
        .collect()
}

fn gallery_inputs() -> Result<(PhotoInputs, TagCounts)> {
    let settings = TREE.store.auto_tag_settings()?;
    let mut rejections = super::tag_feedback::all_rejections()?;
    let state = TREE
        .state
        .read()
        .map_err(|_| anyhow::anyhow!("tree lock poisoned"))?;
    let mut inputs = HashMap::new();
    for slot in state.order.iter() {
        let Some(record) = state
            .get(*slot)
            .filter(|r| r.object_type == ObjectType::Image)
        else {
            continue;
        };
        inputs.insert(
            record.id.to_string(),
            Input {
                version: record.cache_version,
                tags: Vec::new(),
                enabled: settings.enabled(record.id.as_str())?,
                rejections: rejections.remove(record.id.as_str()).unwrap_or_default(),
            },
        );
    }
    let mut counts = Vec::new();
    for (tag, members) in state.query.tags.iter() {
        let mut count = 0;
        for ordinal in members.iter() {
            if let Some(record) = state.slot_for_ordinal(ordinal).and_then(|s| state.get(s))
                && let Some(input) = inputs.get_mut(record.id.as_str())
            {
                input.tags.push(tag.clone());
                count += 1;
            }
        }
        counts.push((tag.clone(), count));
    }
    for input in inputs.values_mut() {
        input.tags.sort();
    }
    Ok((inputs, counts))
}

/// Called only after the response's Owner gate, or behind `GuardAuth`.
pub fn owner_status(id: &str, version: u32) -> Result<Option<AutoTagStatus>> {
    if super::suggestions::promotion_enabled() {
        let enabled = TREE.store.auto_tag_settings()?.enabled(id)?;
        return Ok(Some(
            match super::suggestions::promotion::for_photo(id, version) {
                Ok(photo) => AutoTagStatus {
                    auto_tags: photo.projection.auto,
                    auto_tags_enabled: photo.enabled,
                    auto_tags_pending: photo.pending,
                    auto_tag_mode: Some("suggested"),
                },
                Err(_) => AutoTagStatus {
                    auto_tags_enabled: enabled,
                    auto_tags_pending: enabled,
                    auto_tag_mode: Some("suggested"),
                    ..Default::default()
                },
            },
        ));
    }
    let Some(service) = super::embedding::service() else {
        return Ok(None);
    };
    let enabled = TREE.store.auto_tag_settings()?.enabled(id)?;
    let mut status = service.auto_tags.get().map_or_else(
        || {
            Ok::<_, anyhow::Error>(Some(AutoTagStatus {
                auto_tags_enabled: enabled,
                auto_tags_pending: enabled,
                ..Default::default()
            }))
        },
        |tags| {
            Ok(Some(tags.status(id, version, enabled).unwrap_or_else(
                |error| {
                    log::warn!("Could not read derived Auto tags: {error:#}");
                    AutoTagStatus {
                        auto_tags_enabled: enabled,
                        auto_tags_pending: enabled,
                        ..Default::default()
                    }
                },
            )))
        },
    )?;
    // Authored decisions win even if derived storage is stale or the worker is offline.
    if let Some(status) = &mut status {
        let rejected = super::tag_feedback::rejections_for(id)?;
        let tags = TREE.store.read(|reader| {
            Ok::<_, anyhow::Error>(
                reader
                    .get(id)?
                    .map(|r| r.into_value().tag().iter().cloned().collect())
                    .unwrap_or_default(),
            )
        })?;
        let aliases = super::tag_feedback::concepts_for_tags(&tags);
        status
            .auto_tags
            .retain(|tag| !rejected.contains(&tag.concept) && !aliases.contains(&tag.concept));
    }
    Ok(status)
}

/// Decisions use cached vectors only; ML availability never gates authored changes.
pub fn rematerialize() {
    invalidate();
    if let Some(tags) = super::embedding::service().and_then(|s| s.auto_tags.get())
        && let Err(error) = tags.reconcile()
    {
        log::warn!("Could not rematerialize Auto tags: {error:#}");
    }
    super::embedding::wake();
}

pub fn invalidate() {
    if let Some(tags) = super::embedding::service().and_then(|service| service.auto_tags.get()) {
        tags.input_revision.fetch_add(1, Ordering::Relaxed);
    }
}

mod learning;
#[cfg(all(test, target_os = "linux"))]
mod memory_tests;
pub mod recalculation;
pub mod review;
#[cfg(test)]
mod tests;
