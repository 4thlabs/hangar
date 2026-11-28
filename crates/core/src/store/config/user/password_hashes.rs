//! The hashes of the users' passwords that Hangar's own environment gives, as `<NAME>_PASSWORD_HASH`, for the users
//! whose `hangar.yml` entry has no `passwordHash`.

use std::collections::BTreeMap;
use std::fmt;

use super::User;
use crate::{Environment, PasswordError, PasswordHash};

/// The `*_PASSWORD_HASH` variables of Hangar's own environment, read once at the start: the process's, then those
/// of its `.env`, as [`Environment::variable`] reads one. A variable that is empty, or not Unicode, is not set.
///
/// They are kept as text and checked when a user takes one, by [`fill`](Self::fill): a variable no user takes is
/// never read. Its `Debug` names the variables, never their values.
///
/// ```
/// use hangar_core::{PasswordHash, PasswordHashes, User};
///
/// let hash = PasswordHash::new("correct horse")?;
/// let hashes = PasswordHashes::from_variables([("ANA_PASSWORD_HASH", hash.to_string())]);
/// let users = hashes.fill(User::list("users:\n  - { name: Ana, email: ana@example.com }\n")?)?;
///
/// assert!(users[0].password_hash.as_ref().is_some_and(|hash| hash.verify("correct horse")));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Default, PartialEq, Eq)]
pub struct PasswordHashes {
    /// The value of each variable, by its name.
    variables: BTreeMap<String, String>,
}

impl PasswordHashes {
    /// What ends the name of a variable that gives a user's hash.
    pub const SUFFIX: &str = "_PASSWORD_HASH";

    /// The `*_PASSWORD_HASH` variables of `environment`: the process's, and those its `.env` adds.
    pub fn from_environment(environment: &Environment) -> Self {
        let process = std::env::vars_os().filter_map(|(name, value)| {
            Some((name.into_string().ok()?, value.into_string().ok()?))
        });
        let file = environment
            .file_variables()
            .iter()
            .map(|(name, value)| (name.clone(), value.clone()));

        Self::from_variables(process.chain(file))
    }

    /// The `*_PASSWORD_HASH` variables among `variables`, an empty one left out; a name given twice keeps its first
    /// value, as the process's environment comes before `.env`.
    pub fn from_variables(
        variables: impl IntoIterator<Item = (impl Into<String>, impl Into<String>)>,
    ) -> Self {
        let mut kept = BTreeMap::new();

        for (name, value) in variables {
            let name = name.into();
            let value = value.into();

            if name.ends_with(Self::SUFFIX) && !kept.contains_key(&name) {
                kept.insert(name, value);
            }
        }

        kept.retain(|_, value: &mut String| !value.is_empty());

        Self { variables: kept }
    }

    /// `users` with the hash of each one that has no `passwordHash` taken from its
    /// [`password_variable`](User::password_variable), when the environment sets it. A user whose `hangar.yml` entry
    /// gives a hash keeps it, and their variable is not read.
    ///
    /// # Errors
    ///
    /// Returns [`PasswordHashError::Invalid`] when a variable a user takes is no hash `hangar user hash` printed, and
    /// [`PasswordHashError::Shared`] when two users with no `passwordHash` take the same variable: the server then
    /// signs nobody in, as it does while a user of the file is wrong.
    pub fn fill(&self, mut users: Vec<User>) -> Result<Vec<User>, PasswordHashError> {
        // The variable each user takes, by the index of the first user who takes it.
        let mut taken: BTreeMap<String, usize> = BTreeMap::new();

        for (index, user) in users.iter_mut().enumerate() {
            if user.password_hash.is_some() {
                continue;
            }

            let variable = user.password_variable();
            let Some(value) = self.variables.get(&variable) else {
                continue;
            };

            if let Some(&first) = taken.get(&variable) {
                return Err(PasswordHashError::Shared {
                    variable,
                    first,
                    second: index,
                });
            }

            let hash = PasswordHash::parse(value).map_err(|source| PasswordHashError::Invalid {
                variable: variable.clone(),
                source,
            })?;

            user.password_hash = Some(hash);
            taken.insert(variable, index);
        }

        Ok(users)
    }
}

impl fmt::Debug for PasswordHashes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.variables.keys()).finish()
    }
}

/// A hash of Hangar's environment that a user takes and that cannot sign them in. It names the variable at fault,
/// never its value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum PasswordHashError {
    /// The variable is no hash `hangar user hash` printed: a `$` that compose read as a variable, among others.
    #[error("{variable} {source}{}", quoting_hint(.source))]
    Invalid {
        /// The variable.
        variable: String,
        /// Why the hash is refused.
        source: PasswordError,
    },

    /// Two users with no `passwordHash` have names that give the same variable.
    #[error(
        "users[{first}] and users[{second}] both take their hash from {variable}: give one of them a passwordHash or \
         another name"
    )]
    Shared {
        /// The variable.
        variable: String,
        /// The index of the first user in `users`.
        first: usize,
        /// The index of the second.
        second: usize,
    },
}

/// What a hash that is no argon2id one most likely needs: compose cuts up an unquoted one at its `$`s.
fn quoting_hint(error: &PasswordError) -> &'static str {
    match error {
        PasswordError::NotArgon2id => {
            "; in a .env, write it single-quoted, as compose reads a $ as a variable"
        }
        PasswordError::Length | PasswordError::OtherCosts | PasswordError::Hashing(_) => "",
    }
}

#[cfg(test)]
mod tests {
    use super::{PasswordHashError, PasswordHashes};
    use crate::{Environment, PasswordError, PasswordHash, User};

    /// The users of `entries`, one YAML flow mapping each.
    fn users(entries: &[&str]) -> Vec<User> {
        let source = entries.iter().fold("users:\n".to_owned(), |source, entry| {
            format!("{source}  - {entry}\n")
        });

        User::list(&source).expect("the users are valid")
    }

    /// Whether `user` signs in with `password`.
    fn signs_in(user: &User, password: &str) -> bool {
        user.password_hash
            .as_ref()
            .is_some_and(|hash| hash.verify(password))
    }

    #[test]
    fn gives_a_user_without_a_hash_the_one_of_their_variable() {
        let hash = PasswordHash::new("correct horse").expect("hashed");
        let hashes =
            PasswordHashes::from_variables([("ZO__MARTIN_PASSWORD_HASH", hash.to_string())]);
        let filled = hashes
            .fill(users(&["{ name: Zoé Martin, email: zoe@example.com }"]))
            .expect("the hash is valid");

        assert!(signs_in(&filled[0], "correct horse"));
    }

    #[test]
    fn keeps_the_hash_of_the_file_and_does_not_read_the_variable() {
        let file = PasswordHash::new("from the file").expect("hashed");
        let hashes = PasswordHashes::from_variables([("ANA_PASSWORD_HASH", "not a hash")]);
        let filled = hashes
            .fill(users(&[&format!(
                "{{ name: Ana, email: ana@example.com, passwordHash: '{file}' }}"
            )]))
            .expect("the variable is not read");

        assert!(signs_in(&filled[0], "from the file"));
    }

    #[test]
    fn leaves_a_user_with_neither_without_a_hash() {
        let hash = PasswordHash::new("correct horse").expect("hashed");
        let hashes = PasswordHashes::from_variables([("BO_PASSWORD_HASH", hash.to_string())]);
        let filled = hashes
            .fill(users(&["{ name: Ana, email: ana@example.com }"]))
            .expect("nothing to read");

        assert_eq!(filled[0].password_hash, None);
    }

    #[test]
    fn refuses_a_variable_that_is_no_hash_naming_it_and_not_its_value() {
        let hashes = PasswordHashes::from_variables([("ANA_PASSWORD_HASH", "=19=19456,t=2,p=1")]);
        let error = hashes
            .fill(users(&["{ name: Ana, email: ana@example.com }"]))
            .expect_err("the hash is refused");

        assert_eq!(
            error,
            PasswordHashError::Invalid {
                variable: "ANA_PASSWORD_HASH".to_owned(),
                source: PasswordError::NotArgon2id,
            }
        );
        assert!(
            error.to_string().starts_with("ANA_PASSWORD_HASH must be"),
            "{error}"
        );
        assert!(error.to_string().contains("single-quoted"), "{error}");
        assert!(!error.to_string().contains("19456,t=2"), "{error}");
    }

    #[test]
    fn tells_to_quote_only_a_hash_that_is_no_argon2id_one() {
        let error = PasswordHashError::Invalid {
            variable: "ANA_PASSWORD_HASH".to_owned(),
            source: PasswordError::OtherCosts,
        };

        assert_eq!(
            error.to_string(),
            "ANA_PASSWORD_HASH must be hashed with m=19456, t=2, p=1: run `hangar user hash` again"
        );
    }

    #[test]
    fn refuses_two_users_who_take_the_same_variable_only_when_it_is_set() {
        let hash = PasswordHash::new("correct horse").expect("hashed");
        let twins = [
            "{ name: Ana Maria, email: ana@example.com }",
            "{ name: Bo, email: bo@example.com }",
            "{ name: Ana-Maria, email: anamaria@example.com }",
        ];
        let set = PasswordHashes::from_variables([("ANA_MARIA_PASSWORD_HASH", hash.to_string())]);

        assert_eq!(
            set.fill(users(&twins)),
            Err(PasswordHashError::Shared {
                variable: "ANA_MARIA_PASSWORD_HASH".to_owned(),
                first: 0,
                second: 2,
            })
        );
        assert!(PasswordHashes::default().fill(users(&twins)).is_ok());

        let one_with_its_own = [
            twins[0],
            &format!("{{ name: Ana-Maria, email: anamaria@example.com, passwordHash: '{hash}' }}"),
        ];

        assert!(set.fill(users(&one_with_its_own)).is_ok());
    }

    #[test]
    fn keeps_the_password_hash_variables_alone_the_first_value_and_no_empty_one() {
        let hashes = PasswordHashes::from_variables([
            ("ANA_PASSWORD_HASH", "first"),
            ("ANA_PASSWORD_HASH", "second"),
            ("BO_PASSWORD_HASH", ""),
            ("HANGAR_SECRET", "secret"),
        ]);

        assert_eq!(format!("{hashes:?}"), r#"{"ANA_PASSWORD_HASH"}"#);
        assert_eq!(hashes.variables["ANA_PASSWORD_HASH"], "first");
    }

    #[test]
    fn reads_the_variables_of_the_env_file() {
        let hash = PasswordHash::new("correct horse").expect("hashed");
        let environment = Environment::with_file(&format!(
            "HANGAR_CORE_TEST_ANA_PASSWORD_HASH='{hash}'\nHANGAR_CORE_TEST_OTHER=1\n"
        ));
        let hashes = PasswordHashes::from_environment(&environment);

        assert_eq!(
            hashes.variables.get("HANGAR_CORE_TEST_ANA_PASSWORD_HASH"),
            Some(&hash.to_string())
        );
        assert!(!hashes.variables.contains_key("HANGAR_CORE_TEST_OTHER"));
    }

    #[test]
    fn keeps_the_values_out_of_debug() {
        let hash = PasswordHash::new("correct horse").expect("hashed");
        let hashes = PasswordHashes::from_variables([("ANA_PASSWORD_HASH", hash.to_string())]);

        assert!(!format!("{hashes:?}").contains("argon2id"));
    }
}
