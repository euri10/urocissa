use super::*;
use crate::{
    operations::suggestions::{self, VERSION},
    public::structure::expression::{FilterValue, TagSource},
    storage::suggestions::{SuggestedTags, SuggestionStore},
};
use serde_json::json;

async fn labels(client: &Client) -> Vec<String> {
    let response = owner(client.get(format!("/get/suggested-tags/{PUBLIC}")), true)
        .dispatch()
        .await;
    assert_eq!(response.status(), Status::Ok);
    response.into_json::<Value>().await.unwrap()["suggestedTags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect()
}

async fn source_count(client: &Client, name: &str, source: TagSource) -> usize {
    let response = owner(
        client.post("/get/prefetch").json(&Expression::And(vec![
            Expression::Tag(FilterValue::Value(name.into())),
            Expression::Source(source),
        ])),
        true,
    )
    .dispatch()
    .await;
    assert_eq!(response.status(), Status::Ok);
    response
        .into_json::<PrefetchReturn>()
        .await
        .unwrap()
        .prefetch
        .data_length
}

#[expect(
    clippy::too_many_lines,
    reason = "Single private/visitor Suggested fixture sequence"
)]
pub(super) async fn checks(client: &Client) {
    let store = SuggestionStore::open(
        &crate::public::constant::storage::get_data_path().join("db/suggestions.redb"),
    )
    .unwrap();
    let auto_store = crate::operations::embedding::service()
        .unwrap()
        .auto_tags
        .get()
        .unwrap()
        .test_store();
    let catalog = crate::operations::autotag::BuiltinCatalog::embedded().unwrap();
    auto_store
        .put_auto_tags(&[(
            PUBLIC.into(),
            crate::storage::auto_tags::MaterializedTags {
                enabled: true,
                model_id: catalog.model_id,
                vocabulary_version: catalog.version,
                thumbnail_version: 7,
                tags: vec![crate::storage::auto_tags::StoredAutoTag {
                    concept: "cat".into(),
                    label: "cat".into(),
                    confidence: 0.9,
                    displayed: true,
                }],
            },
        )])
        .unwrap();
    // With a previous Suggested cache file but no active service, abstain
    // rather than reviving the legacy cached prediction.
    let unavailable = auto(client, PUBLIC).await;
    assert_eq!(unavailable["autoTagMode"], "suggested");
    assert_eq!(unavailable["autoTags"], json!([]));
    assert_eq!(unavailable["autoTagsPending"], true);
    assert_eq!(source_count(client, "cat", TagSource::Auto).await, 0);
    suggestions::install_test_service(store.clone());
    let row = SuggestedTags {
        version: VERSION.into(),
        thumbnail_version: 7,
        labels: vec!["umbrella".into(), "backpack".into(), "cat".into()],
    };
    store.put(PUBLIC, &row).unwrap();
    store
        .put(
            PRIVATE,
            &SuggestedTags {
                thumbnail_version: 6,
                ..row.clone()
            },
        )
        .unwrap();

    for request in [
        client.get(format!("/get/suggested-tags/{PUBLIC}")),
        client
            .get(format!("/get/suggested-tags/{PUBLIC}"))
            .header(Header::new("x-album-id", ALBUM))
            .header(Header::new("x-share-id", "fixture-share")),
    ] {
        assert_eq!(request.dispatch().await.status(), Status::Unauthorized);
    }
    assert_eq!(labels(client).await, vec!["umbrella", "backpack", "cat"]);
    assert_eq!(
        source_count(client, "umbrella", TagSource::Suggested).await,
        1
    );
    assert_eq!(source_count(client, "umbrella", TagSource::Auto).await, 0);
    // Even a valid-looking legacy cached prediction cannot become Auto now.
    assert_eq!(source_count(client, "cat", TagSource::Auto).await, 0);
    assert_eq!(source_count(client, "cat", TagSource::Suggested).await, 1);
    let facets = owner(client.get("/get/get-search-facets"), true)
        .dispatch()
        .await
        .into_json::<Value>()
        .await
        .unwrap();
    assert!(
        facets["tags"]
            .as_array()
            .unwrap()
            .iter()
            .any(|facet| facet["value"] == "umbrella" && facet["suggestedCount"] == 1)
    );
    if crate::router::fairing::guard_gallery::public_gallery_enabled() {
        let public = client
            .get("/get/get-search-facets")
            .dispatch()
            .await
            .into_string()
            .await
            .unwrap();
        assert!(!public.contains("umbrella") && !public.contains("suggestedCount"));
        let response = client
            .post("/get/prefetch")
            .json(&Expression::Source(TagSource::Suggested))
            .dispatch()
            .await;
        assert_eq!(response.status(), Status::Forbidden);
    }

    for (label, action) in [("umbrella", "reject"), ("backpack", "confirm")] {
        let response = owner(
            client.put("/put/concept_candidate_decision").json(&json!({
                "hash": PUBLIC, "label": label, "action": action,
                "suggestionReview": true, "thumbnailVersion": 7
            })),
            true,
        )
        .dispatch()
        .await;
        assert_eq!(response.status(), Status::Ok);
    }
    // Reprocessing the same photo cannot restore an owner decision.
    store.put(PUBLIC, &row).unwrap();
    assert_eq!(labels(client).await, vec!["cat"]);
    assert_eq!(
        source_count(client, "umbrella", TagSource::Suggested).await,
        0
    );
    assert_eq!(
        source_count(client, "backpack", TagSource::Suggested).await,
        0
    );
    assert_eq!(source_count(client, "backpack", TagSource::User).await, 1);
    assert!(
        TREE.store
            .auto_tag_rejections_for(PUBLIC)
            .unwrap()
            .contains(&crate::operations::tag_feedback::concept_id("umbrella"))
    );
    promotion_checks(client, &store).await;
}

async fn decision(
    client: &Client,
    hash: &str,
    label: &str,
    action: &str,
    version: u32,
    reviewed: bool,
) -> Status {
    owner(
        client.put("/put/concept_candidate_decision").json(&json!({
            "hash": hash, "label": label, "action": action,
            "suggestionReview": reviewed, "thumbnailVersion": version,
        })),
        true,
    )
    .dispatch()
    .await
    .status()
}

async fn gate(client: &Client, label: &str) -> Value {
    let response = owner(
        client
            .post(format!("/get/prefetch?review_concept={label}"))
            .json(&Value::Null),
        true,
    )
    .dispatch()
    .await;
    assert_eq!(response.status(), Status::Ok);
    response.into_json::<Value>().await.unwrap()["conceptReview"]["promotion"].clone()
}

async fn auto(client: &Client, hash: &str) -> Value {
    owner(client.get(format!("/get/auto-tags/{hash}")), true)
        .dispatch()
        .await
        .into_json::<Value>()
        .await
        .unwrap()
}

#[expect(
    clippy::too_many_lines,
    reason = "Exercise one continuous promotion, correction and demotion lifecycle"
)]
async fn promotion_checks(client: &Client, store: &SuggestionStore) {
    // Deliberately synthetic decisions: exercise the gate, never claim owner
    // precision. Public/shared access and all records remain test fixtures.
    let ids = (100..114).map(|n| format!("{n:064x}")).collect::<Vec<_>>();
    TREE.store
        .write(|writer| -> anyhow::Result<()> {
            for (n, hash) in ids.iter().enumerate() {
                let hash = id(hash);
                let mut metadata = ImageMetadata::new(hash, 1, 32, 24, "jpg".into());
                if n == 9 {
                    metadata.albums.insert(id(ALBUM));
                }
                let mut record = AbstractData::Image(ImageCombined {
                    object: ObjectSchema::new(hash, ObjectType::Image),
                    metadata,
                });
                record.set_cache_version(7);
                if n == 11 {
                    record.tag_mut().insert("BACKPACK".into());
                }
                writer.insert(&record)?;
            }
            Ok(())
        })
        .unwrap();
    TREE.store
        .set_photo_audience(&ids[9], Audience::Public)
        .unwrap();
    let records = TREE
        .store
        .reader()
        .unwrap()
        .values()
        .unwrap()
        .map(|r| r.unwrap().into_value())
        .collect::<Vec<_>>();
    *TREE.state.write().unwrap() = TreeState::from_records(records);
    for (n, hash) in ids.iter().enumerate() {
        store
            .put(
                hash,
                &SuggestedTags {
                    version: VERSION.into(),
                    thumbnail_version: if n == 12 { 6 } else { 7 },
                    labels: vec!["backpack".into(), "dog".into()],
                },
            )
            .unwrap();
    }
    let original_rows = store.all().unwrap();
    let concept = crate::operations::tag_feedback::concept_id("backpack");
    // Reject claims about a stale, nonexistent, or already manually decided proposal.
    for (hash, label, version) in [
        (&ids[12], "backpack", 7),
        (&ids[11], "backpack", 7),
        (&ids[0], "tree", 7),
        (&ids[0], "backpack", 6),
    ] {
        assert_eq!(
            decision(client, hash, label, "confirm", version, true).await,
            Status::Conflict
        );
    }
    assert_eq!(
        decision(client, &ids[13], "backpack", "confirm", 7, false).await,
        Status::Ok
    );
    assert_eq!(
        gate(client, "backpack").await["accepted"],
        1,
        "manual tags and Concept builder aren't Suggested review provenance"
    );
    for (n, hash) in ids[..8].iter().enumerate() {
        let label = if n == 0 { "BACKPACK" } else { "backpack" };
        assert_eq!(
            decision(client, hash, label, "confirm", 7, true).await,
            Status::Ok
        );
        assert_eq!(
            decision(client, hash, label, "confirm", 7, true).await,
            Status::Ok
        );
    }
    let before = gate(client, "backpack").await;
    assert_eq!(
        (
            before["accepted"].as_u64(),
            before["rejected"].as_u64(),
            before["promoted"].as_bool()
        ),
        (Some(9), Some(0), Some(false))
    );
    assert!(
        auto(client, &ids[9]).await["autoTags"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        decision(client, &ids[8], "backpack", "reject", 7, true).await,
        Status::Ok
    );
    assert_eq!(
        decision(client, &ids[8], "backpack", "reject", 7, true).await,
        Status::Ok
    );
    let promoted = gate(client, "BACKPACK").await;
    assert_eq!(
        (
            promoted["accepted"].as_u64(),
            promoted["rejected"].as_u64(),
            promoted["promoted"].as_bool()
        ),
        (Some(9), Some(1), Some(true))
    );
    assert_eq!(source_count(client, "backpack", TagSource::Auto).await, 2);
    assert_eq!(
        source_count(client, "backpack", TagSource::Suggested).await,
        0
    );
    assert_eq!(
        auto(client, &ids[9]).await["autoTags"][0]["concept"],
        concept
    );
    // A legitimate anonymous/share view of a promoted photo is authored-only.
    for shared in [false, true] {
        if !shared && !crate::router::fairing::guard_gallery::public_gallery_enabled() {
            continue;
        }
        let mut request = client.get(format!("/get/resource/{}", ids[9]));
        if shared {
            request = request
                .header(Header::new("x-album-id", ALBUM))
                .header(Header::new("x-share-id", "fixture-share"));
        }
        let response = request.dispatch().await;
        assert_eq!(response.status(), Status::Ok);
        let body = response.into_string().await.unwrap();
        assert!(
            !body.contains("autoTags")
                && !body.contains("autoTagMode")
                && !body.contains("promotion")
                && !body.contains("backpack")
        );
    }
    assert_eq!(
        gate(client, "dog").await["accepted"],
        0,
        "other emitted labels are not reviewed"
    );
    let explanation = owner(
        client.get(format!(
            "/get/auto-tags/{}/explanation?concept=backpack",
            ids[9]
        )),
        true,
    )
    .dispatch()
    .await;
    assert_eq!(explanation.status(), Status::Ok);
    assert_eq!(
        explanation.into_json::<Value>().await.unwrap()["source"],
        "suggested"
    );

    // Promotion control is owner-only and respects read-only mode.
    let pause = json!({"concept": concept, "paused": true});
    for shared in [false, true] {
        let mut request = client.put("/put/suggested_tag_promotion").json(&pause);
        if shared {
            request = request
                .header(Header::new("x-album-id", ALBUM))
                .header(Header::new("x-share-id", "fixture-share"));
        }
        assert_eq!(request.dispatch().await.status(), Status::Unauthorized);
    }
    APP_CONFIG
        .get()
        .unwrap()
        .write()
        .unwrap()
        .public
        .read_only_mode = true;
    assert_eq!(
        owner(
            client.put("/put/suggested_tag_promotion").json(&pause),
            true
        )
        .dispatch()
        .await
        .status(),
        Status::MethodNotAllowed
    );
    APP_CONFIG
        .get()
        .unwrap()
        .write()
        .unwrap()
        .public
        .read_only_mode = false;
    for paused in [true, false] {
        let response = owner(
            client
                .put("/put/suggested_tag_promotion")
                .json(&json!({"concept": concept, "paused": paused})),
            true,
        )
        .dispatch()
        .await;
        assert_eq!(response.status(), Status::Ok);
        assert_eq!(
            response.into_json::<Value>().await.unwrap()["promoted"],
            !paused
        );
        assert_eq!(
            source_count(client, "backpack", TagSource::Auto).await,
            if paused { 0 } else { 2 }
        );
        assert_eq!(
            source_count(client, "backpack", TagSource::Suggested).await,
            if paused { 2 } else { 0 }
        );
    }
    TREE.store
        .set_auto_tags_enabled(&[&ids[10]], false)
        .unwrap();
    assert_eq!(source_count(client, "backpack", TagSource::Auto).await, 1);
    assert_eq!(auto(client, &ids[10]).await["autoTagsEnabled"], false);
    assert_eq!(
        decision(client, &ids[10], "backpack", "reject", 7, true).await,
        Status::Conflict
    );
    TREE.store.set_auto_tags_enabled(&[&ids[10]], true).unwrap();

    // A correction on a promoted chip demotes the label everywhere immediately.
    let rejected = owner(
        client
            .put("/put/auto_tag_decision")
            .json(&json!({"hash": ids[9], "concept": concept,
        "action": "reject", "suggestionReview": true, "thumbnailVersion": 7})),
        true,
    )
    .dispatch()
    .await;
    assert_eq!(rejected.status(), Status::Ok);
    assert_eq!(gate(client, "backpack").await["rejected"], 2);
    assert_eq!(source_count(client, "backpack", TagSource::Auto).await, 0);
    assert_eq!(
        source_count(client, "backpack", TagSource::Suggested).await,
        1
    );
    assert_eq!(
        decision(client, &ids[9], "backpack", "clearRejection", 7, true).await,
        Status::Ok
    );
    assert_eq!(gate(client, "backpack").await, promoted);
    // Ordinary removal of the accepted alias counts as a correction, not a
    // second positive or an erased veto. Explicit Undo + re-review restores it.
    let resolved = {
        let state = TREE.state.read().unwrap();
        let slot = state.find(&ids[0]).unwrap();
        crate::router::selection::ResolvedSelection {
            targets: crate::public::db::tree::state::TargetSet::from_slot_refs(
                [slot],
                state.arena.capacity(),
            ),
            len: 1,
            identity_epoch: state.identity_epoch(),
            selection_epoch: state.selection_epoch(),
        }
    };
    crate::operations::tag_feedback::edit(
        &resolved,
        &std::collections::BTreeSet::new(),
        &std::collections::BTreeSet::from(["BACKPACK".into()]),
        None,
    )
    .unwrap();
    let corrected = gate(client, "backpack").await;
    assert_eq!(
        (
            corrected["accepted"].as_u64(),
            corrected["rejected"].as_u64()
        ),
        (Some(8), Some(2))
    );
    assert_eq!(corrected["promoted"], false);
    assert_eq!(
        decision(client, &ids[0], "backpack", "clearRejection", 7, true).await,
        Status::Ok
    );
    assert_eq!(
        decision(client, &ids[0], "BACKPACK", "confirm", 7, true).await,
        Status::Ok
    );
    assert_eq!(gate(client, "backpack").await, promoted);
    let recalculated = owner(client.put("/put/recalculate_auto_tags"), true)
        .dispatch()
        .await;
    assert_eq!(recalculated.status(), Status::Ok);
    assert_eq!(
        recalculated.into_json::<Value>().await.unwrap()["upToDate"],
        true
    );
    assert_eq!(
        store.all().unwrap(),
        original_rows,
        "recalculation must not replace Suggestion results"
    );
    assert_eq!(source_count(client, "backpack", TagSource::Auto).await, 2);
    assert_eq!(source_count(client, "cat", TagSource::Auto).await, 0);
    held_label_checks(client, store, &ids).await;
}

async fn held_label_checks(client: &Client, store: &SuggestionStore, ids: &[String]) {
    // These are synthetic votes for the frozen public worker labels, not
    // judgments about the public photos or actual owner review history.
    for hash in &ids[..10] {
        let mut row = store.get(hash).unwrap().unwrap();
        row.labels.extend(["bird".into(), "insect".into()]);
        store.put(hash, &row).unwrap();
        for label in ["bird", "insect", "dog"] {
            assert_eq!(
                decision(client, hash, label, "confirm", 7, true).await,
                Status::Ok
            );
        }
    }
    for label in ["bird", "insect"] {
        let evidence = gate(client, label).await;
        assert_eq!(evidence["accepted"], 10);
        assert_eq!(evidence["regressionHold"], true);
        assert_eq!(evidence["promoted"], false);
    }
    let fixture: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/suggestion-promotion-regressions.json"
    )))
    .unwrap();
    // Wrong Insect on spider, dog portrait, and the real pigeon+dog pair.
    let cases = [
        ("a78853ab893df8ce", &ids[10]),
        ("c586b86047062000", &ids[11]),
        ("46a739a7d6d7c7e1", &ids[13]),
    ];
    for (public_id, photo) in cases {
        let labels = &fixture["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|case| case["id"] == public_id)
            .unwrap()["labels"];
        store
            .put(
                photo,
                &SuggestedTags {
                    version: VERSION.into(),
                    thumbnail_version: 7,
                    labels: serde_json::from_value(labels.clone()).unwrap(),
                },
            )
            .unwrap();
    }
    let tags = crate::operations::embedding::service()
        .unwrap()
        .auto_tags
        .get()
        .unwrap();
    // Recalculate explicitly, including the test-only direct result writes.
    assert!(tags.recalculate().unwrap());
    for (_, photo) in cases {
        let status = auto(client, photo).await;
        let materialized = tags.test_store().auto_tags(photo).unwrap().unwrap();
        assert_eq!(
            materialized.vocabulary_version,
            suggestions::promotion::POLICY
        );
        assert!(
            materialized
                .tags
                .iter()
                .all(|tag| !["insect", "bird"].contains(&tag.concept.as_str()))
        );
        assert_eq!(
            status["autoTags"],
            serde_json::to_value(&materialized.tags).unwrap()
        );
    }
    for photo in [&ids[11], &ids[13]] {
        assert!(
            auto(client, photo).await["autoTags"]
                .as_array()
                .unwrap()
                .iter()
                .any(|tag| tag["concept"] == "dog")
        );
    }
    for label in ["bird", "insect"] {
        assert_eq!(source_count(client, label, TagSource::Auto).await, 0);
        assert_eq!(source_count(client, label, TagSource::User).await, 10);
        assert!(source_count(client, label, TagSource::Suggested).await >= 1);
    }
    assert_eq!(
        decision(client, &ids[10], "insect", "reject", 7, true).await,
        Status::Ok
    );
    assert_eq!(
        source_count(client, "insect", TagSource::Suggested).await,
        0
    );
    assert_eq!(source_count(client, "insect", TagSource::Auto).await, 0);
}
