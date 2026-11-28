//! The changes to a node's labels, and what a label may hold.

use std::collections::{BTreeMap, BTreeSet};

use super::SwarmError;

/// The node labels to change. The others are left as the daemon has them, so that a label added from the CLI since
/// the page read the node survives.
///
/// ```
/// use std::collections::BTreeMap;
///
/// use hangar_core::LabelChanges;
///
/// let changes = LabelChanges {
///     set: BTreeMap::from([("gpu".to_owned(), "nvidia".to_owned())]),
///     remove: ["storage".to_owned()].into(),
/// };
/// let labels = BTreeMap::from([
///     ("storage".to_owned(), "ssd".to_owned()),
///     ("zone".to_owned(), "attic".to_owned()),
/// ]);
///
/// assert_eq!(
///     changes.applied_to(&labels),
///     BTreeMap::from([
///         ("gpu".to_owned(), "nvidia".to_owned()),
///         ("zone".to_owned(), "attic".to_owned()),
///     ])
/// );
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LabelChanges {
    /// The labels to add or overwrite, by key; an empty value is a label all the same.
    pub set: BTreeMap<String, String>,
    /// The keys to drop; a key also in `set` is kept, with its new value.
    pub remove: BTreeSet<String>,
}

impl LabelChanges {
    /// The longest key, in characters.
    const LONGEST_KEY: usize = 128;

    /// The longest value, in characters.
    const LONGEST_VALUE: usize = 255;

    /// Whether `key` can name a node label that a placement constraint then matches: swarmkit parses
    /// `node.labels.<key>` made of ASCII letters, digits, `-`, `_` and `.` alone, here from a letter or a digit, up to
    /// 128 of them. The daemon itself would store any key, unusable as it would be.
    pub fn is_key(key: &str) -> bool {
        let mut characters = key.chars();
        let Some(first) = characters.next() else {
            return false;
        };

        first.is_ascii_alphanumeric()
            && key.len() <= Self::LONGEST_KEY
            && characters.all(|character| {
                character.is_ascii_alphanumeric() || matches!(character, '_' | '.' | '-')
            })
    }

    /// Whether `value` can be a node label's value: one line, of no control character, up to 255 characters; empty is
    /// allowed, as `docker node update` allows it.
    pub fn is_value(value: &str) -> bool {
        value.chars().count() <= Self::LONGEST_VALUE && !value.chars().any(char::is_control)
    }

    /// Checks each label to set, its key with [`is_key`](Self::is_key) and its value with
    /// [`is_value`](Self::is_value). The keys to remove are not checked: a label written by hand that is no key a
    /// constraint can name may be removed all the same.
    ///
    /// # Errors
    ///
    /// [`SwarmError::InvalidLabelKey`] or [`SwarmError::InvalidLabelValue`] for the first label that fails, by key.
    pub fn check(&self) -> Result<(), SwarmError> {
        for (key, value) in &self.set {
            if !Self::is_key(key) {
                return Err(SwarmError::InvalidLabelKey { key: key.clone() });
            }

            if !Self::is_value(value) {
                return Err(SwarmError::InvalidLabelValue { key: key.clone() });
            }
        }

        Ok(())
    }

    /// The labels `current` becomes: those of `remove` dropped, then those of `set` added or overwritten.
    pub fn applied_to(&self, current: &BTreeMap<String, String>) -> BTreeMap<String, String> {
        let mut labels: BTreeMap<String, String> = current
            .iter()
            .filter(|(key, _)| !self.remove.contains(*key))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();

        labels.extend(self.set.clone());

        labels
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_a_key_a_constraint_can_name() {
        for key in [
            "gpu",
            "storage.type",
            "zone_1",
            "a-b",
            "9",
            &"a".repeat(128),
        ] {
            assert!(LabelChanges::is_key(key), "{key}");
        }

        for key in [
            "",
            "-gpu",
            ".gpu",
            "gpu type",
            "gpu=1",
            "café",
            &"a".repeat(129),
        ] {
            assert!(!LabelChanges::is_key(key), "{key}");
        }
    }

    #[test]
    fn takes_a_value_of_one_line() {
        for value in ["", "nvidia", "a b", "café", &"é".repeat(255)] {
            assert!(LabelChanges::is_value(value), "{value}");
        }

        for value in ["two\nlines", "tab\there", &"a".repeat(256)] {
            assert!(!LabelChanges::is_value(value), "{value}");
        }
    }

    #[test]
    fn keeps_a_key_both_removed_and_set_with_its_new_value() {
        let changes = LabelChanges {
            set: BTreeMap::from([("gpu".to_owned(), "amd".to_owned())]),
            remove: ["gpu".to_owned()].into(),
        };
        let current = BTreeMap::from([("gpu".to_owned(), "nvidia".to_owned())]);

        assert_eq!(changes.applied_to(&current)["gpu"], "amd");
    }

    #[test]
    fn refuses_the_first_label_to_set_that_is_not_one_and_any_key_to_remove() {
        let changes = |key: &str, value: &str| LabelChanges {
            set: BTreeMap::from([(key.to_owned(), value.to_owned())]),
            remove: ["not a key".to_owned()].into(),
        };

        assert!(changes("gpu", "nvidia").check().is_ok());
        assert!(matches!(
            changes("gpu type", "nvidia").check(),
            Err(SwarmError::InvalidLabelKey { key }) if key == "gpu type"
        ));
        assert!(matches!(
            changes("gpu", "a\nb").check(),
            Err(SwarmError::InvalidLabelValue { key }) if key == "gpu"
        ));
    }
}
