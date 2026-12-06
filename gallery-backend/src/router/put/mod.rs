// src/router/put/mod.rs
use rocket::Route;

pub mod album_audience;
pub mod auto_tag_decision;
pub mod edit_album;
pub mod edit_auto_tags;
pub mod edit_config;
pub mod edit_description;
pub mod edit_flags;
pub mod edit_photo_audience;
pub mod edit_share;
pub mod edit_tag;
pub mod regenerate_thumbnail;
pub mod reindex;
pub mod rotate_image;
#[cfg(test)]
mod thumbnail_mutation_tests;
pub fn generate_put_routes() -> Vec<Route> {
    routes![
        album_audience::set_album_audience,
        auto_tag_decision::decide,
        crate::router::acceptance::decide,
        crate::router::acceptance::capture_after,
        auto_tag_decision::decide_candidate,
        crate::router::suggestions::set_promotion,
        auto_tag_decision::preview,
        edit_album::edit_album,
        edit_album::set_album_cover,
        edit_album::set_album_title,
        edit_description::set_user_defined_description,
        edit_flags::edit_flags,
        edit_photo_audience::edit_photo_audience,
        edit_auto_tags::edit_auto_tags,
        edit_share::edit_share,
        edit_share::delete_share,
        edit_tag::edit_tag,
        regenerate_thumbnail::regenerate_thumbnail_with_frame,
        reindex::reindex,
        reindex::cancel_reindex,
        edit_config::update_config_handler,
        edit_config::update_password_handler,
        rotate_image::rotate_image,
        crate::router::embeddings::pause_embedding_backfill,
        crate::router::embeddings::recalculate_auto_tags,
        crate::router::saved_searches::rename_saved_search,
        crate::router::saved_searches::reorder_saved_searches
    ]
}
