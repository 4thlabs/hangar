//! `hangar user`: what a user of `hangar.yml` needs from a shell.

use std::io::{self, BufRead, IsTerminal, Write};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hangar_core::{PasswordHash, TokenHash};

use crate::failure::Failure;

/// The commands of `hangar user`.
#[derive(Debug)]
pub(crate) struct UserCommands;

impl UserCommands {
    /// `user hash`: prints the argon2id hash of a password, for a user of `hangar.yml`: their `passwordHash`, or
    /// `<NAME>_PASSWORD_HASH` in Hangar's environment.
    ///
    /// On a terminal, the password is asked twice, without echo; otherwise its first line is read from stdin, so that
    /// a script pipes it in. The hash alone goes to stdout. Hashing blocks for some 50 ms, off the runtime's thread.
    pub(crate) async fn hash() -> Result<(), Failure> {
        let hash = tokio::task::spawn_blocking(|| -> Result<PasswordHash, Failure> {
            Ok(PasswordHash::new(&Self::read_password()?)?)
        })
        .await
        .map_err(|error| Failure::Startup(io::Error::other(error)))??;
        let mut stdout = io::stdout().lock();

        writeln!(stdout, "{hash}").map_err(Failure::Write)
    }

    /// `user token`: prints a new token, `hgr_` and 32 random bytes from the OS in base64url, and its SHA-256, for a
    /// user of `hangar.yml`: their `tokenHash`, which an agent then signs in with as `Authorization: Bearer <token>`.
    ///
    /// The token is printed once and kept nowhere: it goes to stdout, on the line `token: …`, then its hash on the line
    /// `tokenHash: …`.
    pub(crate) fn token() -> Result<(), Failure> {
        Self::print_token(io::stdout().lock())
    }

    /// Writes a new token and its hash to `output`.
    fn print_token(mut output: impl Write) -> Result<(), Failure> {
        let mut bytes = [0_u8; 32];

        getrandom::fill(&mut bytes).map_err(Failure::Random)?;

        let token = format!("hgr_{}", URL_SAFE_NO_PAD.encode(bytes));
        let hash = TokenHash::of(&token);

        writeln!(output, "token: {token}\ntokenHash: {hash}").map_err(Failure::Write)
    }

    /// The password, typed twice on the terminal or read from stdin.
    fn read_password() -> Result<String, Failure> {
        if !io::stdin().is_terminal() {
            return Self::read_line(io::stdin().lock());
        }

        let password = rpassword::prompt_password("Password: ").map_err(Failure::ReadPassword)?;
        let again = rpassword::prompt_password("Again: ").map_err(Failure::ReadPassword)?;

        if password != again {
            return Err(Failure::PasswordMismatch);
        }

        Ok(password)
    }

    /// The first line of `input`, without its line ending.
    fn read_line(mut input: impl BufRead) -> Result<String, Failure> {
        let mut line = String::new();

        input.read_line(&mut line).map_err(Failure::ReadPassword)?;

        let password = line
            .strip_suffix('\n')
            .map(|line| line.strip_suffix('\r').unwrap_or(line))
            .unwrap_or(&line);

        Ok(password.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use hangar_core::TokenHash;

    use super::UserCommands;

    /// The token and the hash `user token` prints.
    fn print_token() -> (String, String) {
        let mut output = Vec::new();

        UserCommands::print_token(&mut output).expect("printed");

        let output = String::from_utf8(output).expect("UTF-8");
        let lines: Vec<&str> = output.lines().collect();
        let [token, hash] = lines[..] else {
            panic!("two lines: {output:?}");
        };
        let token = token.strip_prefix("token: ").expect("the token's line");
        let hash = hash.strip_prefix("tokenHash: ").expect("the hash's line");

        (token.to_owned(), hash.to_owned())
    }

    #[test]
    fn prints_a_token_and_its_hash() {
        let (token, hash) = print_token();
        let random = token.strip_prefix("hgr_").expect("the prefix");

        assert_eq!(random.len(), 43, "{token}");
        assert!(
            random
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'),
            "{token}"
        );
        assert_eq!(hash, TokenHash::of(&token).to_string());
        assert!(
            TokenHash::parse(&hash)
                .expect("a tokenHash")
                .matches(&token)
        );
    }

    #[test]
    fn prints_another_token_each_time() {
        let (first, first_hash) = print_token();
        let (second, second_hash) = print_token();

        assert_ne!(first, second);
        assert_ne!(first_hash, second_hash);
    }

    #[test]
    fn reads_the_first_line_without_its_ending() {
        for input in [
            "correct horse\n",
            "correct horse\r\n",
            "correct horse",
            "correct horse\nmore\n",
        ] {
            let password = UserCommands::read_line(input.as_bytes()).expect("read");

            assert_eq!(password, "correct horse", "{input:?}");
        }
    }

    #[test]
    fn keeps_the_spaces_of_a_password() {
        let password = UserCommands::read_line(" correct horse \n".as_bytes()).expect("read");

        assert_eq!(password, " correct horse ");
    }
}
