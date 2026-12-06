use rocket::serde::json::Json;
use serde::{Deserialize, Serialize};

use crate::{
    operations::{auto_tags, suggestions, tag_feedback},
    public::{db::tree::TREE, structure::object::ObjectType},
    router::{
        AppError, AppResult, ErrorKind, GuardResult,
        fairing::{guard_auth::GuardAuth, guard_read_only_mode::GuardReadOnlyMode},
    },
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SuggestedStatus {
    suggested_tags: Vec<String>,
    rejected_tags: Vec<String>,
    pending: bool,
    enabled: bool,
    thumbnail_version: u32,
}

#[get("/get/suggested-tags/<hash>")]
pub fn get(auth: GuardResult<GuardAuth>, hash: &str) -> AppResult<Json<SuggestedStatus>> {
    let _ = auth?;
    let state = TREE
        .state
        .read()
        .map_err(|_| AppError::new(ErrorKind::Internal, "tree unavailable"))?;
    let version = state
        .find(hash)
        .and_then(|slot| state.get(slot))
        .filter(|record| record.object_type == ObjectType::Image)
        .ok_or_else(|| AppError::new(ErrorKind::NotFound, "Photo not found"))?
        .cache_version;
    drop(state);
    suggestions::service()
        .ok_or_else(|| AppError::new(ErrorKind::NotFound, "Suggested tags are disabled"))?;
    let photo = suggestions::promotion::for_photo(hash, version)?;
    Ok(Json(SuggestedStatus {
        suggested_tags: photo.projection.suggested,
        rejected_tags: photo.rejected,
        pending: photo.pending,
        enabled: photo.enabled,
        thumbnail_version: version,
    }))
}

#[derive(Deserialize)]
pub struct PromotionRequest {
    concept: String,
    paused: bool,
}

#[put("/put/suggested_tag_promotion", format = "json", data = "<data>")]
pub async fn set_promotion(
    auth: GuardResult<GuardAuth>,
    writable: GuardResult<GuardReadOnlyMode>,
    data: Json<PromotionRequest>,
) -> AppResult<Json<suggestions::promotion::Gate>> {
    let _ = auth?;
    let _ = writable?;
    let data = data.into_inner();
    if !suggestions::promotion_enabled()
        || !suggestions::allowed_labels()
            .any(|label| tag_feedback::concept_id(label) == data.concept)
    {
        return Err(AppError::new(
            ErrorKind::InvalidInput,
            "Unknown Suggested label",
        ));
    }
    tokio::task::spawn_blocking(move || {
        {
            let _persistence = TREE.persistence_lock.lock().map_err(|_| {
                AppError::new(ErrorKind::Internal, "Tree persistence lock poisoned")
            })?;
            TREE.store
                .set_suggestion_promotion_paused(&data.concept, data.paused)?;
            suggestions::promotion::invalidate();
            crate::public::db::tree::VERSION_COUNT_TIMESTAMP
                .fetch_add(1, std::sync::atomic::Ordering::Release);
        }
        auto_tags::rematerialize();
        Ok(Json(
            suggestions::promotion::snapshot()?.gate(&data.concept),
        ))
    })
    .await
    .map_err(|error| AppError::from_err(ErrorKind::Internal, error.into()))?
}

#[get("/get/suggested-tag-status")]
pub fn status(auth: GuardResult<GuardAuth>) -> AppResult<Json<suggestions::Status>> {
    let _ = auth?;
    suggestions::service()
        .map(|service| Json(service.status()))
        .ok_or_else(|| AppError::new(ErrorKind::NotFound, "Suggested tags are disabled"))
}
