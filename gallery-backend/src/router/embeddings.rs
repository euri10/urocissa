use rocket::serde::json::Json;
use serde::Deserialize;

use crate::operations::auto_tags::recalculation::RecalculationStatus;
use crate::operations::embedding::{self, EmbeddingStatus};
use crate::operations::{suggestions, tag_feedback};
use crate::router::fairing::{guard_auth::GuardAuth, guard_read_only_mode::GuardReadOnlyMode};
use crate::router::{AppError, AppResult, ErrorKind, GuardResult};

#[get("/get/auto-tags/<hash>/explanation?<concept>")]
pub fn get_auto_tag_explanation(
    auth: GuardResult<GuardAuth>,
    hash: &str,
    concept: Option<&str>,
) -> AppResult<Json<serde_json::Value>> {
    let _ = auth?;
    let concept =
        concept.ok_or_else(|| AppError::new(ErrorKind::InvalidInput, "Concept is required"))?;
    let state = crate::public::db::tree::TREE
        .state
        .read()
        .map_err(|_| AppError::new(ErrorKind::Internal, "tree state lock poisoned"))?;
    let record = state
        .find(hash)
        .and_then(|slot| state.get(slot))
        .filter(|record| record.object_type == crate::public::structure::object::ObjectType::Image)
        .ok_or_else(|| AppError::new(ErrorKind::NotFound, "Photo not found"))?;
    let version = record.cache_version;
    drop(state);
    if suggestions::promotion_enabled() {
        let concept = suggestions::allowed_labels()
            .map(tag_feedback::concept_id)
            .find(|id| id == concept || id == &tag_feedback::concept_id(concept))
            .ok_or_else(|| AppError::new(ErrorKind::NotFound, "Unknown Suggested label"))?;
        let photo = suggestions::promotion::for_photo(hash, version)?;
        let gate = suggestions::promotion::snapshot()?.gate(&concept);
        let promoted = photo
            .projection
            .auto
            .iter()
            .any(|tag| tag.concept == concept);
        let suggested = photo
            .projection
            .suggested
            .iter()
            .any(|label| tag_feedback::concept_id(label) == concept);
        let rejected = tag_feedback::rejections_for(hash)?.contains(&concept);
        return Ok(Json(serde_json::json!({
            "source": "suggested", "concept": concept, "promotion": gate,
            "enabled": photo.enabled, "pending": photo.pending,
            "promoted": promoted, "suggested": suggested, "rejected": rejected,
        })));
    }
    let tags = embedding::service()
        .and_then(|service| service.auto_tags.get())
        .ok_or_else(|| AppError::new(ErrorKind::Unavailable, "Auto tags are not ready"))?;
    let concept = crate::operations::tag_feedback::concept_id(concept);
    tags.explanation(hash, version, &concept)
        .map_err(|error| AppError::from_err(ErrorKind::Database, error))?
        .map(|value| Json(serde_json::to_value(value).expect("Explanation serializes")))
        .ok_or_else(|| {
            AppError::new(
                ErrorKind::NotFound,
                "Concept or current photo embedding not found",
            )
        })
}

#[get("/get/auto-tags/<hash>")]
pub fn get_auto_tags(
    auth: GuardResult<GuardAuth>,
    hash: &str,
) -> AppResult<Json<crate::operations::auto_tags::AutoTagStatus>> {
    let _ = auth?;
    let state = crate::public::db::tree::TREE
        .state
        .read()
        .map_err(|_| AppError::new(ErrorKind::Internal, "tree state lock poisoned"))?;
    let record = state
        .find(hash)
        .and_then(|s| state.get(s))
        .filter(|r| r.object_type == crate::public::structure::object::ObjectType::Image)
        .ok_or_else(|| AppError::new(ErrorKind::NotFound, "Photo not found"))?;
    let version = record.cache_version;
    drop(state);
    crate::operations::auto_tags::owner_status(hash, version)
        .map_err(|e| AppError::from_err(ErrorKind::Database, e))?
        .map(Json)
        .ok_or_else(|| AppError::new(ErrorKind::NotFound, "Auto tags are disabled"))
}

#[get("/get/embedding-status")]
pub fn get_embedding_status(auth: GuardResult<GuardAuth>) -> AppResult<Json<EmbeddingStatus>> {
    let _ = auth?;
    embedding::service()
        .map(|service| Json(service.status()))
        .ok_or_else(|| AppError::new(ErrorKind::NotFound, "Photo embeddings are disabled"))
}

#[get("/get/auto-tag-status")]
pub fn get_auto_tag_status(auth: GuardResult<GuardAuth>) -> AppResult<Json<RecalculationStatus>> {
    let _ = auth?;
    let tags = embedding::service()
        .and_then(|service| service.auto_tags.get())
        .ok_or_else(|| AppError::new(ErrorKind::Unavailable, "Auto tags are not ready"))?;
    Ok(Json(tags.recalculation_status()))
}

#[put("/put/recalculate_auto_tags")]
pub async fn recalculate_auto_tags(
    auth: GuardResult<GuardAuth>,
    read_only: GuardResult<GuardReadOnlyMode>,
) -> AppResult<Json<RecalculationStatus>> {
    let _ = auth?;
    let _ = read_only?;
    tokio::task::spawn_blocking(|| {
        let tags = embedding::service()
            .and_then(|service| service.auto_tags.get())
            .ok_or_else(|| AppError::new(ErrorKind::Unavailable, "Auto tags are not ready"))?;
        if !tags
            .recalculate()
            .map_err(|error| AppError::from_err(ErrorKind::Internal, error))?
        {
            return Err(AppError::new(
                ErrorKind::Conflict,
                "Auto tags are already recalculating",
            ));
        }
        Ok(Json(tags.recalculation_status()))
    })
    .await
    .map_err(|error| AppError::from_err(ErrorKind::Internal, error.into()))?
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PauseRequest {
    pub paused: bool,
}

#[put("/put/embedding-backfill", format = "json", data = "<request>")]
pub fn pause_embedding_backfill(
    auth: GuardResult<GuardAuth>,
    read_only: GuardResult<GuardReadOnlyMode>,
    request: Json<PauseRequest>,
) -> AppResult<Json<EmbeddingStatus>> {
    let _ = auth?;
    let _ = read_only?;
    let service = embedding::service()
        .ok_or_else(|| AppError::new(ErrorKind::NotFound, "Photo embeddings are disabled"))?;
    service.pause_backfill(request.into_inner().paused);
    Ok(Json(service.status()))
}

#[cfg(test)]
mod tests;
