//! The hashes of the users' passwords that Hangar's own environment gives, as `<NAME>_PASSWORD_HASH` or in the file
//! `<NAME>_PASSWORD_HASH_FILE` names, for the users whose `hangar.yml` entry has no `passwordHash`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::PathBuf;

use super::User;
use crate::{Environment, PasswordError, PasswordHash, VariableFileError, VariableValue};

/// The `*_PASSWORD_HASH` variables of Hangar's own environment, read once at the start: the process's, then those
/// of its `.env`, as [`Environment::variable`] reads one. A variable that is empty, or not Unicode, is not set.
///
/// A hash may also be in a file, as a Docker secret, that `<NAME>_PASSWORD_HASH_FILE` names, which
/// [`Environment::variable_or_file`] reads once, here, with the whitespace around it trimmed. A file that cannot be
/// read is kept as its error, as a hash that is wrong is kept as its text.
///
/// They are checked when a user takes one, by [`fill`](Self::fill): a variable no user takes is never refused. Its
/// `Debug` names the variables, never their values.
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
    /// The value of each `*_PASSWORD_HASH` variable, its own or its file's, or why it cannot be read, by its name.
    variables: BTreeMap<String, Result<VariableValue, VariableFileError>>,
}

impl PasswordHashes {
    /// What ends the name of a variable that gives a user's hash.
    pub const SUFFIX: &str = "_PASSWORD_HASH";

    /// The `*_PASSWORD_HASH` and `*_PASSWORD_HASH_FILE` variables of `environment`: the process's, and those its
    /// `.env` adds.
    pub fn from_environment(environment: &Environment) -> Self {
        Self::from_variables(environment.variables())
    }

    /// The `*_PASSWORD_HASH` and `*_PASSWORD_HASH_FILE` variables among `variables`, an empty one left out, each file
    /// read now; a name given twice keeps its first value, as the process's environment comes before `.env`.
    pub fn from_variables(
        variables: impl IntoIterator<Item = (impl Into<String>, impl Into<String>)>,
    ) -> Self {
        let mut kept: BTreeMap<String, String> = BTreeMap::new();

        for (name, value) in variables {
            let name = name.into();

            if Self::hash_variable(&name).is_some() && !kept.contains_key(&name) {
                kept.insert(name, value.into());
            }
        }

        let names: BTreeSet<&str> = kept
            .keys()
            .filter_map(|name| Self::hash_variable(name))
            .collect();
        let variables = names
            .into_iter()
            .filter_map(|name| {
                let value = Environment::variable_or_file(name, |name| kept.get(name).cloned());

                Some((name.to_owned(), value.transpose()?))
            })
            .collect();

        Self { variables }
    }

    /// The `*_PASSWORD_HASH` variable that `name` gives a hash of: itself, or the one its `_FILE` stands for.
    fn hash_variable(name: &str) -> Option<&str> {
        let variable = name.strip_suffix(Environment::FILE_SUFFIX).unwrap_or(name);

        variable.ends_with(Self::SUFFIX).then_some(variable)
    }

    /// `users` with the hash of each one that has no `passwordHash` taken from its
    /// [`password_variable`](User::password_variable), or the file its `_FILE` names, when the environment sets it.
    /// A user whose `hangar.yml` entry gives a hash keeps it, and their variable is not read.
    ///
    /// # Errors
    ///
    /// Returns [`PasswordHashError::Invalid`] when a variable a user takes is no hash `hangar user hash` printed,
    /// [`PasswordHashError::InvalidFile`] when its file holds none, [`PasswordHashError::File`] when its file cannot
    /// be read or both the variable and its `_FILE` are set, and [`PasswordHashError::Shared`] when two users with no
    /// `passwordHash` take the same variable: the server then signs nobody in, as it does while a user of the file is
    /// wrong.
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

            let value = value
                .as_ref()
                .map_err(|error| PasswordHashError::File(error.clone()))?;

            user.password_hash = Some(Self::parse(&variable, value)?);
            taken.insert(variable, index);
        }

        Ok(users)
    }

    /// The hash of `value`, which `variable` gives, or the error that names the variable or its file.
    fn parse(variable: &str, value: &VariableValue) -> Result<PasswordHash, PasswordHashError> {
        PasswordHash::parse(&value.text).map_err(|source| match &value.file {
            None => PasswordHashError::Invalid {
                variable: variable.to_owned(),
                source,
            },
            Some(path) => PasswordHashError::InvalidFile {
                variable: format!("{variable}{}", Environment::FILE_SUFFIX),
                path: path.clone(),
                source,
            },
        })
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

    /// The file that the variable's `_FILE` names holds no hash `hangar user hash` printed.
    #[error("{variable}: {} {source}", path.display())]
    InvalidFile {
        /// The `_FILE` variable.
        variable: String,
        /// The file it names.
        path: PathBuf,
        /// Why the hash is refused.
        source: PasswordError,
    },

    /// The file that the variable's `_FILE` names cannot be read, or both the variable and its `_FILE` are set.
    #[error(transparent)]
    File(VariableFileError),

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
    use std::path::{Path, PathBuf};

    use super::{PasswordHashError, PasswordHashes};
    use crate::{Environment, PasswordError, PasswordHash, User, VariableFileError};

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
        assert_eq!(
            hashes.variables["ANA_PASSWORD_HASH"]
                .as_ref()
                .map(|value| value.text.as_str()),
            Ok("first")
        );
    }

    #[test]
    fn reads_the_variables_of_the_env_file() {
        let hash = PasswordHash::new("correct horse").expect("hashed");
        let environment = Environment::with_file(&format!(
            "HANGAR_CORE_TEST_ANA_PASSWORD_HASH='{hash}'\nHANGAR_CORE_TEST_OTHER=1\n"
        ));
        let hashes = PasswordHashes::from_environment(&environment);

        assert_eq!(
            hashes.variables["HANGAR_CORE_TEST_ANA_PASSWORD_HASH"]
                .as_ref()
                .map(|value| value.text.clone()),
            Ok(hash.to_string())
        );
        assert!(!hashes.variables.contains_key("HANGAR_CORE_TEST_OTHER"));
    }

    #[test]
    fn keeps_the_values_out_of_debug() {
        let hash = PasswordHash::new("correct horse").expect("hashed");
        let hashes = PasswordHashes::from_variables([("ANA_PASSWORD_HASH", hash.to_string())]);

        assert!(!format!("{hashes:?}").contains("argon2id"));
    }

    /// A file of `dir` named `name` that holds `content`.
    fn file(dir: &Path, name: &str, content: &str) -> PathBuf {
        let path = dir.join(name);

        std::fs::write(&path, content).expect("the file is written");

        path
    }

    /// The hashes of `ANA_PASSWORD_HASH_FILE` set to `path`.
    fn from_file(path: &Path) -> PasswordHashes {
        PasswordHashes::from_variables([("ANA_PASSWORD_HASH_FILE", path.display().to_string())])
    }

    /// The error that filling Ana, who has no `passwordHash`, with `hashes` gives.
    fn error_for_ana(hashes: &PasswordHashes) -> PasswordHashError {
        hashes
            .fill(users(&["{ name: Ana, email: ana@example.com }"]))
            .expect_err("Ana's hash is refused")
    }

    #[test]
    fn gives_a_user_the_hash_of_the_file_their_file_variable_names() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let hash = PasswordHash::new("correct horse").expect("hashed");

        for (name, end) in [("plain", ""), ("lf", "\n"), ("crlf", "\r\n")] {
            let path = file(dir.path(), name, &format!("{hash}{end}"));
            let filled = from_file(&path)
                .fill(users(&["{ name: Ana, email: ana@example.com }"]))
                .expect("the hash is valid");

            assert!(signs_in(&filled[0], "correct horse"), "{end:?}");
        }
    }

    #[test]
    fn keeps_the_hash_of_hangar_yml_over_the_one_of_a_file() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let own = PasswordHash::new("from hangar.yml").expect("hashed");
        let hashes = from_file(&dir.path().join("missing"));
        let filled = hashes
            .fill(users(&[&format!(
                "{{ name: Ana, email: ana@example.com, passwordHash: '{own}' }}"
            )]))
            .expect("the file is not taken");

        assert!(signs_in(&filled[0], "from hangar.yml"));
    }

    #[test]
    fn refuses_a_missing_file_naming_the_variable_and_the_path() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let path = dir.path().join("missing");
        let error = error_for_ana(&from_file(&path));

        assert!(
            matches!(
                &error,
                PasswordHashError::File(VariableFileError::Unreadable { variable, .. })
                    if variable == "ANA_PASSWORD_HASH_FILE"
            ),
            "{error:?}"
        );
        assert!(
            error.to_string().starts_with(&format!(
                "ANA_PASSWORD_HASH_FILE: {} cannot be read: ",
                path.display()
            )),
            "{error}"
        );
    }

    #[test]
    fn refuses_a_file_that_is_no_hash_without_its_content_or_the_quoting_hint() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let path = file(dir.path(), "ana", "=19=19456,t=2,p=1\n");
        let error = error_for_ana(&from_file(&path));

        assert_eq!(
            error,
            PasswordHashError::InvalidFile {
                variable: "ANA_PASSWORD_HASH_FILE".to_owned(),
                path: path.clone(),
                source: PasswordError::NotArgon2id,
            }
        );
        assert_eq!(
            error.to_string(),
            format!(
                "ANA_PASSWORD_HASH_FILE: {} must be an argon2id hash, as `hangar user hash` prints one",
                path.display()
            )
        );
    }

    #[test]
    fn refuses_the_variable_and_its_file_both_set_without_either_hash() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let in_variable = PasswordHash::new("in the variable").expect("hashed");
        let in_file = PasswordHash::new("in the file").expect("hashed");
        let path = file(dir.path(), "ana", &in_file.to_string());
        let hashes = PasswordHashes::from_variables([
            ("ANA_PASSWORD_HASH", in_variable.to_string()),
            ("ANA_PASSWORD_HASH_FILE", path.display().to_string()),
        ]);
        let error = error_for_ana(&hashes);

        assert_eq!(
            error.to_string(),
            "ANA_PASSWORD_HASH and ANA_PASSWORD_HASH_FILE are both set: keep one"
        );
    }

    #[test]
    fn refuses_a_file_only_when_a_user_takes_it() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let hashes = from_file(&dir.path().join("missing"));

        assert!(
            hashes
                .fill(users(&["{ name: Bo, email: bo@example.com }"]))
                .is_ok()
        );
    }

    #[test]
    fn keeps_the_hash_of_a_file_out_of_debug() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let hash = PasswordHash::new("correct horse").expect("hashed");
        let hashes = from_file(&file(dir.path(), "ana", &hash.to_string()));

        assert_eq!(format!("{hashes:?}"), r#"{"ANA_PASSWORD_HASH"}"#);
    }
}
