#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;
use study_host::importer::ImportConfig;
use study_host::router::{dispatch, AppContext, HttpMethod, HttpResponse, MAX_BODY_BYTES};
use tauri::{
    http::{Request, Response},
    webview::NewWindowResponse,
    AppHandle, Manager, WebviewUrl, WebviewWindowBuilder,
};

// WebView2 routes this secure virtual origin to the in-process handler.
// No TCP port, shell commands, or filesystem permissions are exposed to JS.
const ORIGIN: &str = "https://mora.localhost";
const CSP: &str = "default-src 'self'; script-src 'self' blob:; style-src 'self' 'unsafe-inline'; worker-src 'self' blob:; media-src 'self' blob:; object-src 'none'; frame-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'";

fn serve(app: &AppHandle, req: Request<Vec<u8>>) -> HttpResponse {
    if req.headers().get("origin").is_some_and(|v| v != ORIGIN) {
        return HttpResponse::error(403, "Unexpected origin");
    }
    if req.body().len() > MAX_BODY_BYTES {
        return HttpResponse::error(413, "Request too large");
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
        if let Some(asset) = app.asset_resolver().get(path.into()) {
            let mime = match path.rsplit('.').next() {
                Some("js") => "text/javascript; charset=utf-8",
                Some("css") => "text/css; charset=utf-8",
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
            let data = app.path().app_local_data_dir()?;
            let worker = app.path().resource_dir()?.join("worker/mora-worker.exe");
            let clips = data.join("clips");
            std::fs::create_dir_all(&clips)?;
            std::env::set_var("MORA_MODEL_CACHE", data.join("models"));
            app.manage(AppContext::with_import_config(
                clips,
                PathBuf::new(),
                ImportConfig {
                    worker_cmd: Some(worker),
                    // First use can include a 141 MiB model download on a slow link.
                    import_timeout: std::time::Duration::from_secs(1800),
                    ..ImportConfig::default()
                },
            ));
            WebviewWindowBuilder::new(app, "main", WebviewUrl::External(ORIGIN.parse()?))
                .title("Mora")
                .inner_size(1280.0, 800.0)
                .min_inner_size(800.0, 540.0)
                .use_https_scheme(true)
                .on_navigation(|url| url.origin().ascii_serialization() == ORIGIN)
                .on_new_window(|_, _| NewWindowResponse::Deny)
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("failed to start Mora");
}
