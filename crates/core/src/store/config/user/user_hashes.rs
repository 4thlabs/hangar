//! The hashes of the users' passwords and tokens that Hangar's own environment gives, as `<NAME>_PASSWORD_HASH` and
//! `<NAME>_TOKEN_HASH` or in the file their `_FILE` names, for the users whose `hangar.yml` entry has no
//! `passwordHash` or no `tokenHash`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::PathBuf;

use super::User;
use crate::{
    Environment, PasswordError, PasswordHash, TokenHash, TokenHashError, VariableFileError,
    VariableValue,
};

/// The `*_PASSWORD_HASH` and `*_TOKEN_HASH` variables of Hangar's own environment, read once at the start: the
/// process's, then those of its `.env`, as [`Environment::variable`] reads one. A variable that is empty, or not
/// Unicode, is not set.
///
/// A hash may also be in a file, as a Docker secret, that the variable's `_FILE` names, as
/// `<NAME>_PASSWORD_HASH_FILE`, which [`Environment::variable_or_file`] reads once, here, with the whitespace around it
/// trimmed. A file that cannot be read is kept as its error, as a hash that is wrong is kept as its text.
///
/// They are checked when a user takes one, by [`fill`](Self::fill): a variable no user takes is never refused. Its
/// `Debug` names the variables, never their values.
///
/// ```
/// use hangar_core::{PasswordHash, TokenHash, User, UserHashes};
///
/// let hash = PasswordHash::new("correct horse")?;
/// let hashes = UserHashes::from_variables([
///     ("ANA_PASSWORD_HASH", hash.to_string()),
///     ("ANA_TOKEN_HASH", TokenHash::of("hgr_secret").to_string()),
/// ]);
/// let users = hashes.fill(User::list("users:\n  - { name: Ana, email: ana@example.com }\n")?)?;
///
/// assert!(users[0].password_hash.as_ref().is_some_and(|hash| hash.verify("correct horse")));
/// assert!(users[0].token_hash.as_ref().is_some_and(|hash| hash.matches("hgr_secret")));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Default, PartialEq, Eq)]
pub struct UserHashes {
    /// The value of each `*_PASSWORD_HASH` and `*_TOKEN_HASH` variable, its own or its file's, or why it cannot be
    /// read, by its name.
    variables: BTreeMap<String, Result<VariableValue, VariableFileError>>,
}

impl UserHashes {
    /// What ends the name of a variable that gives a user's password hash.
    pub const PASSWORD_SUFFIX: &str = "_PASSWORD_HASH";

    /// What ends the name of a variable that gives a user's token hash.
    pub const TOKEN_SUFFIX: &str = "_TOKEN_HASH";

    /// The `*_PASSWORD_HASH` and `*_TOKEN_HASH` variables of `environment`, and their `_FILE`: the process's, and
    /// those its `.env` adds.
    pub fn from_environment(environment: &Environment) -> Self {
        Self::from_variables(environment.variables())
    }

    /// The `*_PASSWORD_HASH` and `*_TOKEN_HASH` variables, and their `_FILE`, among `variables`, an empty one left
    /// out, each file read now; a name given twice keeps its first value, as the process's environment comes before
    /// `.env`.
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

    /// The `*_PASSWORD_HASH` or `*_TOKEN_HASH` variable that `name` gives a hash of: itself, or the one its `_FILE`
    /// stands for.
    fn hash_variable(name: &str) -> Option<&str> {
        let variable = name.strip_suffix(Environment::FILE_SUFFIX).unwrap_or(name);

        [Self::PASSWORD_SUFFIX, Self::TOKEN_SUFFIX]
            .iter()
            .any(|suffix| variable.ends_with(suffix))
            .then_some(variable)
    }

    /// `users` with the password hash of each one that has no `passwordHash` taken from its
    /// [`password_variable`](User::password_variable), and the token hash of each one that has no `tokenHash` from
    /// its [`token_variable`](User::token_variable), or the file their `_FILE` names, when the environment sets it.
    /// A user whose `hangar.yml` entry gives a hash keeps it, and its variable is not read.
    ///
    /// # Errors
    ///
    /// Returns [`UserHashError::Invalid`] or [`UserHashError::InvalidToken`] when a variable a user takes is
    /// no hash `hangar user hash` or `hangar user token` printed, [`UserHashError::InvalidFile`] or
    /// [`UserHashError::InvalidTokenFile`] when its file holds none, [`UserHashError::File`] when its file
    /// cannot be read or both the variable and its `_FILE` are set, [`UserHashError::Shared`] when two users with
    /// no hash of their own take the same variable, and [`UserHashError::RepeatedToken`] when a token hash a user
    /// takes is another user's too: the server then signs nobody in, as it does while a user of the file is wrong.
    pub fn fill(&self, mut users: Vec<User>) -> Result<Vec<User>, UserHashError> {
        self.fill_with::<PasswordHash>(&mut users)?;

        let tokens = self.fill_with::<TokenHash>(&mut users)?;

        Self::check_unique_tokens(&users, &tokens)?;

        Ok(users)
    }

    /// `users` with the hash `H` of each one that has none taken from their variable, when the environment sets it;
    /// the index of each user who took one, in order, with the variable that gave it: their own, or its `_FILE`.
    fn fill_with<H: EnvironmentHash>(
        &self,
        users: &mut [User],
    ) -> Result<Vec<(usize, String)>, UserHashError> {
        // The variable each user takes, by the index of the first user who takes it.
        let mut taken: BTreeMap<String, usize> = BTreeMap::new();
        let mut filled = Vec::new();

        for (index, user) in users.iter_mut().enumerate() {
            if H::field(user).is_some() {
                continue;
            }

            let variable = H::variable(user);
            let Some(value) = self.variables.get(&variable) else {
                continue;
            };

            if let Some(&first) = taken.get(&variable) {
                return Err(UserHashError::Shared {
                    variable,
                    first,
                    second: index,
                });
            }

            let value = value
                .as_ref()
                .map_err(|error| UserHashError::File(error.clone()))?;

            *H::field(user) = Some(Self::parse::<H>(&variable, value)?);

            let given_by = match value.file {
                None => variable.clone(),
                Some(_) => Environment::file_variable(&variable),
            };

            taken.insert(variable, index);
            filled.push((index, given_by));
        }

        Ok(filled)
    }

    /// The hash `H` of `value`, which `variable` gives, or the error that names the variable or its file.
    fn parse<H: EnvironmentHash>(
        variable: &str,
        value: &VariableValue,
    ) -> Result<H, UserHashError> {
        H::parse(&value.text).map_err(|source| match &value.file {
            None => H::invalid(variable.to_owned(), source),
            Some(path) => {
                H::invalid_file(Environment::file_variable(variable), path.clone(), source)
            }
        })
    }

    /// Checks that the token hash each user of `filled` took from the environment, from the variable beside them, is
    /// no other user's, whether that user's is their `tokenHash` or comes from the environment too.
    fn check_unique_tokens(
        users: &[User],
        filled: &[(usize, String)],
    ) -> Result<(), UserHashError> {
        for (index, variable) in filled {
            let index = *index;
            let hash = users[index].token_hash.as_ref();
            let other = (0..users.len())
                .find(|&other| other != index && users[other].token_hash.as_ref() == hash);

            if let Some(other) = other {
                return Err(UserHashError::RepeatedToken {
                    variable: variable.clone(),
                    index,
                    other,
                });
            }
        }

        Ok(())
    }
}

impl fmt::Debug for UserHashes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.variables.keys()).finish()
    }
}

/// A hash a user may take from Hangar's environment, their password's or their token's: where it goes in the user,
/// the variable that gives it, how it is read, and the error of one that is wrong.
trait EnvironmentHash: Sized {
    /// Why a text is no such hash.
    type Error;

    /// The user's hash, from `hangar.yml` or filled.
    fn field(user: &mut User) -> &mut Option<Self>;

    /// The variable that gives the user's hash.
    fn variable(user: &User) -> String;

    /// The hash `text` holds.
    fn parse(text: &str) -> Result<Self, Self::Error>;

    /// The error of `variable`, which holds no such hash.
    fn invalid(variable: String, source: Self::Error) -> UserHashError;

    /// The error of the `_FILE` variable `variable`, whose file at `path` holds no such hash.
    fn invalid_file(variable: String, path: PathBuf, source: Self::Error) -> UserHashError;
}

impl EnvironmentHash for PasswordHash {
    type Error = PasswordError;

    fn field(user: &mut User) -> &mut Option<Self> {
        &mut user.password_hash
    }

    fn variable(user: &User) -> String {
        user.password_variable()
    }

    fn parse(text: &str) -> Result<Self, PasswordError> {
        Self::parse(text)
    }

    fn invalid(variable: String, source: PasswordError) -> UserHashError {
        UserHashError::Invalid { variable, source }
    }

    fn invalid_file(variable: String, path: PathBuf, source: PasswordError) -> UserHashError {
        UserHashError::InvalidFile {
            variable,
            path,
            source,
        }
    }
}

impl EnvironmentHash for TokenHash {
    type Error = TokenHashError;

    fn field(user: &mut User) -> &mut Option<Self> {
        &mut user.token_hash
    }

    fn variable(user: &User) -> String {
        user.token_variable()
    }

    fn parse(text: &str) -> Result<Self, TokenHashError> {
        Self::parse(text)
    }

    fn invalid(variable: String, source: TokenHashError) -> UserHashError {
        UserHashError::InvalidToken { variable, source }
    }

    fn invalid_file(variable: String, path: PathBuf, source: TokenHashError) -> UserHashError {
        UserHashError::InvalidTokenFile {
            variable,
            path,
            source,
        }
    }
}

/// A hash of Hangar's environment, a password's or a token's, that a user takes and that cannot sign them in. It
/// names the variable at fault, never its value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum UserHashError {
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

    /// The variable is no token hash `hangar user token` printed.
    #[error("{variable} {source}")]
    InvalidToken {
        /// The variable.
        variable: String,
        /// Why the hash is refused.
        source: TokenHashError,
    },

    /// The file that the variable's `_FILE` names holds no token hash `hangar user token` printed.
    #[error("{variable}: {} {source}", path.display())]
    InvalidTokenFile {
        /// The `_FILE` variable.
        variable: String,
        /// The file it names.
        path: PathBuf,
        /// Why the hash is refused.
        source: TokenHashError,
    },

    /// The file that the variable's `_FILE` names cannot be read, or both the variable and its `_FILE` are set.
    #[error(transparent)]
    File(VariableFileError),

    /// Two users with no hash of their own have names that give the same variable.
    #[error(
        "users[{first}] and users[{second}] both take their hash from {variable}: give one of them a {} or another \
         name",
        own_field(.variable)
    )]
    Shared {
        /// The variable.
        variable: String,
        /// The index of the first user in `users`.
        first: usize,
        /// The index of the second.
        second: usize,
    },

    /// The token hash a variable gives a user is another user's too, from their `tokenHash` or their own variable.
    #[error("users[{index}] takes {variable}, which is users[{other}]'s token hash too")]
    RepeatedToken {
        /// The variable, or its `_FILE` when the hash came from a file.
        variable: String,
        /// The index of the user who takes it in `users`.
        index: usize,
        /// The index of the user whose token hash it is too.
        other: usize,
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

/// The field of `hangar.yml` that gives a user the hash `variable` gives.
fn own_field(variable: &str) -> &'static str {
    if variable.ends_with(UserHashes::TOKEN_SUFFIX) {
        "tokenHash"
    } else {
        "passwordHash"
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::{UserHashError, UserHashes};
    use crate::{
        Environment, PasswordError, PasswordHash, TokenHash, TokenHashError, User,
        VariableFileError,
    };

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
        let hashes = UserHashes::from_variables([("ZO__MARTIN_PASSWORD_HASH", hash.to_string())]);
        let filled = hashes
            .fill(users(&["{ name: Zoé Martin, email: zoe@example.com }"]))
            .expect("the hash is valid");

        assert!(signs_in(&filled[0], "correct horse"));
    }

    #[test]
    fn keeps_the_hash_of_the_file_and_does_not_read_the_variable() {
        let file = PasswordHash::new("from the file").expect("hashed");
        let hashes = UserHashes::from_variables([("ANA_PASSWORD_HASH", "not a hash")]);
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
        let hashes = UserHashes::from_variables([("BO_PASSWORD_HASH", hash.to_string())]);
        let filled = hashes
            .fill(users(&["{ name: Ana, email: ana@example.com }"]))
            .expect("nothing to read");

        assert_eq!(filled[0].password_hash, None);
    }

    #[test]
    fn refuses_a_variable_that_is_no_hash_naming_it_and_not_its_value() {
        let hashes = UserHashes::from_variables([("ANA_PASSWORD_HASH", "=19=19456,t=2,p=1")]);
        let error = hashes
            .fill(users(&["{ name: Ana, email: ana@example.com }"]))
            .expect_err("the hash is refused");

        assert_eq!(
            error,
            UserHashError::Invalid {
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
        let error = UserHashError::Invalid {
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
        let set = UserHashes::from_variables([("ANA_MARIA_PASSWORD_HASH", hash.to_string())]);

        assert_eq!(
            set.fill(users(&twins)),
            Err(UserHashError::Shared {
                variable: "ANA_MARIA_PASSWORD_HASH".to_owned(),
                first: 0,
                second: 2,
            })
        );
        assert!(UserHashes::default().fill(users(&twins)).is_ok());

        let one_with_its_own = [
            twins[0],
            &format!("{{ name: Ana-Maria, email: anamaria@example.com, passwordHash: '{hash}' }}"),
        ];

        assert!(set.fill(users(&one_with_its_own)).is_ok());
    }

    #[test]
    fn keeps_the_password_hash_variables_alone_the_first_value_and_no_empty_one() {
        let hashes = UserHashes::from_variables([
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
        let hashes = UserHashes::from_environment(&environment);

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
        let hashes = UserHashes::from_variables([("ANA_PASSWORD_HASH", hash.to_string())]);

        assert!(!format!("{hashes:?}").contains("argon2id"));
    }

    /// A file of `dir` named `name` that holds `content`.
    fn file(dir: &Path, name: &str, content: &str) -> PathBuf {
        let path = dir.join(name);

        std::fs::write(&path, content).expect("the file is written");

        path
    }

    /// The hashes of `ANA_PASSWORD_HASH_FILE` set to `path`.
    fn from_file(path: &Path) -> UserHashes {
        UserHashes::from_variables([("ANA_PASSWORD_HASH_FILE", path.display().to_string())])
    }

    /// The error that filling Ana, who has no `passwordHash`, with `hashes` gives.
    fn error_for_ana(hashes: &UserHashes) -> UserHashError {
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
                UserHashError::File(VariableFileError::Unreadable { variable, .. })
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
            UserHashError::InvalidFile {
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
        let hashes = UserHashes::from_variables([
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

    /// Whether `user` signs in with `token`.
    fn takes(user: &User, token: &str) -> bool {
        user.token_hash
            .as_ref()
            .is_some_and(|hash| hash.matches(token))
    }

    #[test]
    fn gives_a_user_without_a_token_hash_the_one_of_their_variable() {
        let hashes = UserHashes::from_variables([(
            "ZO__MARTIN_TOKEN_HASH",
            TokenHash::of("hgr_zoe").to_string(),
        )]);
        let filled = hashes
            .fill(users(&["{ name: Zoé Martin, email: zoe@example.com }"]))
            .expect("the hash is valid");

        assert!(takes(&filled[0], "hgr_zoe"));
        assert_eq!(filled[0].password_hash, None);
    }

    #[test]
    fn gives_a_user_the_token_hash_of_the_file_their_file_variable_names() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let hash = TokenHash::of("hgr_ana");

        for (name, end) in [("plain", ""), ("lf", "\n"), ("crlf", "\r\n")] {
            let path = file(dir.path(), name, &format!("{hash}{end}"));
            let filled =
                UserHashes::from_variables([("ANA_TOKEN_HASH_FILE", path.display().to_string())])
                    .fill(users(&["{ name: Ana, email: ana@example.com }"]))
                    .expect("the hash is valid");

            assert!(takes(&filled[0], "hgr_ana"), "{end:?}");
        }
    }

    #[test]
    fn keeps_the_token_hash_of_the_file_and_does_not_read_the_variable() {
        let own = TokenHash::of("hgr_file");
        let hashes = UserHashes::from_variables([("ANA_TOKEN_HASH", "not a hash")]);
        let filled = hashes
            .fill(users(&[&format!(
                "{{ name: Ana, email: ana@example.com, tokenHash: '{own}' }}"
            )]))
            .expect("the variable is not read");

        assert!(takes(&filled[0], "hgr_file"));
    }

    #[test]
    fn gives_a_user_both_hashes_of_the_environment_and_names_both_in_debug() {
        let password = PasswordHash::new("correct horse").expect("hashed");
        let token = TokenHash::of("hgr_ana");
        let hashes = UserHashes::from_variables([
            ("ANA_PASSWORD_HASH", password.to_string()),
            ("ANA_TOKEN_HASH", token.to_string()),
        ]);
        let filled = hashes
            .fill(users(&["{ name: Ana, email: ana@example.com }"]))
            .expect("both are valid");

        assert!(signs_in(&filled[0], "correct horse"));
        assert!(takes(&filled[0], "hgr_ana"));
        assert_eq!(
            format!("{hashes:?}"),
            r#"{"ANA_PASSWORD_HASH", "ANA_TOKEN_HASH"}"#
        );
    }

    #[test]
    fn refuses_a_token_variable_that_is_no_hash_naming_it_and_not_its_value() {
        let error = error_for_ana(&UserHashes::from_variables([("ANA_TOKEN_HASH", "3f2a")]));

        assert_eq!(
            error,
            UserHashError::InvalidToken {
                variable: "ANA_TOKEN_HASH".to_owned(),
                source: TokenHashError,
            }
        );
        assert_eq!(
            error.to_string(),
            "ANA_TOKEN_HASH must be the SHA-256 of a token, 64 hexadecimal digits"
        );
    }

    #[test]
    fn refuses_a_token_file_that_is_no_hash_naming_the_variable_and_the_path() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let path = file(dir.path(), "ana", "3f2a\n");
        let error = error_for_ana(&UserHashes::from_variables([(
            "ANA_TOKEN_HASH_FILE",
            path.display().to_string(),
        )]));

        assert_eq!(
            error.to_string(),
            format!(
                "ANA_TOKEN_HASH_FILE: {} must be the SHA-256 of a token, 64 hexadecimal digits",
                path.display()
            )
        );
    }

    #[test]
    fn refuses_a_missing_token_file_and_the_token_variable_and_its_file_both_set() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let missing = dir.path().join("missing");
        let error = error_for_ana(&UserHashes::from_variables([(
            "ANA_TOKEN_HASH_FILE",
            missing.display().to_string(),
        )]));

        assert!(
            matches!(
                &error,
                UserHashError::File(VariableFileError::Unreadable { variable, .. })
                    if variable == "ANA_TOKEN_HASH_FILE"
            ),
            "{error:?}"
        );

        let hash = TokenHash::of("hgr_ana").to_string();
        let path = file(dir.path(), "ana", &hash);
        let error = error_for_ana(&UserHashes::from_variables([
            ("ANA_TOKEN_HASH", hash),
            ("ANA_TOKEN_HASH_FILE", path.display().to_string()),
        ]));

        assert_eq!(
            error.to_string(),
            "ANA_TOKEN_HASH and ANA_TOKEN_HASH_FILE are both set: keep one"
        );
    }

    #[test]
    fn refuses_two_users_who_take_the_same_token_variable() {
        let hashes = UserHashes::from_variables([(
            "ANA_MARIA_TOKEN_HASH",
            TokenHash::of("hgr_ana").to_string(),
        )]);
        let error = hashes
            .fill(users(&[
                "{ name: Ana Maria, email: ana@example.com }",
                "{ name: Ana-Maria, email: anamaria@example.com }",
            ]))
            .expect_err("both take it");

        assert_eq!(
            error.to_string(),
            "users[0] and users[1] both take their hash from ANA_MARIA_TOKEN_HASH: give one of them a tokenHash \
             or another name"
        );
    }

    #[test]
    fn refuses_a_token_hash_of_the_environment_that_another_user_has_in_hangar_yml() {
        let hash = TokenHash::of("hgr_same");
        let hashes = UserHashes::from_variables([("BO_TOKEN_HASH", hash.to_string())]);
        let error = hashes
            .fill(users(&[
                &format!("{{ name: Ana, email: ana@example.com, tokenHash: '{hash}' }}"),
                "{ name: Bo, email: bo@example.com }",
            ]))
            .expect_err("the hash is Ana's");

        assert_eq!(
            error,
            UserHashError::RepeatedToken {
                variable: "BO_TOKEN_HASH".to_owned(),
                index: 1,
                other: 0,
            }
        );
        assert_eq!(
            error.to_string(),
            "users[1] takes BO_TOKEN_HASH, which is users[0]'s token hash too"
        );
    }

    #[test]
    fn names_the_file_variable_of_a_token_hash_another_user_has_too() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let hash = TokenHash::of("hgr_same");
        let path = file(dir.path(), "bo", &format!("{hash}\n"));
        let hashes =
            UserHashes::from_variables([("BO_TOKEN_HASH_FILE", path.display().to_string())]);
        let error = hashes
            .fill(users(&[
                &format!("{{ name: Ana, email: ana@example.com, tokenHash: '{hash}' }}"),
                "{ name: Bo, email: bo@example.com }",
            ]))
            .expect_err("the hash is Ana's");

        assert_eq!(
            error.to_string(),
            "users[1] takes BO_TOKEN_HASH_FILE, which is users[0]'s token hash too"
        );
    }

    #[test]
    fn refuses_the_same_token_hash_in_two_users_variables() {
        let hash = TokenHash::of("hgr_same").to_string();
        let hashes =
            UserHashes::from_variables([("ANA_TOKEN_HASH", hash.clone()), ("BO_TOKEN_HASH", hash)]);
        let error = hashes
            .fill(users(&[
                "{ name: Ana, email: ana@example.com }",
                "{ name: Bo, email: bo@example.com }",
            ]))
            .expect_err("the same hash twice");

        assert_eq!(
            error,
            UserHashError::RepeatedToken {
                variable: "ANA_TOKEN_HASH".to_owned(),
                index: 0,
                other: 1,
            }
        );
    }

    #[test]
    fn reads_a_file_once_when_the_hashes_are_read_and_not_when_a_user_takes_it() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let path = file(dir.path(), "ana", &TokenHash::of("hgr_before").to_string());
        let hashes =
            UserHashes::from_variables([("ANA_TOKEN_HASH_FILE", path.display().to_string())]);

        std::fs::write(&path, TokenHash::of("hgr_after").to_string()).expect("written again");

        let filled = hashes
            .fill(users(&["{ name: Ana, email: ana@example.com }"]))
            .expect("the hash read at first is valid");

        assert!(takes(&filled[0], "hgr_before"));
        assert!(!takes(&filled[0], "hgr_after"));
    }
}
