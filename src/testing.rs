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

fn database_url() -> String {
    concat!(
        "sqlite://",
        env!("CARGO_MANIFEST_DIR"),
        "/storage/app/testing.sqlite?mode=rwc"
    )
    .to_owned()
}
