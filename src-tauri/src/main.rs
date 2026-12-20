#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;
use study_host::importer::ImportConfig;
use study_host::router::{dispatch, AppContext, HttpMethod, HttpResponse, MAX_BODY_BYTES};
use tauri::{
    http::{Request, Response},
    webview::{NewWindowResponse, PageLoadEvent},
    AppHandle, Manager, WebviewUrl, WebviewWindowBuilder,
};

#[cfg(any(windows, test))]
mod cambridge;

#[cfg(windows)]
fn open_cambridge(url: &str) {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};

    if !cambridge::is_entry(url) {
        return;
    }
    let target: Vec<u16> = url.encode_utf16().chain([0]).collect();
    // Pass the validated HTTPS URL directly to the registered handler, without arguments.
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            windows_sys::w!("open"),
            target.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    } as isize;
    if result <= 32 {
        eprintln!("Windows failed to open Cambridge Dictionary (code {result})");
    }
}

// WebView2 routes this secure virtual origin to the in-process handler.
// No TCP port, shell commands, or filesystem permissions are exposed to JS.
const ORIGIN: &str = "https://mora.localhost";
const CSP: &str = "default-src 'self'; img-src 'self' data:; script-src 'self' blob:; style-src 'self' 'unsafe-inline'; worker-src 'self' blob:; media-src 'self' blob:; object-src 'none'; frame-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'";

fn serve(app: &AppHandle, req: Request<Vec<u8>>) -> HttpResponse {
    if req.headers().get("origin").is_some_and(|v| v != ORIGIN) {
        return HttpResponse::error(403, "Unexpected origin");
    }
    if req.body().len() > MAX_BODY_BYTES {
        return HttpResponse::error(413, "Request too large");
    }
    // Wry maps https://mora.localhost/... back to mora://localhost/...
    if req.uri().host() != Some("localhost") || req.uri().port().is_some() {
        return HttpResponse::error(403, "Unexpected host");
    }
    let path = req.uri().path();
    if path.starts_with("/api/") {
        let url = req
            .uri()
            .path_and_query()
            .map_or(path, |value| value.as_str());
        let rate = req
            .headers()
            .get("x-sample-rate")
            .and_then(|v| v.to_str().ok());
        return dispatch(
            &app.state::<AppContext>(),
            &HttpMethod::parse(req.method().as_str()),
            url,
            req.body(),
            rate,
        );
    }

    if req.method() == "GET" {
        let key = if path == "/" { "/index.html" } else { path };
        let resolver = app.asset_resolver();
        if !resolver.iter().any(|(name, _)| name == key) {
            return HttpResponse::error(404, "Asset not found");
        }
        if let Some(asset) = resolver.get(key.into()) {
            let mime = match path.rsplit('.').next() {
                Some("js") => "text/javascript; charset=utf-8",
                Some("css") => "text/css; charset=utf-8",
                Some("json" | "txt") => {
                    let Some(mime) = study_host::router::dictionary_asset_type(&path[1..]) else {
                        return HttpResponse::error(404, "Asset not found");
                    };
                    mime
                }
                Some("woff2") => "font/woff2",
                Some("png") => "image/png",
                Some("svg") => "image/svg+xml",
                _ if path == "/" || path == "/index.html" => "text/html; charset=utf-8",
                _ => return HttpResponse::error(404, "Asset not found"),
            };
            return HttpResponse {
                status: 200,
                content_type: mime,
                body: asset.bytes().to_vec(),
            };
        }
    }
    HttpResponse::error(404, "Asset not found")
}

fn main() {
    tauri::Builder::default()
        .register_asynchronous_uri_scheme_protocol("mora", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            tauri::async_runtime::spawn_blocking(move || {
                let result = serve(&app, request);
                let response = Response::builder()
                    .status(result.status)
                    .header("Content-Type", result.content_type)
                    .header("Content-Security-Policy", CSP)
                    .header("X-Content-Type-Options", "nosniff")
                    .header("Cache-Control", "no-store")
                    .body(result.body)
                    .expect("valid local HTTP response");
                responder.respond(response);
            });
        })
        .setup(|app| {
            let data = match std::env::var_os("MORA_DATA_DIR").map(PathBuf::from) {
                Some(dir) if dir.is_absolute() => dir,
                Some(_) => return Err("MORA_DATA_DIR must be an absolute directory".into()),
                None => app.path().app_local_data_dir()?,
            };
            let worker = app
                .path()
                .resource_dir()?
                .join("worker")
                .join("mora-worker.exe");
            let clips = data.join("clips");
            std::fs::create_dir_all(&clips)?;
            let lock = std::fs::File::options()
                .create(true)
                .write(true)
                .truncate(false)
                .open(data.join(".mora.lock"))?;
            if lock.try_lock().is_err() {
                return Err(
                    "Mora could not lock this library. Close any other Mora window.".into(),
                );
            }
            app.manage(lock);
            let desktop_scratch = study_host::scratch::prepare(&data);
            app.manage(AppContext::with_import_config(
                clips,
                PathBuf::new(),
                ImportConfig {
                    worker_cmd: Some(worker),
                    desktop_data: Some(data),
                    desktop_scratch,
                    ..ImportConfig::default()
                },
            ));
            WebviewWindowBuilder::new(app, "main", WebviewUrl::External(ORIGIN.parse()?))
                .title("Mora")
                .inner_size(1280.0, 800.0)
                .min_inner_size(800.0, 540.0)
                // Keep WebView2's blank startup surface hidden until the theme is applied.
                .visible(false)
                .on_page_load(|window, payload| {
                    if matches!(payload.event(), PageLoadEvent::Finished) {
                        let _ = window.show();
                    }
                })
                .use_https_scheme(true)
                .on_navigation(|url| url.origin().ascii_serialization() == ORIGIN)
                .on_new_window(|_url, _| {
                    #[cfg(windows)]
                    open_cambridge(_url.as_str());
                    NewWindowResponse::Deny
                })
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("failed to start Mora");
}
