//! The Aureon native app, shared by desktop and Android.
//!
//! One entry point serves both targets because the difference between them is
//! not the UI — it is where the backend lives:
//!
//! * **Desktop** embeds the whole Aureon server in-process on an ephemeral
//!   port. The app is self-contained: no second process, no configuration, and
//!   nothing left running when the window closes.
//! * **Android** talks to a server the user runs elsewhere. Bundling the model
//!   runtime and a Postgres driver into a phone app would be a large binary
//!   doing work a phone should not be doing, so the mobile build asks for an
//!   address instead and remembers it.
//!
//! The frontend does not branch on any of this. It calls one command,
//! [`api_base_url`], and uses whatever comes back.

use std::sync::{Arc, Mutex};

use tauri::Manager;

/// Where the frontend should send its requests.
#[derive(Default)]
struct Endpoint {
    /// Resolved base URL, once the server is up.
    url: Mutex<Option<String>>,
}

/// Kept alive for the process lifetime so the embedded server is not dropped —
/// dropping the handle aborts it.
#[cfg(desktop)]
struct EmbeddedServer {
    #[allow(dead_code)]
    handle: aureon_api::ServerHandle,
}

/// The API base URL the frontend should use.
///
/// On desktop this is the embedded server's real, ephemeral port. On mobile it
/// is whatever address the user configured, or empty when they have not set one
/// yet — the frontend then shows its server-address screen.
#[tauri::command]
fn api_base_url(endpoint: tauri::State<'_, Arc<Endpoint>>) -> String {
    endpoint
        .url
        .lock()
        .ok()
        .and_then(|value| value.clone())
        .unwrap_or_default()
}

/// Whether this build carries its own backend.
///
/// The frontend uses it to decide whether to offer a server-address setting at
/// all: on desktop there is nothing to configure.
#[tauri::command]
fn has_embedded_server() -> bool {
    cfg!(desktop)
}

/// Record a server address chosen by the user, on builds that need one.
#[tauri::command]
fn set_api_base_url(endpoint: tauri::State<'_, Arc<Endpoint>>, url: String) -> Result<(), String> {
    let trimmed = url.trim().trim_end_matches('/').to_string();
    if trimmed.is_empty() {
        return Err("server address must not be empty".to_string());
    }

    let normalized = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed
    } else {
        format!("http://{trimmed}")
    };

    *endpoint
        .url
        .lock()
        .map_err(|_| "endpoint lock poisoned".to_string())? = Some(normalized);
    Ok(())
}

/// Start the app.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let endpoint = Arc::new(Endpoint::default());

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(endpoint.clone())
        .invoke_handler(tauri::generate_handler![
            api_base_url,
            has_embedded_server,
            set_api_base_url
        ])
        .setup(move |app| {
            let _ = app;
            #[cfg(desktop)]
            start_embedded_server(app, endpoint.clone())?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("the Aureon app should start");
}

/// Bring up the embedded server and record the port it landed on.
///
/// Binding port 0 rather than a fixed one means launching the app twice, or
/// launching it while a standalone server is already running, does not fail.
#[cfg(desktop)]
fn start_embedded_server(
    app: &tauri::App,
    endpoint: Arc<Endpoint>,
) -> Result<(), Box<dyn std::error::Error>> {
    use std::time::Duration;

    let mut config = aureon_api::ServerConfig::from_env();
    // Persistence stays off unless the user set ENABLE_DB_PERSISTENCE
    // themselves: the desktop app ships no database, and refusing to open a
    // chart because Postgres is unreachable would be a poor trade. Accounts
    // are therefore in-memory here by default.
    //
    // Loopback only: this server exists for this window, and should not be
    // reachable from the rest of the network.
    config.host = "127.0.0.1".to_string();
    config.port = 0;

    // Bring the runtime up on a dedicated thread so a slow first request --
    // the market provider is a network call -- cannot block the UI thread.
    let (sender, receiver) = std::sync::mpsc::channel();
    let handle = app.handle().clone();

    std::thread::spawn(move || {
        let runtime = match tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
        {
            Ok(runtime) => runtime,
            Err(error) => {
                let _ = sender.send(Err(error.to_string()));
                return;
            }
        };

        runtime.block_on(async move {
            match aureon_api::ServerHandle::spawn(config).await {
                Ok(server) => {
                    let base_url = server.base_url();
                    let ready = server.wait_until_ready(Duration::from_secs(20)).await;
                    if !ready {
                        tracing::warn!("embedded server did not report ready in time");
                    }
                    let _ = sender.send(Ok(base_url));

                    // Hold the handle for the process lifetime. Dropping it
                    // aborts the server, so this task must not return.
                    handle.manage(EmbeddedServer { handle: server });
                    std::future::pending::<()>().await;
                }
                Err(error) => {
                    let _ = sender.send(Err(error.to_string()));
                }
            }
        });
    });

    // Wait for the bind so the webview never loads against an unknown port.
    match receiver.recv_timeout(std::time::Duration::from_secs(30)) {
        Ok(Ok(base_url)) => {
            tracing::info!(%base_url, "embedded Aureon server ready");
            if let Ok(mut slot) = endpoint.url.lock() {
                *slot = Some(base_url);
            }
            Ok(())
        }
        Ok(Err(error)) => Err(format!("embedded server failed to start: {error}").into()),
        Err(_) => Err("embedded server did not start within 30 seconds".into()),
    }
}
