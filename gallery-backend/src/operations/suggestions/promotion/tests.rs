use super::*;
use crate::public::structure::{
    abstract_data::AbstractData,
    image::{ImageCombined, ImageMetadata},
    object::{ObjectSchema, ObjectType},
};
use crate::storage::suggestion_feedback::SuggestionReview;

#[test]
fn distinct_owner_support_and_precision_gate() {
    for (accepted, rejected, promoted) in [
        (0, 0, false),
        (9, 0, false),
        (10, 0, true),
        (9, 1, true),
        (8, 2, false),
        (17, 3, true),
        (16, 3, false),
    ] {
        assert_eq!(
            Gate::new("dog", accepted, rejected, false).promoted,
            promoted
        );
    }
    assert!(!Gate::new("dog", 100, 0, true).promoted);
    for held in REGRESSION_HOLDS {
        assert!(!Gate::new(held, 100, 0, false).promoted);
    }
}

#[test]
fn persisted_evidence_never_infers_a_review_from_an_authored_tag_or_veto() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("index.redb");
    let store = DataStore::initialize_empty(&path)?;
    let concept = concept_id("backpack");
    for n in 0..13 {
        let id = arrayvec::ArrayString::<64>::from(&format!("{n:064x}")).unwrap();
        let mut record = AbstractData::Image(ImageCombined {
            object: ObjectSchema::new(id, ObjectType::Image),
            metadata: ImageMetadata::new(id, 10, 32, 24, "jpg".into()),
        });
        record.set_cache_version(7);
        if n != 9 && n != 11 {
            record.tag_mut().insert("BACKPACK".into());
        }
        store.write(|writer| -> Result<()> {
            writer.insert(&record)?;
            if n == 9 || n == 11 {
                writer.reject_auto_tag(id.as_str(), &concept)?;
            }
            if n < 10 || n == 12 {
                let review = SuggestionReview {
                    label: "backpack".into(),
                    version: VERSION.into(),
                    thumbnail_version: if n == 12 { 6 } else { 7 },
                    accepted: n != 9,
                };
                writer.set_suggestion_review(id.as_str(), &concept, Some(&review))?;
                // Replayed submissions and old alias keys for the same photo are one vote.
                writer.set_suggestion_review(id.as_str(), &concept, Some(&review))?;
                if n == 0 {
                    writer.set_suggestion_review(id.as_str(), "historical-key", Some(&review))?;
                }
            }
            Ok(())
        })?;
    }
    let gate = Snapshot::read(&store)?.gate(&concept);
    assert_eq!((gate.accepted, gate.rejected, gate.promoted), (9, 1, true));
    // A failed transaction cannot change a review independently of its authorship.
    let key = format!("{:064x}", 9);
    let aborted: Result<()> = store.write(|writer| {
        writer.clear_auto_tag_rejection(&key, &concept)?;
        writer.set_suggestion_review(&key, &concept, None)?;
        anyhow::bail!("abort")
    });
    assert!(aborted.is_err());
    assert_eq!(Snapshot::read(&store)?.gate(&concept), gate);
    store.set_suggestion_promotion_paused(&concept, true)?;
    drop(store);
    let store = DataStore::open(&path)?;
    let paused = Snapshot::read(&store)?.gate(&concept);
    assert!(paused.paused && !paused.promoted);
    assert_eq!((paused.accepted, paused.rejected), (9, 1));
    store.set_suggestion_promotion_paused(&concept, false)?;
    assert_eq!(Snapshot::read(&store)?.gate(&concept), gate);
    // Simulate an older writer that knows only the Rejection table. The next
    // reader must not count a cleared old rejection or an unproven correction.
    store.write(|writer| writer.clear_auto_tag_rejection(&key, &concept))?;
    let undone = Snapshot::read(&store)?.gate(&concept);
    assert_eq!(
        (undone.accepted, undone.rejected, undone.promoted),
        (9, 0, false)
    );
    Ok(())
}

#[test]
fn frozen_public_regressions_cannot_bypass_gates() -> Result<()> {
    // Exact mapped labels returned by the retained, networkless local worker
    // on the original public .32/.34 negatives and 20 verified pairs. These
    // are fixed vetoes, NOT owner reviews or grounds for promoting a label.
    let fixture: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/suggestion-promotion-regressions.json"
    )))?;
    assert_eq!(fixture["sourceVersion"], VERSION);
    let mut evidence = Snapshot::default();
    for label in super::super::allowed_labels() {
        evidence.counts.insert(concept_id(label), (100, 0));
    }
    let mut lost = 0;
    let mut cases = 0;
    for row in fixture["cases"].as_array().unwrap() {
        cases += 1;
        let labels: Vec<String> = serde_json::from_value(row["labels"].clone())?;
        let projected = project(&labels, &evidence, |_| false);
        let auto = projected
            .auto
            .iter()
            .map(|tag| tag.concept.as_str())
            .collect::<HashSet<_>>();
        assert!(!auto.contains("bird") && !auto.contains("insect"));
        if let Some(absent) = row["absent"].as_array() {
            for label in absent {
                assert!(!auto.contains(label.as_str().unwrap()));
            }
        }
        if let Some(targets) = row["baselineTargets"].as_array() {
            for label in targets {
                let label = label.as_str().unwrap();
                if !labels.iter().any(|value| value == label) {
                    assert!(REGRESSION_HOLDS.contains(&label));
                    lost += 1;
                } else if !REGRESSION_HOLDS.contains(&label) {
                    assert!(auto.contains(label));
                }
            }
        }
        if row["id"] == "46a739a7d6d7c7e1" {
            assert!(auto.contains("dog"));
            assert!(projected.suggested.contains(&"bird".to_owned()));
        }
        let abstained = project(&labels, &Snapshot::default(), |_| false);
        assert!(abstained.auto.is_empty());
    }
    assert_eq!((cases, lost), (25, 1));
    Ok(())
}
