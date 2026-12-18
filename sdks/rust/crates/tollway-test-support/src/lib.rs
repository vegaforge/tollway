#![forbid(unsafe_code)]

//! Test helpers for locating the repository root and loading shared conformance
//! vectors from `spec/vectors/*.json`.
//!
//! Vectors stay in `spec/vectors/` at the repository root and are never copied
//! into `sdks/rust/`. Duplicate object keys in JSON are rejected because RFC
//! 8785 canonicalization forbids them.

use std::fmt;
use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Number, Value};
use thiserror::Error;

/// Errors returned while locating or parsing conformance vectors.
#[derive(Debug, Error)]
pub enum VectorError {
    /// Could not locate the repository root containing `sdks/rust` and `spec/vectors`.
    #[error("repository root not found from {0}")]
    RepoRootNotFound(String),
    /// Caller passed a path containing directory separators or traversal components.
    #[error("vector name must be a plain file name, got {0:?}")]
    InvalidVectorName(String),
    /// Requested vector file does not exist under `spec/vectors/`.
    #[error("conformance vector not found: {0}")]
    NotFound(String),
    /// Reading the vector file from disk failed.
    #[error("failed to read vector {path}: {source}")]
    Io {
        /// Path that failed to read.
        path: String,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// Parsing JSON failed or encountered a duplicate object key.
    #[error("failed to parse vector JSON: {0}")]
    Json(String),
}

/// Locate the Tollway repository root containing both `sdks/rust` and `spec/vectors`.
pub fn repo_root() -> Result<PathBuf, VectorError> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    for ancestor in manifest_dir.ancestors() {
        if ancestor.join("sdks").join("rust").is_dir()
            && ancestor.join("spec").join("vectors").is_dir()
        {
            return Ok(ancestor.to_path_buf());
        }
    }
    Err(VectorError::RepoRootNotFound(
        manifest_dir.display().to_string(),
    ))
}

/// Resolve the path of one conformance vector file under `spec/vectors/`.
///
/// Rejects path separators and traversal components so callers only load plain
/// filenames inside `spec/vectors/`.
pub fn vector_path(name: &str) -> Result<PathBuf, VectorError> {
    let candidate = Path::new(name);
    let mut components = candidate.components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => {}
        _ => return Err(VectorError::InvalidVectorName(name.to_owned())),
    }

    let root = repo_root()?;
    let path = root.join("spec").join("vectors").join(name);
    if path.is_file() {
        Ok(path)
    } else {
        Err(VectorError::NotFound(path.display().to_string()))
    }
}

/// Parse JSON into a [`serde_json::Value`] while rejecting duplicate object keys
/// at every nesting level.
pub fn parse_json_strict(text: &str) -> Result<Value, VectorError> {
    let mut deserializer = serde_json::Deserializer::from_str(text);
    let value = StrictValueSeed
        .deserialize(&mut deserializer)
        .map_err(|err| VectorError::Json(err.to_string()))?;
    deserializer
        .end()
        .map_err(|err| VectorError::Json(err.to_string()))?;
    Ok(value)
}

/// Read and strictly parse a conformance vector from `spec/vectors/<name>`.
pub fn load_vector(name: &str) -> Result<Value, VectorError> {
    let path = vector_path(name)?;
    let text = fs::read_to_string(&path).map_err(|source| VectorError::Io {
        path: path.display().to_string(),
        source,
    })?;
    parse_json_strict(&text)
}

struct StrictValueSeed;

impl<'de> DeserializeSeed<'de> for StrictValueSeed {
    type Value = Value;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        deserializer.deserialize_any(StrictValueVisitor)
    }
}

struct StrictValueVisitor;

impl<'de> Visitor<'de> for StrictValueVisitor {
    type Value = Value;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("any valid JSON value without duplicate object keys")
    }

    fn visit_bool<E>(self, v: bool) -> Result<Self::Value, E> {
        Ok(Value::Bool(v))
    }

    fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
        Ok(Value::Number(v.into()))
    }

    fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
        Ok(Value::Number(v.into()))
    }

    fn visit_f64<E>(self, v: f64) -> Result<Self::Value, E>
    where
        E: de::Error,
    {
        Number::from_f64(v)
            .map(Value::Number)
            .ok_or_else(|| de::Error::custom(format!("non-finite JSON number: {v}")))
    }

    fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
        Ok(Value::String(v.to_owned()))
    }

    fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
        Ok(Value::String(v))
    }

    fn visit_none<E>(self) -> Result<Self::Value, E> {
        Ok(Value::Null)
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E> {
        Ok(Value::Null)
    }

    fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
    where
        A: SeqAccess<'de>,
    {
        let mut items = Vec::new();
        while let Some(item) = seq.next_element_seed(StrictValueSeed)? {
            items.push(item);
        }
        Ok(Value::Array(items))
    }

    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut obj = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            if obj.contains_key(&key) {
                return Err(de::Error::custom(format!("duplicate JSON key: {key}")));
            }
            let value = map.next_value_seed(StrictValueSeed)?;
            obj.insert(key, value);
        }
        Ok(Value::Object(obj))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locates_repo_root_and_vectors() {
        let root = repo_root().expect("repo root must be found");
        assert!(root.join("spec").join("vectors").is_dir());
        for name in [
            "offers.json",
            "headers.json",
            "receipts.json",
            "canonical-and-ed25519.json",
            "policy.json",
        ] {
            let path = vector_path(name).expect("known vector must exist");
            assert!(path.is_file(), "{name} should be a file");
        }
    }

    #[test]
    fn loads_offers_and_canonical_vectors() {
        let offers = load_vector("offers.json").expect("offers.json should parse");
        assert_eq!(offers["schemaVersion"], 1);
        let canonical = load_vector("canonical-and-ed25519.json")
            .expect("canonical-and-ed25519.json should parse");
        assert!(canonical.is_object());
    }

    #[test]
    fn rejects_path_traversal_and_missing_vectors() {
        assert!(matches!(
            vector_path("../README.md"),
            Err(VectorError::InvalidVectorName(_))
        ));
        assert!(matches!(
            vector_path("sub/offers.json"),
            Err(VectorError::InvalidVectorName(_))
        ));
        assert!(matches!(
            vector_path(""),
            Err(VectorError::InvalidVectorName(_))
        ));
        assert!(matches!(
            vector_path("does-not-exist.json"),
            Err(VectorError::NotFound(_))
        ));
    }

    #[test]
    fn rejects_duplicate_json_keys_at_any_depth() {
        let top = parse_json_strict(r#"{"a": 1, "a": 2}"#);
        assert!(
            matches!(top, Err(VectorError::Json(ref msg)) if msg.contains("duplicate JSON key: a"))
        );

        let nested = parse_json_strict(r#"{"outer": [{"k": 1, "k": 2}]}"#);
        assert!(
            matches!(nested, Err(VectorError::Json(ref msg)) if msg.contains("duplicate JSON key: k"))
        );
    }
}
