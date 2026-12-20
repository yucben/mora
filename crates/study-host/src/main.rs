//! Thin local HTTP host binary serving `study-core` JSON/WAV APIs and static UI assets.

mod config;

use crate::config::{parse_cli_args, CliOutcome};
use study_host::importer::ImportConfig;
use study_host::router::{dispatch, parse_route, Route, AppContext, HttpMethod, HttpResponse, MAX_BODY_BYTES};
use http_body_util::{BodyExt, Full, LengthLimitError, Limited};
use hyper::{body::{Bytes, Incoming}, server::conn::http1, service::service_fn, Request, Response};
use hyper_util::rt::{TokioIo, TokioTimer};
use std::convert::Infallible;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Semaphore;

const WORKER_THREADS: usize = 4;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cfg = match parse_cli_args(&args) {
        Ok(CliOutcome::Help(msg)) => {
            println!("{msg}");
            return ExitCode::SUCCESS;
        }
        Ok(CliOutcome::Run(cfg)) => cfg,
        Err(err) => {
            eprintln!("error: {err}\n{}", config::usage_text());
            return ExitCode::FAILURE;
        }
    };

    #[cfg(unix)]
    if let Err(err) = study_host::importer::install_signal_handlers() {
        eprintln!("error: failed to install shutdown signal handlers: {err}");
        return ExitCode::FAILURE;
    }

    let bind_addr = format!("{}:{}", cfg.host, cfg.port);
    let import_cfg = ImportConfig::from_worker_settings(
        cfg.worker_script.clone(),
        cfg.worker_cmd.clone(),
    );
    let ctx = Arc::new(AppContext::with_import_config(
        cfg.data_dir.clone(),
        cfg.ui_dir.clone(),
        import_cfg,
    ));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(WORKER_THREADS)
        .build()
        .expect("HTTP runtime");
    match runtime.block_on(serve(&bind_addr, ctx)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("failed to serve {bind_addr}: {err}");
            ExitCode::FAILURE
        }
    }
}

// Idle keep-alive connections must not occupy the threads handling requests.
async fn serve(addr: &str, ctx: Arc<AppContext>) -> std::io::Result<()> {
    let listener = tokio::net::TcpListener::bind(addr).await?;
    eprintln!("study-host listening on http://{addr} (data={}, ui={})",
        ctx.store.clips_root().display(), ctx.ui_dir.display());
    accept(listener, ctx).await
}

async fn accept(listener: tokio::net::TcpListener, ctx: Arc<AppContext>) -> std::io::Result<()> {
    let bind = listener.local_addr()?;
    let slots = Arc::new(Semaphore::new(WORKER_THREADS));
    loop {
        let (socket, peer) = match listener.accept().await {
            Ok(pair) => pair,
            Err(err) => {
                // A transient failure (including resource exhaustion) must
                // not take down a running worker or spin the accept loop.
                eprintln!("accept failed: {err}");
                tokio::time::sleep(Duration::from_millis(250)).await;
                continue;
            }
        };
        let app = Arc::clone(&ctx);
        let slots = Arc::clone(&slots);
        tokio::spawn(async move {
            let mut socket = tokio_io_timeout::TimeoutStream::new(socket);
            socket.set_write_timeout(Some(Duration::from_secs(30)));
            let service = service_fn(move |req| handle(app.clone(), slots.clone(), req, bind, peer));
            let _ = http1::Builder::new()
                .half_close(true)
                .timer(TokioTimer::new())
                .header_read_timeout(Duration::from_secs(30))
                .serve_connection(TokioIo::new(Box::pin(socket)), service)
                .await;
        });
    }
}

// Keep the request slot until Hyper finishes sending the bytes, even
// when a client reads more slowly than we can generate WAV responses.
struct ResponseBytes {
    data: Vec<u8>,
    _slot: Arc<tokio::sync::OwnedSemaphorePermit>,
}

impl AsRef<[u8]> for ResponseBytes {
    fn as_ref(&self) -> &[u8] { &self.data }
}

async fn handle(
    ctx: Arc<AppContext>,
    slots: Arc<Semaphore>,
    req: Request<Incoming>,
    bind: std::net::SocketAddr,
    peer: std::net::SocketAddr,
) -> Result<Response<Full<Bytes>>, Infallible> {
    let permit = Arc::new(slots.acquire_owned().await.expect("open request semaphore"));
    let running = permit.clone();
    let (parts, body) = req.into_parts();
    let body = Limited::new(body, MAX_BODY_BYTES);
    let resp = match tokio::time::timeout(Duration::from_secs(30), body.collect()).await {
        Err(_) => HttpResponse::error(408, "request body timeout"),
        Ok(Err(e)) if e.is::<LengthLimitError>() =>
            HttpResponse::error(413, "request body exceeds 16 MiB limit"),
        Ok(Err(_)) => HttpResponse::error(400, "failed to read request body"),
        Ok(Ok(body)) => tokio::task::spawn_blocking(move || {
            let _permit = running;
            let method = HttpMethod::parse(parts.method.as_str());
            let url = parts.uri.path_and_query().map_or("/", |value| value.as_str());
            let rate = parts.headers.get("x-sample-rate").and_then(|v| v.to_str().ok());
            if !trusted_coach_client(bind, peer, &parts.headers) {
                match parse_route(&method, url) {
                    Ok(Route::CoachSettings | Route::Ask { .. }) =>
                        return HttpResponse::error(403, "Coach requires a local connection"),
                    Ok(Route::SegmentCoach { .. }) if method != HttpMethod::Get =>
                        return HttpResponse::error(403, "Coach requires a local connection"),
                    _ => {}
                }
            }
            dispatch(&ctx, &method, url, &body.to_bytes(), rate)
        }).await.unwrap_or_else(|_| HttpResponse::error(500, "request failed")),
    };
    Ok(Response::builder()
        .status(resp.status)
        .header("Content-Type", resp.content_type)
        .header("Cache-Control", "no-store")
        .body(Full::new(Bytes::from_owner(ResponseBytes { data: resp.body, _slot: permit })))
        .expect("valid local response"))
}

// Do not accept cross-site form posts, DNS rebinding hosts or a public bind.
// The desktop scheme checks its own private virtual origin in src-tauri.
fn trusted_coach_client(
    bind: std::net::SocketAddr,
    peer: std::net::SocketAddr,
    headers: &hyper::HeaderMap,
) -> bool {
    let Some(host) = headers.get("host").and_then(|h| h.to_str().ok()) else { return false };
    bind.ip().is_loopback() && peer.ip().is_loopback()
        && (host == bind.to_string() || host == format!("localhost:{}", bind.port()))
        && headers.get("origin").is_none_or(|v| v == format!("http://{host}").as_str())
        && headers.get("sec-fetch-site").is_none_or(|v| v == "same-origin" || v == "none")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};

    #[test]
    fn coach_only_accepts_local_same_origin_clients() {
        let local = "127.0.0.1:4173".parse().unwrap();
        let public = "0.0.0.0:4173".parse().unwrap();
        let remote = "192.0.2.4:5381".parse().unwrap();
        let mut headers = hyper::HeaderMap::new();
        headers.insert("host", "127.0.0.1:4173".parse().unwrap());
        assert!(trusted_coach_client(local, local, &headers));
        assert!(!trusted_coach_client(public, local, &headers));
        assert!(!trusted_coach_client(local, remote, &headers));
        headers.insert("origin", "http://127.0.0.1:1234".parse().unwrap());
        assert!(!trusted_coach_client(local, local, &headers));
        headers.remove("origin");
        headers.insert("host", "example.org:4173".parse().unwrap());
        assert!(!trusted_coach_client(local, local, &headers));
    }

    #[test]
    fn parallel_requests_finish_while_other_connections_stay_idle() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async move {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            let ctx = Arc::new(AppContext::new("unused/clips".into(), "unused/ui".into()));
            let server = tokio::spawn(accept(listener, ctx));
            tokio::task::spawn_blocking(move || {
                // Browsers can open spare connections before fetching modules.
                let _idle: Vec<_> = (0..8).map(|_| TcpStream::connect(addr).unwrap()).collect();
                let mut pending = Vec::new();
                for _ in 0..12 {
                    let mut tcp = TcpStream::connect(addr).unwrap();
                    tcp.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                    tcp.write_all(b"GET /api/health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").unwrap();
                    tcp.shutdown(std::net::Shutdown::Write).unwrap();
                    pending.push(tcp);
                }
                for mut tcp in pending {
                    let mut response = String::new();
                    tcp.read_to_string(&mut response).unwrap();
                    assert!(response.starts_with("HTTP/1.1 200"));
                    assert!(response.to_lowercase().contains("cache-control: no-store"));
                }
            }).await.unwrap();
            server.abort();
        });
    }
}
