use laravel::Application;
use laravel::foundation::ApplicationBuilder;

/// Create a fresh application for tests, reading `.env.testing` or `.env` with the overrides below.
pub fn create() -> Application {
    configure().create()
}

pub fn configure() -> ApplicationBuilder {
    crate::configure()
        // `cargo test` runs from the package root, so "." finds `.env` and `resources/views`...
        .for_testing(".")
        .with_envs([
            ("APP_ENV", "testing"),
            ("APP_DEBUG", "true"),
            ("CACHE_STORE", "memory"),
            ("OTEL_SDK_DISABLED", "true"),
            ("QUEUE_CONNECTION", "sync"),
            ("SESSION_DRIVER", "memory"),
        ])
        .with_env("DATABASE_URL", database_url())
        .refresh_database()
}

/// sqlx 0.9 panics turning a SQLite path with a drive letter or backslashes into a URL, which
/// `refresh_database` does on boot. A drive-less, forward-slash absolute path sidesteps it on
/// Windows (it resolves against the current drive, which `cargo test` keeps on the package's)...
fn database_url() -> String {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/storage/app/testing.sqlite").replace('\\', "/");
    let path = match path.split_once(':') {
        Some((drive, rest)) if drive.len() == 1 => rest.to_owned(),
        _ => path,
    };

    format!("sqlite://{path}?mode=rwc")
}
