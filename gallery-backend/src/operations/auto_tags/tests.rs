use super::*;
use crate::operations::embedding::client::ImageEmbedding;
use crate::storage::{DataStore, embeddings::StoredEmbedding};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Fake(AtomicUsize);
impl Embedder for Fake {
    fn info(&self) -> Result<ModelInfo> {
        unreachable!()
    }
    fn embed_image(&self, _: Vec<u8>) -> Result<ImageEmbedding> {
        panic!("photos must not be re-embedded")
    }
    fn embed_text(&self, _: &str) -> Result<ImageEmbedding> {
        self.0.fetch_add(1, Ordering::Relaxed);
        Ok(ImageEmbedding {
            model_id: BuiltinCatalog::embedded()?.model_id,
            embedding: vec![1.0, 0.0],
        })
    }
}

#[test]
fn public_unrelated_photos_do_not_materialize_fence_or_road() -> Result<()> {
    // Public Open Images V7 dog portrait and camera close-up, embedded by the
    // pinned production tagger CPU image. These are not owner photographs.
    let fixture: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/reference-public-vectors.json"
    )))?;
    let dir = tempfile::tempdir()?;
    let store = EmbeddingStore::open(&dir.path().join("derived.redb"))?;
    let tags = AutoTags::new(store.clone())?;
    let model = ModelInfo {
        model_id: tags.catalog.model_id.clone(),
        embedding_dim: 768,
        device: "CPU".into(),
        logit_scale: Some(1.0),
        logit_bias: Some(-100.0),
    };
    store.set_model(&model)?;
    let mut prompt = vec![0.0; 768];
    prompt[0] = 1.0;
    store.put_concept_vectors(
        &model.model_id,
        &tags.catalog.version,
        &ConceptVectors {
            scale: 1.0,
            bias: -100.0,
            vectors: tags
                .catalog
                .concepts
                .iter()
                .map(|c| (c.id.clone(), prompt.clone()))
                .collect(),
        },
    )?;
    tags.prepare(&model, &Fake(AtomicUsize::new(0)))?;
    let mut inputs = HashMap::new();
    for case in fixture["cases"].as_array().unwrap() {
        let id = case["id"].as_str().unwrap();
        store.put(
            id,
            &model.model_id,
            0,
            &StoredEmbedding {
                thumbnail_version: 1,
                vector: serde_json::from_value(case["vector"].clone())?,
            },
        )?;
        inputs.insert(
            id.to_owned(),
            Input {
                version: 1,
                tags: vec![],
                enabled: true,
                rejections: vec![],
            },
        );
    }
    tags.materialize(&inputs, &[])?;
    for id in inputs.keys() {
        let actual = tags.status(id, 1, true)?.auto_tags;
        assert!(
            !actual.iter().any(|t| t.concept == "fence" && t.displayed),
            "{id}: fence"
        );
        assert!(
            !actual.iter().any(|t| t.concept == "road" && t.displayed),
            "{id}: road"
        );
    }
    Ok(())
}

#[test]
fn quarantined_defaults_still_learn_from_owner_feedback() -> Result<()> {
    for concept in ["snow", "bee", "fish", "insect", "bird", "fruit", "bridge"] {
        check_quarantined_concept_learns_from_owner_feedback(concept)?;
    }
    Ok(())
}

#[test]
fn old_legacy_rows_do_not_revive_held_labels() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let store = EmbeddingStore::open(&dir.path().join("derived.redb"))?;
    let tags = AutoTags::new(store.clone())?;
    let model = ModelInfo {
        model_id: tags.catalog.model_id.clone(),
        embedding_dim: 768,
        device: "CPU".into(),
        logit_scale: None,
        logit_bias: None,
    };
    store.set_model(&model)?;
    let old_version = format!(
        "{}-quarantine-3",
        tags.catalog.version.rsplit_once("-quarantine-").unwrap().0
    );
    store.put_auto_tags(&[(
        "photo".into(),
        MaterializedTags {
            enabled: true,
            model_id: model.model_id,
            vocabulary_version: old_version,
            thumbnail_version: 1,
            tags: ["bird", "insect"]
                .into_iter()
                .map(|label| StoredAutoTag {
                    concept: label.into(),
                    label: label.into(),
                    confidence: 0.9,
                    displayed: true,
                })
                .collect(),
        },
    )])?;
    let status = tags.status("photo", 1, true)?;
    assert!(status.auto_tags_pending && status.auto_tags.is_empty());
    Ok(())
}

#[test]
fn review_reports_the_effective_quarantined_mode() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let store = EmbeddingStore::open(&dir.path().join("derived.redb"))?;
    let mut tags = AutoTags::test_without_references(store.clone())?;
    // A synthetic reference checks reporting without reactivating public heads.
    tags.catalog.references.insert(
        "bookcase".into(),
        serde_json::from_value(serde_json::json!({
            "weights": [1.0, 0.0], "bias": 0.0, "threshold": 0.8
        }))?,
    );
    let model = ModelInfo {
        model_id: tags.catalog.model_id.clone(),
        embedding_dim: 2,
        device: "CPU".into(),
        logit_scale: Some(1.0),
        logit_bias: Some(-100.0),
    };
    store.set_model(&model)?;
    tags.prepare(&model, &Fake(AtomicUsize::new(0)))?;
    tags.materialize(&HashMap::new(), &[])?;
    let guard = tags.prepared.lock().unwrap();
    let prepared = guard.as_ref().unwrap();
    let photo = PhotoInput {
        embedding: &[1.0, 0.0],
        user_tags: &[],
        rejections: &[],
        auto_tags_off: false,
    };
    for concept in ["bridge", "insect", "bird"] {
        assert_eq!(
            prepared.engine.explain(&photo, concept)?.unwrap().decision,
            "inactive"
        );
        assert_eq!(prepared.learning_methods[concept], "inactive", "{concept}");
    }
    for concept in ["animal", "cat", "dog", "food", "bookcase"] {
        assert_eq!(prepared.learning_methods[concept], "builtin", "{concept}");
    }
    let inherited = PhotoInput {
        user_tags: &["bee"],
        ..photo
    };
    assert_eq!(
        prepared
            .engine
            .explain(&inherited, "insect")?
            .unwrap()
            .decision,
        "implied"
    );
    let rejected = PhotoInput {
        rejections: &["insect"],
        ..inherited
    };
    assert_eq!(
        prepared
            .engine
            .explain(&rejected, "insect")?
            .unwrap()
            .decision,
        "rejected"
    );
    Ok(())
}

fn check_quarantined_concept_learns_from_owner_feedback(concept: &str) -> Result<()> {
    let dir = tempfile::tempdir()?;
    let store = EmbeddingStore::open(&dir.path().join("derived.redb"))?;
    let tags = AutoTags::new(store.clone())?;
    assert!(tags.catalog.references.is_empty());
    let model = ModelInfo {
        model_id: tags.catalog.model_id.clone(),
        embedding_dim: 768,
        device: "CPU".into(),
        logit_scale: Some(1.0),
        logit_bias: Some(-100.0),
    };
    store.set_model(&model)?;
    let mut positive = vec![0.0; 768];
    positive[0] = 1.0;
    let mut negative = positive.clone();
    negative[0] = -1.0;
    store.put_concept_vectors(
        &model.model_id,
        &tags.catalog.version,
        &ConceptVectors {
            scale: 1.0,
            bias: -100.0,
            vectors: tags
                .catalog
                .concepts
                .iter()
                .map(|c| (c.id.clone(), positive.clone()))
                .collect(),
        },
    )?;
    tags.prepare(&model, &Fake(AtomicUsize::new(0)))?;
    let mut inputs = HashMap::new();
    for index in 0..10 {
        let id = format!("example-{index}");
        let is_positive = index < 5;
        store.put(
            &id,
            &model.model_id,
            0,
            &StoredEmbedding {
                thumbnail_version: 1,
                vector: if is_positive {
                    positive.clone()
                } else {
                    negative.clone()
                },
            },
        )?;
        inputs.insert(
            id,
            Input {
                version: 1,
                tags: if is_positive {
                    vec![concept.into()]
                } else {
                    vec![]
                },
                enabled: true,
                rejections: if is_positive {
                    vec![]
                } else {
                    vec![concept.into()]
                },
            },
        );
    }
    store.put(
        "target",
        &model.model_id,
        0,
        &StoredEmbedding {
            thumbnail_version: 1,
            vector: positive,
        },
    )?;
    inputs.insert(
        "target".into(),
        Input {
            version: 1,
            tags: vec![],
            enabled: true,
            rejections: vec![],
        },
    );
    tags.materialize(&inputs, &[])?;
    assert_eq!(
        tags.prepared
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .learning_methods[concept],
        "learned"
    );
    assert!(
        tags.status("target", 1, true)?
            .auto_tags
            .iter()
            .any(|tag| tag.concept == concept && tag.displayed)
    );
    assert!(
        !tags
            .status("example-0", 1, true)?
            .auto_tags
            .iter()
            .any(|tag| tag.concept == concept)
    );
    inputs
        .get_mut("target")
        .unwrap()
        .rejections
        .push(concept.into());
    tags.materialize(&inputs, &[])?;
    assert!(
        !tags
            .status("target", 1, true)?
            .auto_tags
            .iter()
            .any(|tag| tag.concept == concept)
    );
    Ok(())
}

#[test]
#[ignore = "explicit frozen public-only embeddings and scratch output required"]
fn materialize_public_precision_sample() -> Result<()> {
    let fixture: serde_json::Value = serde_json::from_slice(&std::fs::read(std::env::var(
        "UROCISSA_PUBLIC_PRECISION_FIXTURE",
    )?)?)?;
    let model: ModelInfo = serde_json::from_value(fixture["info"].clone())?;
    let prompts = serde_json::from_value(fixture["prompts"].clone())?;
    let cases = fixture["cases"]
        .as_array()
        .context("missing public cases")?;
    ensure!(
        cases.len() == 384 && model.embedding_dim == 768,
        "wrong public sample"
    );
    let dir = tempfile::tempdir()?;
    let store = EmbeddingStore::open(&dir.path().join("derived.redb"))?;
    let tags = AutoTags::new(store.clone())?;
    ensure!(
        model.model_id == tags.catalog.model_id,
        "wrong public model"
    );
    store.set_model(&model)?;
    store.put_concept_vectors(
        &model.model_id,
        &tags.catalog.version,
        &ConceptVectors {
            scale: model.logit_scale.context("missing scale")?,
            bias: model.logit_bias.context("missing bias")?,
            vectors: prompts,
        },
    )?;
    tags.prepare(&model, &Fake(AtomicUsize::new(0)))?;
    let mut inputs = HashMap::new();
    for case in cases {
        let id = case["id"].as_str().context("missing public id")?;
        let vector = serde_json::from_value(case["vector"].clone())?;
        store.put(
            id,
            &model.model_id,
            0,
            &StoredEmbedding {
                thumbnail_version: 1,
                vector,
            },
        )?;
        ensure!(
            inputs
                .insert(
                    id.to_owned(),
                    Input {
                        version: 1,
                        tags: vec![],
                        enabled: true,
                        rejections: vec![],
                    }
                )
                .is_none(),
            "duplicate public id"
        );
    }
    tags.materialize(&inputs, &[])?;
    let mut predictions = Vec::new();
    let mut bee_regression_cases = 0;
    let mut bee_regression_failures = 0;
    let mut held_regression_cases = 0;
    for case in cases {
        let id = case["id"].as_str().unwrap();
        let labels = tags
            .status(id, 1, true)?
            .auto_tags
            .into_iter()
            .filter(|tag| tag.displayed)
            .map(|tag| tag.concept)
            .collect::<Vec<_>>();
        // Public Open Images cat/dog portraits, not owner photos. Keep vectors
        // in local scratch; this check runs through native materialization.
        if ["5a659bd701b156e5", "db38f975c9970bde", "1b626af328643fb5"].contains(&id) {
            bee_regression_cases += 1;
            bee_regression_failures += usize::from(labels.iter().any(|label| label == "bee"));
        }
        if std::env::var_os("UROCISSA_HELD_LABEL_REGRESSION").is_some() {
            let held = match id {
                "c971dc7b579a4c8d" | "a78853ab893df8ce" | "a311bdffb7c32780" => Some("insect"),
                "c586b86047062000" | "a924b6b406ef589c" => Some("bird"),
                _ => None,
            };
            if let Some(held) = held {
                held_regression_cases += 1;
                ensure!(
                    !labels.iter().any(|label| label == held),
                    "public negative {id} displayed {held}"
                );
                if id == "c586b86047062000" {
                    ensure!(labels.iter().any(|label| label == "dog"), "dog disappeared");
                }
            }
        }
        predictions.push(serde_json::json!({"id": id, "labels": labels}));
    }
    if std::env::var_os("UROCISSA_BEE_REGRESSION").is_some() {
        ensure!(
            bee_regression_cases == 3,
            "missing public bee regression cases"
        );
        ensure!(
            bee_regression_failures == 0,
            "bee fires on unrelated public photos"
        );
    }
    if std::env::var_os("UROCISSA_HELD_LABEL_REGRESSION").is_some() {
        ensure!(
            held_regression_cases > 0,
            "missing public held-label regression cases"
        );
    }
    std::fs::write(
        std::env::var("UROCISSA_PUBLIC_PRECISION_OUTPUT")?,
        serde_json::to_vec(&predictions)?,
    )?;
    Ok(())
}

#[test]
fn cached_concepts_rematerialize_without_photo_or_text_inference() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let store = EmbeddingStore::open(&dir.path().join("derived.redb"))?;
    let tags = AutoTags::test_without_references(store.clone())?;
    let model = ModelInfo {
        model_id: tags.catalog.model_id.clone(),
        embedding_dim: 2,
        device: "CPU".into(),
        logit_scale: Some(10.0),
        logit_bias: Some(0.0),
    };
    store.set_model(&model)?;
    let fake = Fake(AtomicUsize::new(0));
    tags.prepare(&model, &fake)?;
    assert_eq!(fake.0.load(Ordering::Relaxed), tags.catalog.concepts.len());
    let input = |enabled| {
        HashMap::from([(
            "photo".into(),
            Input {
                version: 3,
                tags: vec![],
                enabled,
                rejections: vec![],
            },
        )])
    };
    tags.materialize(&input(true), &[])?;
    assert!(tags.status("photo", 3, true)?.auto_tags_pending);
    store.put(
        "photo",
        &model.model_id,
        0,
        &StoredEmbedding {
            thumbnail_version: 3,
            vector: vec![1.0, 0.0],
        },
    )?;
    tags.photo_embedded("photo");
    tags.materialize(&input(true), &[])?;
    let original = tags.status("photo", 3, true)?.auto_tags;
    assert!(!original.is_empty());
    assert!(original.iter().any(|t| t.displayed));
    assert!(tags.status("photo", 4, true)?.auto_tags_pending);
    assert!(tags.status("photo", 3, false)?.auto_tags.is_empty());
    tags.materialize(&input(false), &[])?;
    assert!(tags.status("photo", 3, true)?.auto_tags_pending);
    tags.materialize(&input(true), &[])?;
    assert_eq!(tags.status("photo", 3, true)?.auto_tags, original);
    // Library aliases and per-photo User tags rematerialize without inference.
    tags.materialize(&input(true), &[("Cat".into(), 1)])?;
    assert!(
        tags.status("photo", 3, true)?
            .auto_tags
            .iter()
            .any(|t| t.concept == "cat" && t.label == "Cat")
    );
    let mut aliased = input(true);
    aliased.get_mut("photo").unwrap().tags.push("cat".into());
    tags.materialize(&aliased, &[("Cat".into(), 1)])?;
    assert!(
        !tags
            .status("photo", 3, true)?
            .auto_tags
            .iter()
            .any(|t| t.concept == "cat")
    );
    tags.materialize(&input(true), &[])?;
    let restarted = AutoTags::test_without_references(store.clone())?;
    restarted.prepare(&model, &fake)?;
    assert_eq!(fake.0.load(Ordering::Relaxed), tags.catalog.concepts.len());
    // New vocabulary release reuses photo vectors, but prepares its Concepts once.
    let mut next = AutoTags::test_without_references(store)?;
    next.catalog.version.push_str("-next");
    next.prepare(&model, &fake)?;
    assert!(next.status("photo", 3, true)?.auto_tags_pending);
    next.materialize(&input(true), &[])?;
    assert_eq!(next.status("photo", 3, true)?.auto_tags, original);
    assert_eq!(
        fake.0.load(Ordering::Relaxed),
        tags.catalog.concepts.len() * 2
    );
    Ok(())
}

#[test]
fn preferences_survive_derived_file_loss_without_changing_v6() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("authored.redb");
    let main = DataStore::initialize_empty(&path)?;
    assert!(main.auto_tag_settings()?.enabled("photo")?);
    main.set_auto_tags_enabled(&["photo"], false)?;
    let derived = dir.path().join("derived.redb");
    drop(EmbeddingStore::open(&derived)?);
    std::fs::remove_file(derived)?;
    drop(main);
    let main = DataStore::open(&path)?;
    assert!(!main.auto_tag_settings()?.enabled("photo")?);
    main.set_auto_tags_enabled(&["photo"], true)?;
    assert!(main.auto_tag_settings()?.enabled("photo")?);
    // An old reader still sees the frozen, unchanged records table.
    assert_eq!(main.read(|r| Ok::<_, anyhow::Error>(r.iter()?.count()))?, 0);
    Ok(())
}

#[test]
fn rejection_survives_recompute_vocabulary_model_changes_and_derived_rebuild() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let main_path = dir.path().join("main.redb");
    let main = DataStore::initialize_empty(&main_path)?;
    main.write(|writer| writer.reject_auto_tag("photo", "cat"))?;
    let mut input = HashMap::from([(
        "photo".into(),
        Input {
            version: 1,
            tags: vec![],
            enabled: true,
            rejections: main.auto_tag_rejections_for("photo")?,
        },
    )]);
    drop(main);
    let path = dir.path().join("derived.redb");
    let mut original = None;
    for round in 0..3 {
        let main = DataStore::open(&main_path)?;
        input.get_mut("photo").unwrap().rejections = main.auto_tag_rejections_for("photo")?;
        let store = EmbeddingStore::open(&path)?;
        let mut tags = AutoTags::test_without_references(store.clone())?;
        tags.catalog.version = format!("{}-{round}", tags.catalog.version);
        tags.catalog.model_id = format!("{}-{round}", tags.catalog.model_id);
        let model = ModelInfo {
            model_id: tags.catalog.model_id.clone(),
            embedding_dim: 2,
            device: "CPU".into(),
            logit_scale: Some(10.0),
            logit_bias: Some(0.0),
        };
        store.set_model(&model)?;
        store.put_concept_vectors(
            &model.model_id,
            &tags.catalog.version,
            &crate::storage::auto_tags::ConceptVectors {
                scale: 10.0,
                bias: 0.0,
                vectors: tags
                    .catalog
                    .concepts
                    .iter()
                    .map(|c| (c.id.clone(), vec![1.0, 0.0]))
                    .collect(),
            },
        )?;
        store.put(
            "photo",
            &model.model_id,
            0,
            &StoredEmbedding {
                thumbnail_version: 1,
                vector: vec![1.0, 0.0],
            },
        )?;
        let fake = Fake(AtomicUsize::new(0));
        tags.prepare(&model, &fake)?;
        for _ in 0..2 {
            tags.materialize(&input, &[])?;
        }
        let result = tags.status("photo", 1, true)?.auto_tags;
        assert!(!result.is_empty());
        assert!(!result.iter().any(|t| t.concept == "cat"));
        if let Some(previous) = &original {
            assert_eq!(&result, previous);
        }
        original = Some(result);
        assert_eq!(fake.0.load(Ordering::Relaxed), 0);
        drop(tags);
        drop(store);
        // Only a disposable test file is removed; authored data stays intact.
        std::fs::remove_file(&path)?;
    }
    Ok(())
}

#[test]
fn slow_text_preparation_never_blocks_decision_rematerialization() -> Result<()> {
    use std::{
        sync::{Arc, mpsc},
        time::{Duration, Instant},
    };
    struct Slow {
        started: mpsc::SyncSender<()>,
        release: Mutex<Option<mpsc::Receiver<()>>>,
    }
    impl Embedder for Slow {
        fn info(&self) -> Result<ModelInfo> {
            unreachable!()
        }
        fn embed_image(&self, _: Vec<u8>) -> Result<ImageEmbedding> {
            panic!("no image inference")
        }
        fn embed_text(&self, _: &str) -> Result<ImageEmbedding> {
            if let Some(release) = self.release.lock().unwrap().take() {
                self.started.send(())?;
                let _ = release.recv_timeout(Duration::from_secs(2));
            }
            Ok(ImageEmbedding {
                model_id: BuiltinCatalog::embedded()?.model_id,
                embedding: vec![1.0, 0.0],
            })
        }
    }
    let dir = tempfile::tempdir()?;
    let store = EmbeddingStore::open(&dir.path().join("derived.redb"))?;
    let tags = Arc::new(AutoTags::test_without_references(store)?);
    let (started_tx, started_rx) = mpsc::sync_channel(1);
    let (release_tx, release_rx) = mpsc::sync_channel(1);
    let worker_tags = tags.clone();
    let worker = std::thread::spawn(move || {
        worker_tags.prepare(
            &ModelInfo {
                model_id: worker_tags.catalog.model_id.clone(),
                embedding_dim: 2,
                device: "CPU".into(),
                logit_scale: Some(10.0),
                logit_bias: Some(0.0),
            },
            &Slow {
                started: started_tx,
                release: Mutex::new(Some(release_rx)),
            },
        )
    });
    started_rx.recv_timeout(Duration::from_secs(2))?;
    let start = Instant::now();
    tags.materialize(&HashMap::new(), &[])?;
    let elapsed = start.elapsed();
    let _ = release_tx.send(());
    worker.join().unwrap()?;
    ensure!(
        elapsed < Duration::from_millis(250),
        "decision waited for text inference: {elapsed:?}"
    );
    Ok(())
}

fn learning_fixture(
    count: usize,
    dim: usize,
) -> Result<(tempfile::TempDir, AutoTags, PhotoInputs, ModelInfo)> {
    let dir = tempfile::tempdir()?;
    let store = EmbeddingStore::open(&dir.path().join("derived.redb"))?;
    let tags = AutoTags::test_without_references(store.clone())?;
    let model = ModelInfo {
        model_id: tags.catalog.model_id.clone(),
        embedding_dim: dim,
        device: "CPU".into(),
        logit_scale: Some(10.0),
        logit_bias: Some(-5.0),
    };
    store.set_model(&model)?;
    let mut vector = vec![0.0; dim];
    vector[dim - 1] = 1.0;
    store.put_concept_vectors(
        &model.model_id,
        &tags.catalog.version,
        &ConceptVectors {
            scale: 10.0,
            bias: -5.0,
            vectors: tags
                .catalog
                .concepts
                .iter()
                .map(|c| (c.id.clone(), vector.clone()))
                .collect(),
        },
    )?;
    tags.prepare(&model, &Fake(AtomicUsize::new(0)))?;
    let mut inputs = HashMap::new();
    for i in 0..count {
        let id = format!("{i:064x}");
        let mut vector = vec![0.0; dim];
        vector[usize::from((5..10).contains(&i))] = 1.0;
        store.put(
            &id,
            &model.model_id,
            0,
            &StoredEmbedding {
                thumbnail_version: 1,
                vector,
            },
        )?;
        inputs.insert(
            id,
            Input {
                version: 1,
                tags: if i < 4 { vec!["Moka".into()] } else { vec![] },
                enabled: true,
                rejections: vec![],
            },
        );
    }
    Ok((dir, tags, inputs, model))
}

#[test]
fn batched_materialization_matches_individual_predictions_across_chunks() -> Result<()> {
    let (_dir, tags, mut inputs, model) = learning_fixture(513, 3)?;
    for (index, input) in inputs.values_mut().enumerate() {
        input.enabled = index % 13 != 0;
        if index % 7 == 0 {
            input.rejections.push("cat".into());
        }
        if index % 19 == 0 {
            input.version = 2; // A stale embedding must not shift adjacent results.
        }
    }
    inputs.insert(
        "missing-embedding".into(),
        Input {
            version: 1,
            tags: vec![],
            enabled: true,
            rejections: vec![],
        },
    );
    assert!(tags.materialize(&inputs, &[])?.is_some());
    assert!(tags.materialize(&inputs, &[])?.is_none());
    let guard = tags.prepared.lock().unwrap();
    let prepared = guard.as_ref().unwrap();
    for (id, input) in &inputs {
        let Some(embedding) = tags
            .store
            .get(id, &model.model_id, 0)?
            .filter(|embedding| embedding.thumbnail_version == input.version)
        else {
            assert!(tags.store.auto_tags(id)?.is_none());
            continue;
        };
        let user_tags: Vec<_> = input.tags.iter().map(String::as_str).collect();
        let rejections: Vec<_> = input.rejections.iter().map(String::as_str).collect();
        let expected: Vec<_> = prepared
            .engine
            .tag_photo(&PhotoInput {
                embedding: &embedding.vector,
                user_tags: &user_tags,
                rejections: &rejections,
                auto_tags_off: !input.enabled,
            })?
            .into_iter()
            .map(|tag| StoredAutoTag {
                concept: tag.concept.to_owned(),
                label: tag.label.to_owned(),
                confidence: tag.confidence,
                displayed: tag.placement == Placement::Displayed,
            })
            .collect();
        let actual = tags.store.auto_tags(id)?.unwrap();
        assert_eq!(actual.tags, expected, "photo {id}");
        assert_eq!(actual.enabled, input.enabled);
        assert_eq!(actual.thumbnail_version, input.version);
    }
    Ok(())
}

#[test]
fn feedback_retrains_all_photos_and_rebuilds_identical_derived_predictions() -> Result<()> {
    use crate::operations::autotag::learning::personal_id;
    let (dir, tags, mut inputs, model) = learning_fixture(12, 3)?;
    let target = format!("{:064x}", 10);
    let concept = personal_id("Moka");
    tags.materialize(&inputs, &[])?;
    assert_eq!(
        tags.prepared
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .learning_methods[&concept],
        "inactive"
    );
    let fires = |tags: &AutoTags| -> Result<bool> {
        Ok(tags
            .status(&target, 1, true)?
            .auto_tags
            .iter()
            .any(|t| t.concept == concept))
    };
    tags.materialize(&inputs, &[])?;
    assert!(!fires(&tags)?);
    inputs
        .get_mut(&format!("{:064x}", 4))
        .unwrap()
        .tags
        .push("Moka".into());
    // A newly authored tag invalidates every photo, not just the edited one.
    let changes = tags.materialize(&inputs, &[])?.unwrap();
    assert!(changes.added > 0);
    assert_eq!(
        tags.prepared
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .learning_methods[&concept],
        "similarity"
    );
    assert!(fires(&tags)?);
    for i in 5..10 {
        inputs
            .get_mut(&format!("{i:064x}"))
            .unwrap()
            .rejections
            .push(concept.clone());
    }
    tags.materialize(&inputs, &[])?;
    assert!(fires(&tags)?);
    // Personal Concepts keep matching by example; Rejections tighten that match directly.
    assert_eq!(
        tags.prepared
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .learning_methods[&concept],
        "similarity"
    );
    inputs
        .get_mut(&target)
        .unwrap()
        .rejections
        .push(concept.clone());
    let changes = tags.materialize(&inputs, &[])?.unwrap();
    assert!(changes.removed > 0);
    assert!(!fires(&tags)?);
    let weights = tags
        .store
        .learning(&model.model_id, &tags.catalog.version)?;
    assert_eq!(weights.as_ref().unwrap().method(&concept), "similarity");
    let original = tags
        .store
        .all_auto_tags()?
        .into_iter()
        .map(|(id, row)| (id, row.tags))
        .collect::<std::collections::BTreeMap<_, _>>();
    let vectors = tags
        .store
        .concept_vectors(&model.model_id, &tags.catalog.version)?
        .unwrap();
    let embeddings = tags.store.embeddings(&model.model_id)?;
    let vocabulary = tags.catalog.version.clone();
    drop(tags);
    // Delete only this test's derived file. Re-embedding supplies the same model vectors;
    // no saved coefficients, prototypes or materialized tags survive this step.
    let path = dir.path().join("derived.redb");
    std::fs::remove_file(&path)?;
    let store = EmbeddingStore::open(&path)?;
    store.set_model(&model)?;
    store.put_concept_vectors(&model.model_id, &vocabulary, &vectors)?;
    for (id, embedding) in embeddings {
        store.put(&id, &model.model_id, 0, &embedding)?;
    }
    let rebuilt = AutoTags::test_without_references(store)?;
    rebuilt.prepare(&model, &Fake(AtomicUsize::new(0)))?;
    rebuilt.materialize(&inputs, &[])?;
    assert_eq!(
        rebuilt
            .store
            .learning(&model.model_id, &rebuilt.catalog.version)?,
        weights
    );
    let results = rebuilt
        .store
        .all_auto_tags()?
        .into_iter()
        .map(|(id, row)| (id, row.tags))
        .collect::<std::collections::BTreeMap<_, _>>();
    assert_eq!(results, original);
    // A restart also retrains rather than trusting persisted coefficients.
    let restarted = AutoTags::test_without_references(rebuilt.store.clone())?;
    restarted.prepare(&model, &Fake(AtomicUsize::new(0)))?;
    restarted.materialize(&inputs, &[])?;
    assert!(!fires(&restarted)?);
    // Removing one of the five positives closes the personal gate again.
    inputs.get_mut(&format!("{:064x}", 0)).unwrap().tags.clear();
    rebuilt.materialize(&inputs, &[])?;
    assert!(!fires(&rebuilt)?);
    assert!(
        rebuilt
            .status(&format!("{:064x}", 11), 1, true)?
            .auto_tags
            .iter()
            .all(|t| t.concept != concept)
    );
    assert!(
        rebuilt
            .store
            .learning(&model.model_id, &rebuilt.catalog.version)?
            .unwrap()
            .classifiers
            .is_empty()
    );
    Ok(())
}

#[test]
#[ignore = "explicit local release-profile performance check"]
fn learning_recompute_benchmark() -> Result<()> {
    use std::time::{Duration, Instant};
    let (_dir, tags, mut inputs, _) = learning_fixture(7_100, 768)?;
    tags.materialize(&inputs, &[])?;
    inputs
        .get_mut(&format!("{:064x}", 4))
        .unwrap()
        .tags
        .push("Moka".into());
    let concept = crate::operations::autotag::learning::personal_id("Moka");
    for i in 5..10 {
        inputs
            .get_mut(&format!("{i:064x}"))
            .unwrap()
            .rejections
            .push(concept.clone());
    }
    let start = Instant::now();
    tags.materialize(&inputs, &[])?;
    let elapsed = start.elapsed();
    eprintln!(
        "Learning + materialization: 7100 photos x 768 dimensions, {} built-ins + 1 personal, {elapsed:?}",
        tags.catalog.concepts.len()
    );
    assert!(elapsed < Duration::from_secs(1), "{elapsed:?}");
    assert!(
        tags.status(&format!("{:064x}", 10), 1, true)?
            .auto_tags
            .iter()
            .any(|t| t.concept == concept)
    );
    Ok(())
}
