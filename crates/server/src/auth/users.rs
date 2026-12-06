//! The users of `hangar.yml`, as the server keeps them, checked at each sign-in and each request, with the hashes of
//! Hangar's environment, passwords' and tokens', for those the file gives none. The last whole list stands while the
//! file is being written or does not parse.

use std::sync::Arc;

use hangar_core::{User, UserHashes};

use crate::store_files::StoreFiles;

/// The users the store's `hangar.yml` lists, each one with no `passwordHash` given the hash of their
/// `<NAME>_PASSWORD_HASH`, and each one with no `tokenHash` the hash of their `<NAME>_TOKEN_HASH`, when Hangar's
/// environment sets it, as [`UserHashes::fill`] gives them.
///
/// The users are those the server keeps, [`StoreFiles::users`], read again only when `hangar.yml` changes: at once
/// when Hangar saves it, at the watcher's event when it is written by hand, by git or by the CLI, and else at the next
/// save, store sync or restart. A user added can then sign in, and one removed, or whose credentials changed, is
/// refused at their next request, which a signed cookie alone cannot do. No request reads the file, but while no list
/// was read whole, as at a start with a broken `hangar.yml`.
///
/// The users are read apart from the rest of the file, with [`User::list`]: a mistake among them leaves the store's
/// other readers, the CLI, compose and the editor, working. A file not there, empty or whose users do not parse is no
/// list: the last whole list stands, the maintainer's choice of 2026-12-03, so that a pull, which removes the file
/// before it writes it back, signs nobody out. A user removed in the same edit as a mistake then keeps their access
/// until the file is fixed. With no whole list read since the start, nobody signs in, and the log says why. So too
/// while a hash of the environment that a user takes is wrong, two users take the same variable, or a token hash a
/// user takes is another user's: the log names the variable.
#[derive(Debug)]
pub(crate) struct Users {
    files: StoreFiles,
    hashes: UserHashes,
}

impl Users {
    /// The users of the `hangar.yml` of `files`, with the hashes of `hashes`, read from the environment at the start.
    pub(crate) fn new(files: StoreFiles, hashes: UserHashes) -> Self {
        Self { files, hashes }
    }

    /// The users listed now, the last whole list; none while no list was read whole, or a hash of the environment
    /// that one takes is wrong.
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
    use hangar_core::{DataDir, PasswordHash, Runtime, Store, TokenHash, UserHashes};

    use super::Users;
    use crate::store_files::StoreFiles;
    use crate::store_files::tests::seen;

    /// The store's files of the data directory at `dir`, not watched, as on a mount that sends no event: a change made
    /// by hand is read at the next [`StoreFiles::changed`] alone, as a sync says it.
    fn files(dir: &tempfile::TempDir) -> StoreFiles {
        let data_dir = DataDir::new(dir.path()).expect("a data directory");

        StoreFiles::unwatched(Store::new(String::new(), data_dir, Runtime::new()))
    }

    /// The users of the data directory at `dir`.
    fn users(dir: &tempfile::TempDir) -> Users {
        with_hashes(dir, UserHashes::default())
    }

    /// The users of the data directory at `dir`, with the hashes of `hashes`.
    fn with_hashes(dir: &tempfile::TempDir, hashes: UserHashes) -> Users {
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
    async fn reads_no_hangar_yml_at_a_request_and_refuses_a_user_removed_by_hand_unseen_at_the_next_change()
     {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let users = users(&dir);

        write(
            &dir,
            "categories: []\nusers:\n  - { name: Ana, email: ana@example.com }\n",
        );

        assert_eq!(
            users.find("ANA@example.com").await.map(|user| user.name),
            Some("Ana".to_owned())
        );

        // By hand, on a mount that sends no event.
        write(&dir, "categories: []\n");

        // No request reads the file: each finds the kept list.
        for _ in 0..1000 {
            assert!(users.find("ana@example.com").await.is_some());
        }

        // As a sync, or the next save, says it.
        users.files.changed().await;

        assert!(users.find("ana@example.com").await.is_none());
    }

    /// `hangar.yml` with Ana, whose token is `hgr_secret` when `with_token` says.
    fn ana(with_token: bool) -> String {
        let token = if with_token {
            format!(", tokenHash: '{}'", TokenHash::of("hgr_secret"))
        } else {
            String::new()
        };

        format!("categories: []\nusers:\n  - {{ name: Ana, email: ana@example.com{token} }}\n")
    }

    /// Whether the users take the token `hgr_secret`, as a request with it is checked.
    async fn takes_the_token(users: &Users) -> bool {
        let hash = TokenHash::of("hgr_secret");

        users
            .current()
            .await
            .iter()
            .any(|user| user.token_hash.as_ref() == Some(&hash))
    }

    #[tokio::test]
    async fn refuses_a_token_removed_by_hand_once_the_watcher_reloaded_the_users() {
        let dir = tempfile::tempdir().expect("a temporary directory");

        std::fs::create_dir_all(dir.path().join("app-store/.git")).expect("created");
        write(&dir, &ana(true));

        let data_dir = DataDir::new(dir.path()).expect("a data directory");
        let files = StoreFiles::new(Store::new(String::new(), data_dir, Runtime::new()));
        let users = Users::new(files.clone(), UserHashes::default());

        files.watching().await;
        assert!(takes_the_token(&users).await);

        write(&dir, &ana(false));

        seen("the token removed by hand", || async {
            !takes_the_token(&users).await
        })
        .await;
    }

    #[tokio::test]
    async fn takes_a_token_removed_by_hand_unseen_until_the_next_change() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let users = users(&dir);

        std::fs::create_dir_all(dir.path().join("app-store/.git")).expect("created");
        write(&dir, &ana(true));
        assert!(takes_the_token(&users).await);

        // By hand, on a mount that sends no event.
        write(&dir, &ana(false));
        assert!(takes_the_token(&users).await, "unseen: still taken");

        users.files.changed().await;

        assert!(!takes_the_token(&users).await, "refused once read again");
    }

    #[tokio::test]
    async fn keeps_the_last_whole_list_while_hangar_yml_is_removed_emptied_or_broken() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let users = users(&dir);
        let file = dir.path().join("app-store/config/hangar.yml");

        std::fs::create_dir_all(dir.path().join("app-store/.git")).expect("created");
        write(
            &dir,
            "categories: []\nusers:\n  - { name: Ana, email: ana@example.com }\n",
        );

        assert!(users.find("ana@example.com").await.is_some());

        // As a pull, which removes it, then writes it back empty, then whole; and a mistake in a user: each step read
        // again, as at the watcher's event.
        std::fs::remove_file(&file).expect("removed");
        users.files.changed().await;
        assert!(users.find("ana@example.com").await.is_some(), "not there");

        std::fs::write(&file, "").expect("written");
        users.files.changed().await;
        assert!(users.find("ana@example.com").await.is_some(), "empty");

        write(
            &dir,
            "categories: []\nusers:\n  - { name: Bo, email: bo }\n",
        );
        users.files.changed().await;
        assert!(users.find("ana@example.com").await.is_some(), "broken");

        write(
            &dir,
            "categories: []\nusers:\n  - { name: Bo, email: bo@example.com }\n",
        );
        users.files.changed().await;
        assert!(users.find("ana@example.com").await.is_none(), "whole again");
        assert!(users.find("bo@example.com").await.is_some());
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

    #[tokio::test(start_paused = true)]
    async fn reads_a_hangar_yml_broken_at_the_start_at_each_request_until_its_users_parse() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let users = users(&dir);

        std::fs::create_dir_all(dir.path().join("app-store/.git")).expect("created");
        write(
            &dir,
            "categories: []\nusers:\n  - { name: Ana, email: ana }\n",
        );

        assert!(users.find("ana@example.com").await.is_none(), "broken");

        // Fixed by hand, on a mount that sends no event, at once: no whole list is kept, so the next request reads it.
        write(
            &dir,
            "categories: []\nusers:\n  - { name: Ana, email: ana@example.com }\n",
        );

        assert!(users.find("ana@example.com").await.is_some(), "fixed");
    }

    #[tokio::test]
    async fn signs_nobody_in_while_a_token_hash_is_malformed_or_another_user_s() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let users = users(&dir);
        let hash = TokenHash::of("hgr_secret");

        for bo in ["abc".to_owned(), hash.to_string()] {
            write(
                &dir,
                &format!(
                    "categories: []\nusers:\n  - {{ name: Ana, email: ana@example.com, tokenHash: '{hash}' }}\n  - {{ name: Bo, email: bo@example.com, tokenHash: '{bo}' }}\n"
                ),
            );
            users.files.changed().await;

            assert!(users.read().await.is_err(), "{bo}");
            assert!(users.current().await.is_empty(), "{bo}");
        }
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
            UserHashes::from_variables([("ANA_PASSWORD_HASH", hash.to_string())]),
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
            UserHashes::from_variables([("BO_PASSWORD_HASH", "$v=19$m=19456")]),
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
