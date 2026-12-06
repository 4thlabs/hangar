//! `hangar-server`: Hangar's server. It reads its settings from the environment, stops at once when one is missing or
//! bad, and serves its API and its page where `HOST` and `PORT` say until Ctrl-C or `SIGTERM`.

use std::error::Error;
use std::io::{IsTerminal as _, Write};
use std::process::ExitCode;

use hangar_core::{Docker, Environment};
use hangar_server::{App, Settings};
use quoll::log::Scrubbed;
use tracing::Subscriber;
use tracing_subscriber::util::SubscriberInitExt as _;

fn main() -> ExitCode {
    // Colours on a terminal alone: `docker logs` would show their escape codes.
    logs(std::io::stdout, std::io::stdout().is_terminal()).init();
    log_panics();

    let environment = match Environment::load() {
        Ok(environment) => environment,
        Err(error) => {
            tracing::error!("could not read .env: {error}");
            return ExitCode::FAILURE;
        }
    };
    let settings = match Settings::from_environment(&environment) {
        Ok(settings) => settings,
        Err(error) => {
            tracing::error!("{error}");

            for setting in error.errors() {
                tracing::error!("{}", with_sources(setting));
            }

            return ExitCode::FAILURE;
        }
    };
    let docker = match Docker::connect() {
        Ok(docker) => docker,
        Err(error) => {
            tracing::error!("{}", with_sources(&error));
            return ExitCode::FAILURE;
        }
    };
    let tokio = match tokio::runtime::Runtime::new() {
        Ok(tokio) => tokio,
        Err(error) => {
            tracing::error!("could not start: {error}");
            return ExitCode::FAILURE;
        }
    };

    tokio.block_on(serve(&settings, docker))
}

/// Serves until told to stop, then saves what the server has not saved yet.
async fn serve(settings: &Settings, docker: Docker) -> ExitCode {
    let address = settings.address;

    match &settings.page {
        Some(page) => tracing::info!(
            "serving the page of {} and the API on {address}",
            page.display()
        ),
        None => tracing::info!(
            "serving the API on {address}, without a page: HANGAR_PAGE_DIR is not set"
        ),
    }

    let app = App::new(settings, docker).await;
    let router = match hangar_server::router(app.clone()) {
        Ok(router) => router,
        Err(error) => {
            tracing::error!("could not serve the MCP tools: {error}");
            return ExitCode::FAILURE;
        }
    };

    app.start().await;
    app.start_jobs().await;

    let served = hangar_server::server(settings).serve(address, router).await;

    app.stop().await;

    match served {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!("could not serve on {address}: {error}");
            ExitCode::FAILURE
        }
    }
}

/// `error` and its causes, each after a `: `.
fn with_sources(error: &dyn Error) -> String {
    let mut message = error.to_string();
    let mut source = error.source();

    while let Some(cause) = source {
        message.push_str(": ");
        message.push_str(&cause.to_string());
        source = cause.source();
    }

    message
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
