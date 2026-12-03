//! The variables Hangar reads: from the process's environment, else from the `.env` of the working directory, as the
//! Waku version and the Node CLI read them with `dotenv/config`. A secret's value may also come from a file, as Docker
//! mounts one, which `<NAME>_FILE` names.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::{self, Read};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use crate::{DataDir, Dotenv, StoreError};

/// The environment of the binary and of the server: the process's, then what `.env` adds to it, read by dotenv's own
/// rules, values taken as they are written and lines it does not read skipped. A variable that is empty, or not
/// Unicode, is not set.
///
/// ```
/// use hangar_core::Environment;
///
/// let environment = Environment::with_file("HANGAR_DOC_EXAMPLE=on\nHANGAR_DOC_EMPTY=\n");
///
/// assert_eq!(environment.variable("HANGAR_DOC_EXAMPLE").as_deref(), Some("on"));
/// assert_eq!(environment.variable("HANGAR_DOC_EMPTY"), None);
/// ```
#[derive(Debug, Clone, Default)]
pub struct Environment {
    /// The variables of `.env` that the process's environment does not set, which the children get too.
    file_variables: BTreeMap<String, String>,
}

impl Environment {
    /// The file read at the start, in the working directory alone, as `dotenv/config` reads it.
    pub const FILE: &str = ".env";

    /// The variable that names the git URL of the store.
    pub const STORE_URL: &str = "HANGAR_STORE_URL";

    /// What ends the name of a variable that names the file of another one's value: `ANA_PASSWORD_HASH_FILE` for
    /// `ANA_PASSWORD_HASH`, as the official images of Docker read `POSTGRES_PASSWORD_FILE`.
    pub const FILE_SUFFIX: &str = "_FILE";

    /// The most bytes the file of a `_FILE` variable holds: 4 KiB, far more than a secret, as a hash of some 100
    /// bytes, so that a file named by mistake is refused rather than read whole.
    pub const FILE_MAX_LENGTH: u64 = 4096;

    /// The process's environment, and the `.env` of the working directory under it. A missing file adds nothing.
    ///
    /// # Errors
    ///
    /// Returns the error of the read when the file is there but cannot be read.
    pub fn load() -> io::Result<Self> {
        match std::fs::read(Path::new(Self::FILE)) {
            // Decoded as Node decodes it, a byte that is not UTF-8 replaced rather than failing the file.
            Ok(bytes) => Ok(Self::with_file(&String::from_utf8_lossy(&bytes))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }

    /// The process's environment, and the variables of `source`, a `.env` file's content, under it.
    pub fn with_file(source: &str) -> Self {
        let file_variables = Dotenv::parse(source)
            .into_iter()
            .filter(|(key, _)| std::env::var_os(key).is_none())
            .collect();

        Self { file_variables }
    }

    /// The variables of `.env` that the process's environment does not set: those to pass on to the children, as
    /// `dotenv/config` does by setting them in the Node process's environment.
    pub fn file_variables(&self) -> &BTreeMap<String, String> {
        &self.file_variables
    }

    /// Every variable: the process's, then those `.env` adds. One that is not Unicode is left out.
    pub fn variables(&self) -> impl Iterator<Item = (String, String)> + '_ {
        let process = std::env::vars_os().filter_map(|(name, value)| {
            Some((name.into_string().ok()?, value.into_string().ok()?))
        });
        let file = self
            .file_variables
            .iter()
            .map(|(name, value)| (name.clone(), value.clone()));

        process.chain(file)
    }

    /// The variable that names the file of `name`'s value: `name` with [`FILE_SUFFIX`](Self::FILE_SUFFIX) at its end.
    ///
    /// ```
    /// use hangar_core::Environment;
    ///
    /// assert_eq!(Environment::file_variable("HANGAR_SECRET"), "HANGAR_SECRET_FILE");
    /// ```
    pub fn file_variable(name: &str) -> String {
        format!("{name}{}", Self::FILE_SUFFIX)
    }

    /// The value of `name`, which `variable` gives by the name of each variable, or the content of the file that
    /// `<name>_FILE` names, read now and trimmed of the whitespace around it: Docker's convention for a secret,
    /// mounted under `/run/secrets`. `None` when neither is set; a variable that is empty is not set, nor a file
    /// that is empty once trimmed.
    ///
    /// The file is read by this call alone, and its caller reads it once, at the start: a process that should see a
    /// change of the file is restarted. It is opened without waiting for a writer, so that a FIFO named by mistake
    /// is refused rather than waited on.
    ///
    /// ```
    /// use std::collections::HashMap;
    ///
    /// use hangar_core::Environment;
    ///
    /// let dir = tempfile::tempdir()?;
    /// let file = dir.path().join("token");
    /// std::fs::write(&file, "s3cret\n")?;
    /// let variables = HashMap::from([("TOKEN_FILE", file.display().to_string())]);
    /// let value = Environment::variable_or_file("TOKEN", |name| variables.get(name).cloned())?
    ///     .expect("the file is set");
    ///
    /// assert_eq!(value.text, "s3cret");
    /// assert_eq!(value.file.as_deref(), Some(file.as_path()));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`VariableFileError::Unreadable`] when the file cannot be read, or is not UTF-8,
    /// [`VariableFileError::NotAFile`] when it is no regular file, as a FIFO, a device or a folder,
    /// [`VariableFileError::TooLarge`] when it holds more than [`FILE_MAX_LENGTH`](Self::FILE_MAX_LENGTH) bytes, and
    /// [`VariableFileError::BothSet`] when both the variable and its `_FILE` are set, as the official images refuse.
    pub fn variable_or_file(
        name: &str,
        variable: impl Fn(&str) -> Option<String>,
    ) -> Result<Option<VariableValue>, VariableFileError> {
        let file_variable = Self::file_variable(name);
        let variable = |name: &str| variable(name).filter(|value| !value.is_empty());

        match (variable(name), variable(&file_variable)) {
            (None, None) => Ok(None),
            (Some(text), None) => Ok(Some(VariableValue { text, file: None })),
            (Some(_), Some(_)) => Err(VariableFileError::BothSet {
                variable: name.to_owned(),
            }),
            (None, Some(path)) => {
                let path = PathBuf::from(path);
                let text = Self::read_secret_file(&file_variable, &path)?;

                Ok(Some(VariableValue {
                    text,
                    file: Some(path),
                })
                .filter(|value| !value.text.is_empty()))
            }
        }
    }

    /// The content of the file at `path`, which `variable` names, trimmed: a regular file of
    /// [`FILE_MAX_LENGTH`](Self::FILE_MAX_LENGTH) bytes at most, in UTF-8.
    fn read_secret_file(variable: &str, path: &Path) -> Result<String, VariableFileError> {
        let unreadable = |reason: String| VariableFileError::Unreadable {
            variable: variable.to_owned(),
            path: path.to_owned(),
            reason,
        };
        let not_a_file = || VariableFileError::NotAFile {
            variable: variable.to_owned(),
            path: path.to_owned(),
        };
        let file = Self::open_secret_file(path).map_err(|error| {
            if Self::is_special(&error) {
                not_a_file()
            } else {
                unreadable(error.to_string())
            }
        })?;
        let metadata = file
            .metadata()
            .map_err(|error| unreadable(error.to_string()))?;

        if !metadata.is_file() {
            return Err(not_a_file());
        }

        let mut bytes = Vec::new();

        file.take(Self::FILE_MAX_LENGTH + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| unreadable(error.to_string()))?;

        if bytes.len() as u64 > Self::FILE_MAX_LENGTH {
            return Err(VariableFileError::TooLarge {
                variable: variable.to_owned(),
                path: path.to_owned(),
            });
        }

        let content = String::from_utf8(bytes).map_err(|_| unreadable("not UTF-8".to_owned()))?;

        Ok(content.trim().to_owned())
    }

    /// The file at `path`, opened to read without waiting for a writer: a FIFO opens at once, and `fstat` then says it
    /// is no regular file.
    fn open_secret_file(path: &Path) -> io::Result<File> {
        let mut options = OpenOptions::new();

        options.read(true);

        #[cfg(unix)]
        options.custom_flags(nix::libc::O_NONBLOCK | nix::libc::O_NOCTTY);

        options.open(path)
    }

    /// Whether the open failed on what is no regular file: a device with nothing behind it, as `ENXIO` says.
    fn is_special(error: &io::Error) -> bool {
        #[cfg(unix)]
        {
            error.raw_os_error() == Some(nix::libc::ENXIO)
        }

        #[cfg(not(unix))]
        {
            let _ = error;
            false
        }
    }

    /// A variable, from the process's environment, else from `.env`; one that is empty, or not Unicode, is not set.
    pub fn variable(&self, name: &str) -> Option<String> {
        let value = match std::env::var(name) {
            Ok(value) => value,
            Err(_) => self.file_variables.get(name).cloned().unwrap_or_default(),
        };

        Some(value).filter(|value| !value.is_empty())
    }

    /// The data directory, from `HANGAR_DATA_DIR`.
    ///
    /// # Errors
    ///
    /// Returns [`StoreError::DataDirNotSet`] when the variable is not set, and the errors of [`DataDir::new`] when it
    /// does not name a usable path.
    pub fn data_dir(&self) -> Result<DataDir, StoreError> {
        let Some(root) = self.variable(DataDir::VARIABLE) else {
            return Err(StoreError::DataDirNotSet);
        };

        DataDir::new(root)
    }

    /// The hostname of this process, when it can be read: in a container, Docker sets it to the container's short id,
    /// unless the container is given a hostname of its own or runs on the host's network.
    pub fn hostname() -> Option<String> {
        #[cfg(unix)]
        {
            nix::unistd::gethostname()
                .ok()
                .and_then(|name| name.into_string().ok())
        }

        #[cfg(not(unix))]
        {
            None
        }
    }
}

/// A variable's value, as [`Environment::variable_or_file`] reads it: the variable's own, or a file's. Its `Debug`
/// names the file, never the value.
#[derive(Clone, PartialEq, Eq)]
pub struct VariableValue {
    /// The value; a file's is trimmed of the whitespace around it, as the newline a command writes at its end.
    pub text: String,
    /// The file the value was read from, which `<NAME>_FILE` names; `None` when it is the variable's own.
    pub file: Option<PathBuf>,
}

impl fmt::Debug for VariableValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VariableValue")
            .field("file", &self.file)
            .finish_non_exhaustive()
    }
}

/// A variable whose value cannot be read: its `_FILE` names a file that cannot be, or it is set twice. It names the
/// variables and the file, never a value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum VariableFileError {
    /// The file that the `_FILE` variable names cannot be read: missing, not allowed, or not UTF-8.
    #[error("{variable}: {} cannot be read: {reason}", path.display())]
    Unreadable {
        /// The `_FILE` variable.
        variable: String,
        /// The file it names.
        path: PathBuf,
        /// Why the read failed.
        reason: String,
    },

    /// The file that the `_FILE` variable names is no regular file: a FIFO, a device or a folder.
    #[error("{variable}: {} is not a regular file", path.display())]
    NotAFile {
        /// The `_FILE` variable.
        variable: String,
        /// The file it names.
        path: PathBuf,
    },

    /// The file that the `_FILE` variable names holds more than [`Environment::FILE_MAX_LENGTH`] bytes.
    #[error("{variable}: {} is larger than {} bytes", path.display(), Environment::FILE_MAX_LENGTH)]
    TooLarge {
        /// The `_FILE` variable.
        variable: String,
        /// The file it names.
        path: PathBuf,
    },

    /// Both the variable and its `_FILE` are set.
    #[error(
        "{variable} and {variable}{} are both set: keep one",
        Environment::FILE_SUFFIX
    )]
    BothSet {
        /// The variable, without its `_FILE`.
        variable: String,
    },
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::Path;

    use super::{Environment, VariableFileError, VariableValue};

    /// What [`Environment::variable_or_file`] reads of `name` among `variables`.
    fn read(
        name: &str,
        variables: &[(&str, &str)],
    ) -> Result<Option<VariableValue>, VariableFileError> {
        let variables: HashMap<&str, &str> = variables.iter().copied().collect();

        Environment::variable_or_file(name, |name| {
            variables.get(name).map(|value| (*value).to_owned())
        })
    }

    /// A file of `dir` named `name` that holds `content`, and its path as a variable gives it.
    fn file(dir: &Path, name: &str, content: &str) -> String {
        let path = dir.join(name);

        std::fs::write(&path, content).expect("the file is written");

        path.display().to_string()
    }

    #[test]
    fn reads_the_variable_itself() {
        let value = read("TOKEN", &[("TOKEN", " s3cret ")]).expect("read");

        assert_eq!(
            value,
            Some(VariableValue {
                text: " s3cret ".to_owned(),
                file: None,
            })
        );
    }

    #[test]
    fn reads_the_file_its_file_variable_names_trimmed() {
        let dir = tempfile::tempdir().expect("a temporary directory");

        for content in ["s3cret", "s3cret\n", "s3cret\r\n", "  s3cret\t\n\n"] {
            let path = file(dir.path(), "token", content);
            let value = read("TOKEN", &[("TOKEN_FILE", &path)])
                .expect("read")
                .expect("set");

            assert_eq!(value.text, "s3cret", "{content:?}");
            assert_eq!(value.file.as_deref(), Some(Path::new(&path)));
        }
    }

    #[test]
    fn reads_a_file_empty_once_trimmed_as_not_set() {
        let dir = tempfile::tempdir().expect("a temporary directory");

        for content in ["", "\n", " \r\n\t"] {
            let path = file(dir.path(), "token", content);

            assert_eq!(
                read("TOKEN", &[("TOKEN_FILE", &path)]),
                Ok(None),
                "{content:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn refuses_what_is_no_regular_file_without_waiting_on_it() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let fifo = dir.path().join("fifo");

        nix::unistd::mkfifo(&fifo, nix::sys::stat::Mode::S_IRWXU).expect("the FIFO is made");

        for path in [fifo, "/dev/zero".into(), dir.path().to_owned()] {
            let error = read("TOKEN", &[("TOKEN_FILE", &path.display().to_string())])
                .expect_err("no regular file");

            assert_eq!(
                error,
                VariableFileError::NotAFile {
                    variable: "TOKEN_FILE".to_owned(),
                    path: path.clone(),
                }
            );
            assert_eq!(
                error.to_string(),
                format!("TOKEN_FILE: {} is not a regular file", path.display())
            );
        }
    }

    #[test]
    fn refuses_a_file_larger_than_the_most_a_secret_holds() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let most = usize::try_from(Environment::FILE_MAX_LENGTH).expect("a length");
        let largest = file(dir.path(), "largest", &"a".repeat(most));
        let larger = file(dir.path(), "larger", &"a".repeat(most + 1));

        assert!(matches!(
            read("TOKEN", &[("TOKEN_FILE", &largest)]),
            Ok(Some(_))
        ));
        assert_eq!(
            read("TOKEN", &[("TOKEN_FILE", &larger)]),
            Err(VariableFileError::TooLarge {
                variable: "TOKEN_FILE".to_owned(),
                path: larger.clone().into(),
            })
        );
    }

    #[test]
    fn reads_neither_when_both_are_empty() {
        assert_eq!(read("TOKEN", &[]), Ok(None));
        assert_eq!(
            read("TOKEN", &[("TOKEN", ""), ("TOKEN_FILE", "")]),
            Ok(None)
        );
    }

    #[test]
    fn refuses_a_missing_file_naming_the_variable_and_the_path() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let path = dir.path().join("missing");
        let error = read("TOKEN", &[("TOKEN_FILE", &path.display().to_string())])
            .expect_err("the file is missing");

        assert!(
            matches!(&error, VariableFileError::Unreadable { variable, path: at, .. } if variable == "TOKEN_FILE" && *at == path),
            "{error:?}"
        );
        assert!(
            error
                .to_string()
                .starts_with(&format!("TOKEN_FILE: {} cannot be read: ", path.display())),
            "{error}"
        );
    }

    #[test]
    fn refuses_a_file_that_is_not_utf_8() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let path = dir.path().join("token");

        std::fs::write(&path, [0xff, 0xfe]).expect("the file is written");

        assert!(matches!(
            read("TOKEN", &[("TOKEN_FILE", &path.display().to_string())]),
            Err(VariableFileError::Unreadable { .. })
        ));
    }

    #[test]
    fn refuses_the_variable_and_its_file_both_set_without_their_values() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let path = file(dir.path(), "token", "from the file");
        let error = read(
            "TOKEN",
            &[("TOKEN", "from the variable"), ("TOKEN_FILE", &path)],
        )
        .expect_err("both are set");

        assert_eq!(
            error.to_string(),
            "TOKEN and TOKEN_FILE are both set: keep one"
        );
    }

    #[test]
    fn keeps_the_value_out_of_debug() {
        let value = VariableValue {
            text: "s3cret".to_owned(),
            file: Some("/run/secrets/token".into()),
        };

        assert_eq!(
            format!("{value:?}"),
            r#"VariableValue { file: Some("/run/secrets/token"), .. }"#
        );
    }

    #[test]
    fn takes_the_values_as_dotenv_does_and_skips_the_lines_it_does_not_read() {
        let environment = Environment::with_file(
            "BROKEN LINE\n\
             HANGAR_CORE_TEST_HASH=\"admin:$apr1$abc\"\n\
             HANGAR_CORE_TEST_PASSWORD=pa$word\n\
             HANGAR_CORE_TEST_QUOTED='single $HOME # kept'\n",
        );
        let value = |name: &str| environment.file_variables().get(name).map(String::as_str);

        assert_eq!(value("HANGAR_CORE_TEST_HASH"), Some("admin:$apr1$abc"));
        assert_eq!(value("HANGAR_CORE_TEST_PASSWORD"), Some("pa$word"));
        assert_eq!(
            value("HANGAR_CORE_TEST_QUOTED"),
            Some("single $HOME # kept")
        );
        assert_eq!(environment.file_variables().len(), 3);
    }

    #[test]
    fn leaves_what_the_environment_sets_to_the_environment() {
        let environment = Environment::with_file("PATH=/nowhere\n");

        assert!(environment.file_variables().is_empty());
    }

    #[test]
    fn reads_an_empty_variable_as_not_set() {
        let environment = Environment::with_file("HANGAR_CORE_TEST_EMPTY=\n");

        assert_eq!(environment.variable("HANGAR_CORE_TEST_EMPTY"), None);
    }
}
