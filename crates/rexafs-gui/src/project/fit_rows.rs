//! Series fits use the measurement dictionary format. Earlier prototypes wrote
//! inline settings for every row, which are interned as they are read.
use crate::{
    params::PipelineParams,
    series_fits::{FitSummary, SeriesFitRow},
    series_measurements::{
        FrameStatus, SeriesFrame,
        storage::{SettingsPool, settings_dictionary},
    },
};
use serde::{
    Deserialize, Deserializer, Serialize, Serializer,
    de::{self, MapAccess, SeqAccess, Visitor},
    ser::{SerializeSeq, SerializeStruct},
};
use std::{path::PathBuf, sync::Arc};

#[derive(Serialize, Deserialize)]
struct StoredRow<F, S, P, T> {
    frame: F,
    settings: usize,
    source_digest: S,
    input_revision: S,
    status: FrameStatus,
    reason: S,
    summary: T,
    artifact: P,
    artifact_digest: S,
}

pub(crate) fn serialize<S: Serializer>(
    rows: &[SeriesFitRow],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let (settings, indices) = settings_dictionary::<S::Error>(rows.iter().map(|r| &r.settings))?;
    struct Rows<'a>(&'a [SeriesFitRow], &'a [usize]);
    impl Serialize for Rows<'_> {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            let mut seq = serializer.serialize_seq(Some(self.0.len()))?;
            for (row, &settings) in self.0.iter().zip(self.1) {
                seq.serialize_element(&StoredRow {
                    frame: &row.frame,
                    settings,
                    source_digest: &row.source_digest,
                    input_revision: &row.input_revision,
                    status: row.status,
                    reason: &row.reason,
                    summary: &row.summary,
                    artifact: &row.artifact,
                    artifact_digest: &row.artifact_digest,
                })?;
            }
            seq.end()
        }
    }
    let mut value = serializer.serialize_struct("FitRows", 3)?;
    value.serialize_field("schema", &1u32)?;
    value.serialize_field("settings", &settings)?;
    value.serialize_field("values", &Rows(rows, &indices))?;
    value.end()
}

pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<SeriesFitRow>, D::Error> {
    struct RowsVisitor;
    impl<'de> Visitor<'de> for RowsVisitor {
        type Value = Vec<SeriesFitRow>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("inline prototype rows or versioned compact fit rows")
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut rows = Vec::new();
            let mut pool = SettingsPool::default();
            while let Some(mut row) = seq.next_element::<SeriesFitRow>()? {
                row.settings = pool.intern(&row.settings);
                rows.push(row);
            }
            Ok(rows)
        }
        fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
            #[derive(Deserialize)]
            struct Compact {
                schema: u32,
                settings: Vec<Arc<PipelineParams>>,
                values: Vec<
                    StoredRow<SeriesFrame, Option<String>, Option<PathBuf>, Option<FitSummary>>,
                >,
            }
            let stored = Compact::deserialize(de::value::MapAccessDeserializer::new(map))?;
            if stored.schema != 1 {
                return Err(de::Error::custom("Unsupported fit-row schema"));
            }
            stored
                .values
                .into_iter()
                .map(|row| {
                    let settings = stored
                        .settings
                        .get(row.settings)
                        .ok_or_else(|| de::Error::custom("Invalid fit settings reference"))?
                        .clone();
                    Ok(SeriesFitRow {
                        frame: row.frame,
                        settings,
                        source_digest: row.source_digest,
                        input_revision: row.input_revision,
                        status: row.status,
                        reason: row.reason,
                        summary: row.summary,
                        artifact: row.artifact,
                        artifact_digest: row.artifact_digest,
                        estimates: Default::default(),
                    })
                })
                .collect()
        }
    }
    deserializer.deserialize_any(RowsVisitor)
}
