//! A number with a fraction, as a card carries it, that a version can hash.

use std::borrow::Cow;
use std::hash::{Hash, Hasher};

use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::{Deserialize, Serialize};

/// An `f64` compared and hashed by its bits, so that a value that holds one derives `Eq` and `Hash`, and its version
/// changes exactly when `PartialEq` sees a change. Written as the number itself: the JSON and the schema are an
/// `f64`'s.
///
/// Two numbers are equal when their bits are: `0.0` and `-0.0` differ, and a NaN equals itself.
///
/// ```
/// use hangar_api::Float;
///
/// assert_eq!(Float(1.5), Float::from(1.5));
/// assert_ne!(Float(0.0), Float(-0.0));
/// assert_eq!(Float(f64::NAN), Float(f64::NAN));
/// assert_eq!(serde_json::to_string(&Float(1.5)).unwrap(), "1.5");
/// ```
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Float(pub f64);

impl PartialEq for Float {
    fn eq(&self, other: &Self) -> bool {
        self.0.to_bits() == other.0.to_bits()
    }
}

impl Eq for Float {}

impl Hash for Float {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.to_bits().hash(state);
    }
}

/// An `f64`'s schema, inlined: the schema of what holds one is as it was with the `f64` itself.
impl JsonSchema for Float {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        f64::schema_name()
    }

    fn schema_id() -> Cow<'static, str> {
        f64::schema_id()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        f64::json_schema(generator)
    }
}

impl From<f64> for Float {
    fn from(number: f64) -> Self {
        Self(number)
    }
}

impl From<Float> for f64 {
    fn from(number: Float) -> Self {
        number.0
    }
}
