//! Authored provenance, not a copy of unreviewed model output. Additive to V6.
use std::collections::HashSet;

use anyhow::Result;
use redb::{Durability, ReadableDatabase, ReadableTable, TableDefinition};
use serde::{Deserialize, Serialize};

use super::{
    DataStore,
    auto_tags::REJECTIONS,
    store::{RECORDS_TABLE, RecordReader},
};

pub(super) const REVIEWS: TableDefinition<(&str, &str), &[u8]> =
    TableDefinition::new("suggestion_feedback_v1");
const PAUSED: TableDefinition<&str, u8> = TableDefinition::new("suggestion_promotion_off_v1");

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SuggestionReview {
    pub label: String,
    pub version: String,
    pub thumbnail_version: u32,
    pub accepted: bool,
}

pub struct ReviewedSuggestion {
    pub photo: String,
    pub review: SuggestionReview,
    pub current_thumbnail_version: u32,
    pub tags: HashSet<String>,
    pub rejections: Vec<String>,
}

type Feedback = (Vec<ReviewedSuggestion>, HashSet<String>);

impl DataStore {
    pub(super) fn initialize_suggestion_feedback(&self) -> Result<()> {
        let write = self.db.begin_write()?;
        write.open_table(REVIEWS)?;
        write.open_table(PAUSED)?;
        write.commit()?;
        Ok(())
    }

    pub fn suggestion_feedback(&self) -> Result<Feedback> {
        let read = self.db.begin_read()?;
        // One redb snapshot: never mix new votes with old authorship or vetoes.
        let records = RecordReader {
            table: read.open_table(RECORDS_TABLE)?,
        };
        let rejections = read.open_table(REJECTIONS)?;
        let mut reviews = Vec::new();
        for entry in read.open_table(REVIEWS)?.iter()? {
            let (key, value) = entry?;
            let (photo, _) = key.value();
            let Some(record) = records
                .get(photo)?
                .map(super::store::RecordValue::into_value)
                .filter(|record| record.is_image())
            else {
                continue;
            };
            reviews.push(ReviewedSuggestion {
                photo: photo.to_owned(),
                review: serde_json::from_slice(value.value())?,
                current_thumbnail_version: record.cache_version(),
                tags: record.tag().clone(),
                rejections: rejections
                    .range((photo, "")..=(photo, "\u{10ffff}"))?
                    .map(|entry| Ok(entry?.0.value().1.to_owned()))
                    .collect::<Result<Vec<_>>>()?,
            });
        }
        let paused = read
            .open_table(PAUSED)?
            .iter()?
            .map(|entry| Ok(entry?.0.value().to_owned()))
            .collect::<Result<HashSet<_>>>()?;
        Ok((reviews, paused))
    }

    pub fn set_suggestion_promotion_paused(&self, concept: &str, paused: bool) -> Result<()> {
        let mut write = self.db.begin_write()?;
        write.set_durability(Durability::Immediate)?;
        {
            let mut table = write.open_table(PAUSED)?;
            if paused {
                table.insert(concept, 1)?;
            } else {
                table.remove(concept)?;
            }
        }
        write.commit()?;
        Ok(())
    }
}
