//! The hash of a user's token, as `hangar.yml` holds it: the SHA-256 of the token, in hexadecimal.

use std::fmt;

use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

/// A text that is no token hash `hangar.yml` can hold.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("must be the SHA-256 of a token, 64 hexadecimal digits")]
pub struct TokenHashError;

/// The SHA-256 of a token, which `hangar.yml` holds as 64 hexadecimal digits and the server compares the hash of a
/// request's `Authorization: Bearer` token with.
///
/// The token itself is never kept: its hash alone signs its user in, and a hash read from the store tells nothing of
/// the token. A token is random and long, so a fast hash is enough, with no salt and no cost: nobody guesses it from
/// its hash.
///
/// ```
/// use hangar_core::TokenHash;
///
/// let stored = TokenHash::parse(&TokenHash::of("hgr_secret").to_string())?;
///
/// assert!(stored.matches("hgr_secret"));
/// assert!(!stored.matches("hgr_another"));
/// # Ok::<(), hangar_core::TokenHashError>(())
/// ```
#[derive(Clone, Eq)]
pub struct TokenHash([u8; 32]);

impl TokenHash {
    /// The hash of `token`.
    pub fn of(token: &str) -> Self {
        Self(Sha256::digest(token.as_bytes()).into())
    }

    /// The hash that `text` holds, as `hangar.yml` gives it: 64 hexadecimal digits, in either case.
    ///
    /// # Errors
    ///
    /// Returns [`TokenHashError`] for a text that is not 64 hexadecimal digits.
    pub fn parse(text: &str) -> Result<Self, TokenHashError> {
        let digits = text.as_bytes();

        if digits.len() != 64 {
            return Err(TokenHashError);
        }

        let mut hash = [0; 32];

        for (byte, [high, low]) in hash.iter_mut().zip(digits.as_chunks::<2>().0) {
            *byte = (Self::digit(*high)? << 4) | Self::digit(*low)?;
        }

        Ok(Self(hash))
    }

    /// Whether `token` is the one hashed, compared in constant time.
    pub fn matches(&self, token: &str) -> bool {
        Self::of(token) == *self
    }

    /// The value of the hexadecimal digit `digit`.
    fn digit(digit: u8) -> Result<u8, TokenHashError> {
        char::from(digit)
            .to_digit(16)
            .and_then(|value| u8::try_from(value).ok())
            .ok_or(TokenHashError)
    }
}

impl PartialEq for TokenHash {
    /// Compared in constant time, so that the time of a comparison with a token's hash tells nothing of a stored one.
    fn eq(&self, other: &Self) -> bool {
        self.0.ct_eq(&other.0).into()
    }
}

impl fmt::Display for TokenHash {
    /// The 64 hexadecimal digits, in lower case, as `hangar.yml` holds them.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl fmt::Debug for TokenHash {
    /// The algorithm alone, as for a password's hash.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TokenHash(sha256)")
    }
}

#[cfg(test)]
mod tests {
    use super::{TokenHash, TokenHashError};

    #[test]
    fn matches_the_token_it_hashed_and_no_other() {
        let hash = TokenHash::of("hgr_secret");

        assert!(hash.matches("hgr_secret"));
        assert!(!hash.matches("hgr_secret "));
        assert!(!hash.matches(""));
    }

    #[test]
    fn is_the_sha_256_of_the_token_in_hexadecimal() {
        assert_eq!(
            TokenHash::of("abc").to_string(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn reads_back_the_hash_it_prints_in_either_case() {
        let hash = TokenHash::of("hgr_secret").to_string();

        for text in [hash.clone(), hash.to_uppercase()] {
            let parsed = TokenHash::parse(&text).expect("parsed");

            assert!(parsed.matches("hgr_secret"), "{text}");
            assert_eq!(parsed.to_string(), hash);
        }
    }

    #[test]
    fn refuses_what_is_not_64_hexadecimal_digits() {
        let hash = TokenHash::of("hgr_secret").to_string();

        for text in [
            String::new(),
            hash[..63].to_owned(),
            format!("{hash}0"),
            format!("{}g", &hash[..63]),
            format!(" {}", &hash[..63]),
            format!("{}é", &hash[..62]),
            "+".repeat(64),
        ] {
            assert_eq!(TokenHash::parse(&text), Err(TokenHashError), "{text:?}");
        }
    }

    #[test]
    fn keeps_the_hash_out_of_debug() {
        assert_eq!(
            format!("{:?}", TokenHash::of("hgr_secret")),
            "TokenHash(sha256)"
        );
    }
}
