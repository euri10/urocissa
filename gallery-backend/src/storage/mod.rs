pub mod acceptance;
pub mod audience;
pub mod auto_tags;
#[cfg(test)]
mod auto_tags_tests;
pub mod cache;
pub mod codec;
pub mod embeddings;
mod english_tags;
pub mod legacy_v5;
pub mod migration;
pub mod store;
pub mod suggestion_feedback;
pub mod suggestions;
pub mod v6;

pub use store::DataStore;
