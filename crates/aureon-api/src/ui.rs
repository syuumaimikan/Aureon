//! Serving the built web workspace from inside the binary.
//!
//! With the `embed-ui` feature the compiled React bundle is baked into the
//! executable, so a release is one file that serves both the API and the UI —
//! no web server, no `npm`, no second process.
//!
//! The feature is off by default because it requires `apps/web/dist` to exist
//! at compile time. During development the Vite dev server owns the UI and
//! this module is a no-op.

use axum::Router;

#[cfg(feature = "embed-ui")]
mod embedded {
    use axum::{
        body::Body,
        http::{header, StatusCode, Uri},
        response::{IntoResponse, Response},
        Router,
    };
    use rust_embed::RustEmbed;

    #[derive(RustEmbed)]
    // Relative to this crate's manifest directory, which is where rust-embed
    // resolves from.
    #[folder = "../../apps/web/dist"]
    struct WebAssets;

    /// Serve an embedded file, or fall back to `index.html`.
    ///
    /// The fallback is what makes client-side routing work: a deep link the
    /// server has never heard of must still load the app, which then reads the
    /// path itself.
    ///
    /// Two paths are exempt. Anything under `/api/` 404s, so an unmatched API
    /// route reports a missing endpoint instead of returning HTML a client
    /// would try to parse as JSON. Anything under `/assets/` 404s too — a
    /// missing bundle should fail loudly rather than serve HTML the browser
    /// will try to execute as JavaScript.
    fn serve(path: &str) -> Response {
        let trimmed = path.trim_start_matches('/');
        let candidate = if trimmed.is_empty() {
            "index.html"
        } else {
            trimmed
        };

        if let Some(file) = WebAssets::get(candidate) {
            let mime = mime_guess::from_path(candidate).first_or_octet_stream();
            return (
                [(header::CONTENT_TYPE, mime.as_ref())],
                Body::from(file.data.into_owned()),
            )
                .into_response();
        }

        if candidate.starts_with("api/") || candidate.starts_with("ws/") {
            return (StatusCode::NOT_FOUND, "no such endpoint").into_response();
        }
        if candidate.starts_with("assets/") {
            return (StatusCode::NOT_FOUND, "asset not found").into_response();
        }

        match WebAssets::get("index.html") {
            Some(index) => (
                [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
                Body::from(index.data.into_owned()),
            )
                .into_response(),
            None => (
                StatusCode::NOT_FOUND,
                "the web UI was not bundled into this build",
            )
                .into_response(),
        }
    }

    pub fn attach(router: Router) -> Router {
        // A fallback only sees requests no route claimed, so the API keeps
        // precedence without any ordering subtlety.
        router.fallback(|uri: Uri| async move { serve(uri.path()) })
    }
}

/// Attach the embedded UI routes, when this build has them.
#[cfg(feature = "embed-ui")]
pub fn attach(router: Router) -> Router {
    embedded::attach(router)
}

/// Without the feature the router is returned untouched, so `cargo run`
/// during development is unaffected.
#[cfg(not(feature = "embed-ui"))]
pub fn attach(router: Router) -> Router {
    router
}

/// Whether this build carries the web UI. Reported by `/api/v1/meta` so a
/// client can tell whether it is talking to a bundled release or a bare API.
pub const fn is_embedded() -> bool {
    cfg!(feature = "embed-ui")
}
