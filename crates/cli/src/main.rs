//! `hangar`: Hangar from a shell, on `hangar-core`. It installs the store and brings its apps up and down, with the
//! commands and the targets of 1.x's Node CLI, so that the same invocations still work. It also hashes the password of
//! a user of `hangar.yml`, for the server, and prints a token an agent signs in with.

mod cli;
mod environment;
mod failure;
mod hangar;
mod interrupts;
mod request;
mod target;
mod terminal;
mod user;

use std::io::{IsTerminal, Write};
use std::process::ExitCode;

use clap::Parser;
use hangar_core::{CancellationToken, Runtime};
use quoll::log::Scrubbed;
use tracing::Subscriber;
use tracing_subscriber::util::SubscriberInitExt as _;

use cli::Cli;
use environment::Variables;
use failure::Failure;
use hangar::Hangar;
use interrupts::Interrupts;
use terminal::Terminal;

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => return Cli::refuse(&error),
    };

    logs(std::io::stderr, std::io::stderr().is_terminal()).init();
    log_panics();

    let variables = match Variables::load() {
        Ok(variables) => variables,
        Err(failure) => return failure.report(),
    };

    let tokio = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(tokio) => tokio,
        Err(error) => return Failure::Startup(error).report(),
    };

    let exit = tokio.block_on(async {
        // The second Ctrl-C cancels it, which stops the children still running.
        let cancellation = CancellationToken::new();
        let runtime = Runtime::with_cancellation(cancellation.clone())
            .envs(variables.file_variables().clone());
        let terminal = Terminal::default();
        let hangar = Hangar::new(runtime.clone(), variables, terminal.clone());

        Interrupts::new(runtime, cancellation, terminal)
            .run(cli.run(&hangar))
            .await
    });

    // Without waiting for a write to a stdout that no one reads: the third Ctrl-C exits at once. The children still
    // running are killed as their tasks are dropped.
    tokio.shutdown_background();

    exit
}

/// The logs, written to what `out` makes, each line with its secrets masked: a URL's credentials, a sensitive value, a
/// `Bearer` token. In colours when `ansi`.
fn logs<W: Write + 'static>(
    out: impl Fn() -> W + Send + Sync + 'static,
    ansi: bool,
) -> impl Subscriber + Send + Sync {
    tracing_subscriber::fmt()
        .with_writer(move || Scrubbed::new(out()))
        .with_ansi(ansi)
        .with_target(false)
        .finish()
}

/// Sends each panic to the logs, which mask its secrets, rather than to stderr as it is.
fn log_panics() {
    std::panic::set_hook(Box::new(|panic| {
        tracing::error!(panic = %panic, "a thread panicked");
    }));
}

#[cfg(test)]
mod tests {
    use std::io::{self, Write};
    use std::sync::{Arc, Mutex};

    /// What the logs wrote, shared by its clones.
    #[derive(Clone, Default)]
    struct Written(Arc<Mutex<Vec<u8>>>);

    impl Written {
        fn text(&self) -> String {
            let bytes = self.0.lock().expect("no write panicked").clone();

            String::from_utf8(bytes).expect("the logs write UTF-8")
        }
    }

    impl Write for Written {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().expect("no write panicked").write(bytes)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn the_logs_mask_the_credentials_of_a_url() {
        let written = Written::default();
        let out = written.clone();

        tracing::subscriber::with_default(super::logs(move || out.clone(), false), || {
            tracing::warn!("could not read https://ana:secret@forgejo.example/api");
        });

        let text = written.text();

        assert!(
            text.contains("could not read https://REDACTED:REDACTED@forgejo.example/api"),
            "{text}"
        );
        assert!(!text.contains("secret"), "{text}");
    }

    #[test]
    fn a_panic_is_logged_with_the_credentials_of_a_url_masked() {
        let written = Written::default();
        let out = written.clone();
        let hook = std::panic::take_hook();

        super::log_panics();

        let panicked = std::panic::catch_unwind(|| {
            tracing::subscriber::with_default(super::logs(move || out.clone(), false), || {
                panic!("could not read https://ana:secret@forgejo.example/api");
            });
        });

        std::panic::set_hook(hook);

        let text = written.text();

        assert!(panicked.is_err());
        assert!(text.contains("a thread panicked"), "{text}");
        assert!(
            text.contains("could not read https://REDACTED:REDACTED@forgejo.example/api"),
            "{text}"
        );
        assert!(!text.contains("secret"), "{text}");
    }
}
