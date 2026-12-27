//! A project stores each frozen FEFF file once, independent of its original
//! locator. Model-specific paths, labels and parameter expressions stay inline.
use crate::series_measurements::SeriesArchive;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone, Serialize)]
#[serde(untagged)]
pub(crate) enum FrozenPath {
    /// Standalone Live records and prototype projects use inline byte arrays.
    Bytes(Arc<[u8]>),
    Reference {
        sha256: String,
    },
}

// A derived untagged decoder would first buffer each legacy byte as an
// individual serde value. Decode the array directly to keep large models small.
impl<'de> Deserialize<'de> for FrozenPath {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::{
            MapAccess, SeqAccess, Visitor,
            value::{MapAccessDeserializer, SeqAccessDeserializer},
        };
        struct PathVisitor;
        impl<'de> Visitor<'de> for PathVisitor {
            type Value = FrozenPath;

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("inline FEFF bytes or a SHA-256 path reference")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
                Arc::<[u8]>::deserialize(SeqAccessDeserializer::new(seq)).map(FrozenPath::Bytes)
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                #[derive(Deserialize)]
                struct Reference {
                    sha256: String,
                }
                let reference = Reference::deserialize(MapAccessDeserializer::new(map))?;
                Ok(FrozenPath::Reference {
                    sha256: reference.sha256,
                })
            }
        }
        deserializer.deserialize_any(PathVisitor)
    }
}

impl Default for FrozenPath {
    fn default() -> Self {
        Self::Bytes(Arc::default())
    }
}

impl From<Vec<u8>> for FrozenPath {
    fn from(bytes: Vec<u8>) -> Self {
        Self::Bytes(bytes.into())
    }
}

impl FrozenPath {
    pub(crate) fn as_bytes(&self) -> Result<&[u8], String> {
        match self {
            Self::Bytes(bytes) => Ok(bytes),
            Self::Reference { .. } => Err("Unresolved frozen FEFF path".into()),
        }
    }
}

fn models(archive: &mut SeriesArchive) -> impl Iterator<Item = &mut crate::live::ExafsRecipe> {
    archive
        .fit_runs
        .iter_mut()
        .map(|r| &mut Arc::make_mut(r).model)
        .chain(
            archive
                .live_sessions
                .iter_mut()
                .filter_map(|s| s.config.exafs.as_mut()),
        )
}

pub(super) fn pack(archive: &mut SeriesArchive, mut remaining: u64) -> Result<(), String> {
    let mut table = BTreeMap::new();
    for model in models(archive) {
        for (_, path) in &mut model.paths {
            let bytes = path.as_bytes()?;
            let sha256 = super::storage::digest(bytes);
            if let std::collections::btree_map::Entry::Vacant(entry) = table.entry(sha256.clone()) {
                entry.insert(super::storage::encode_payload(bytes, &mut remaining)?);
            }
            *path = FrozenPath::Reference { sha256 };
        }
    }
    archive.frozen_feff = table;
    Ok(())
}

pub(super) fn unpack(archive: &mut SeriesArchive) -> Result<(), String> {
    let mut table = BTreeMap::<String, Arc<[u8]>>::new();
    for (sha256, encoded) in std::mem::take(&mut archive.frozen_feff) {
        let bytes = STANDARD.decode(encoded).map_err(|e| e.to_string())?;
        if super::storage::digest(&bytes) != sha256 {
            return Err("Frozen FEFF path integrity check failed.".into());
        }
        table.insert(sha256, bytes.into());
    }
    for model in models(archive) {
        let mut total = 0usize;
        for (_, path) in &mut model.paths {
            if let FrozenPath::Reference { sha256 } = path {
                *path =
                    FrozenPath::Bytes(table.get(sha256).ok_or("Missing frozen FEFF path")?.clone());
            }
            total += path.as_bytes()?.len();
            if total > 64 * 1024 * 1024 {
                return Err("Frozen EXAFS paths exceed 64 MiB".into());
            }
        }
    }
    Ok(())
}
