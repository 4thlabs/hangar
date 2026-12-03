//! The users of `hangar.yml`, as the store's files keep them, taken at each sign-in and each request, so that a user
//! removed is signed out, with the hashes of Hangar's environment for those the file gives none.

use std::sync::Arc;

use hangar_core::{PasswordHashes, User};

use crate::store_files::StoreFiles;

/// The users the store's `hangar.yml` lists, each one with no `passwordHash` given the hash of their
/// `<NAME>_PASSWORD_HASH`, when Hangar's environment sets it.
///
/// The users are taken from the store's files at each call, which read `hangar.yml` again each time Hangar writes it: a
/// user added in the editor can sign in at once, and one removed, or whose credentials changed, is refused at their
/// next request, which a signed cookie alone cannot do. A file edited by hand is read again after the next save or sync
/// of the store, or a restart.
///
/// The users are read apart from the rest of the file, with [`User::list`]: a mistake among them leaves the store's
/// other readers, the CLI, compose and the editor, working. The server then signs nobody in, and logs why, until the
/// file is fixed: it never guesses which users a broken list meant. So too while a hash of the environment that a
/// user takes is wrong, or two users take the same one: the log names the variable.
#[derive(Debug)]
pub(crate) struct Users {
    files: StoreFiles,
    hashes: PasswordHashes,
}

impl Users {
    /// The users of the `hangar.yml` of `files`, with the hashes of `hashes`, read from the environment at the start.
    pub(crate) fn new(files: StoreFiles, hashes: PasswordHashes) -> Self {
        Self { files, hashes }
    }

    /// The users listed now; none while the file cannot be read, its users are wrong, or a hash of the environment
    /// that one takes is.
    pub(crate) async fn current(&self) -> Arc<[User]> {
        match self.read().await {
            Ok(users) => Arc::from(users),
            Err(error) => {
                tracing::error!("the users cannot sign in: {error}");

                Arc::from([])
            }
        }
    }

    /// The user whose email is `email`, whatever its case.
    pub(crate) async fn find(&self, email: &str) -> Option<User> {
        self.current()
            .await
            .iter()
            .find(|user| user.has_email(email))
            .cloned()
    }

    /// The users of the file with the hashes of the environment, none when the store has no `hangar.yml` yet.
    async fn read(&self) -> Result<Vec<User>, String> {
        let users = self
            .files
            .users()
            .await
            .map_err(|error| error.to_string())?;

        self.hashes
            .fill(users.to_vec())
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use hangar_core::{DataDir, PasswordHash, PasswordHashes, Runtime, Store};

    use super::Users;
    use crate::store_files::StoreFiles;

    /// The store's files of the data directory at `dir`.
    fn files(dir: &tempfile::TempDir) -> StoreFiles {
        let data_dir = DataDir::new(dir.path()).expect("a data directory");

        StoreFiles::new(Store::new(String::new(), data_dir, Runtime::new()))
    }

    /// The users of the data directory at `dir`.
    fn users(dir: &tempfile::TempDir) -> Users {
        with_hashes(dir, PasswordHashes::default())
    }

    /// The users of the data directory at `dir`, with the hashes of `hashes`.
    fn with_hashes(dir: &tempfile::TempDir, hashes: PasswordHashes) -> Users {
        Users::new(files(dir), hashes)
    }

    /// Writes `source` to the `hangar.yml` of `dir`.
    fn write(dir: &tempfile::TempDir, source: &str) {
        let data_dir = DataDir::new(dir.path()).expect("a data directory");
        let file = data_dir.config_file();

        std::fs::create_dir_all(file.parent().expect("a folder")).expect("created");
        std::fs::write(file, source).expect("written");
    }

    #[tokio::test]
    async fn lists_nobody_without_a_hangar_yml() {
        let dir = tempfile::tempdir().expect("a temporary directory");

        assert!(users(&dir).current().await.is_empty());
    }

    #[tokio::test]
    async fn keeps_the_users_until_hangar_writes_the_file() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let files = files(&dir);
        let users = Users::new(files.clone(), PasswordHashes::default());

        write(
            &dir,
            "categories: []\nusers:\n  - { name: Ana, email: ana@example.com }\n",
        );

        assert_eq!(
            users.find("ANA@example.com").await.map(|user| user.name),
            Some("Ana".to_owned())
        );

        write(&dir, "categories: []\n");

        assert!(
            users.find("ana@example.com").await.is_some(),
            "a hand edit waits for Hangar's next write"
        );

        files.config_changed();

        assert_eq!(users.find("ana@example.com").await, None);
    }

    #[tokio::test]
    async fn signs_nobody_in_while_a_user_is_wrong() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let users = users(&dir);

        write(
            &dir,
            "categories: []\nusers:\n  - { name: Ana, email: ana@example.com }\n  - { name: Bo, email: bo }\n",
        );

        assert!(users.find("ana@example.com").await.is_none());
    }

    #[tokio::test]
    async fn reads_the_users_whatever_the_rest_of_the_file_holds() {
        let dir = tempfile::tempdir().expect("a temporary directory");

        write(
            &dir,
            "categories: 3\nusers:\n  - { name: Ana, email: ana@example.com }\n",
        );

        assert!(users(&dir).find("ana@example.com").await.is_some());
    }

    #[tokio::test]
    async fn gives_a_user_without_a_hash_the_one_of_the_environment() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let hash = PasswordHash::new("correct horse").expect("hashed");
        let users = with_hashes(
            &dir,
            PasswordHashes::from_variables([("ANA_PASSWORD_HASH", hash.to_string())]),
        );

        write(
            &dir,
            "categories: []\nusers:\n  - { name: Ana, email: ana@example.com }\n",
        );

        let ana = users.find("ana@example.com").await.expect("Ana is listed");

        assert!(
            ana.password_hash
                .is_some_and(|hash| hash.verify("correct horse"))
        );
    }

    #[tokio::test]
    async fn says_which_variable_signs_nobody_in() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let users = with_hashes(
            &dir,
            PasswordHashes::from_variables([("BO_PASSWORD_HASH", "$v=19$m=19456")]),
        );
        let hash = PasswordHash::new("correct horse").expect("hashed");

        write(
            &dir,
            &format!(
                "categories: []\nusers:\n  - {{ name: Ana, email: ana@example.com, passwordHash: '{hash}' }}\n  - {{ name: Bo, email: bo@example.com }}\n"
            ),
        );

        let error = users.read().await.expect_err("Bo's hash is wrong");

        assert!(error.starts_with("BO_PASSWORD_HASH must be"), "{error}");
        assert!(users.find("ana@example.com").await.is_none());
    }
}
