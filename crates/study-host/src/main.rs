//! Thin local HTTP host binary serving `study-core` JSON/WAV APIs and static UI assets.

mod config;

use crate::config::{parse_cli_args, CliOutcome};
use study_host::importer::ImportConfig;
use study_host::router::{dispatch, AppContext, HttpMethod, HttpResponse, MAX_BODY_BYTES};
use std::io::Read;
use std::process::ExitCode;
use std::sync::Arc;
use std::thread;
use tiny_http::{Header, Request, Response, Server, StatusCode};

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
    let server = match Server::http(&bind_addr) {
        Ok(s) => Arc::new(s),
        Err(err) => {
            eprintln!("failed to bind {bind_addr}: {err}");
            return ExitCode::FAILURE;
        }
    };

    let import_cfg = ImportConfig::from_worker_settings(
        cfg.worker_script.clone(),
        cfg.worker_cmd.clone(),
    );
    let ctx = Arc::new(AppContext::with_import_config(
        cfg.data_dir.clone(),
        cfg.ui_dir.clone(),
        import_cfg,
    ));
    eprintln!(
        "study-host listening on http://{bind_addr} (data={}, ui={})",
        cfg.data_dir.display(),
        cfg.ui_dir.display()
    );

    let mut handles = Vec::with_capacity(WORKER_THREADS);
    for _ in 0..WORKER_THREADS {
        let srv = Arc::clone(&server);
        let app = Arc::clone(&ctx);
        handles.push(thread::spawn(move || {
            for request in srv.incoming_requests() {
                handle_tiny_http_request(&app, request);
            }
        }));
    }

    for h in handles {
        let _ = h.join();
    }
    ExitCode::SUCCESS
}

fn handle_tiny_http_request(ctx: &AppContext, mut req: Request) {
    let method = HttpMethod::parse(req.method().as_str());
    let url = req.url().to_string();
    let x_sample_rate = req
        .headers()
        .iter()
        .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case("x-sample-rate"))
        .map(|h| h.value.as_str().to_string());

    let mut body = Vec::new();
    let read_result = req
        .as_reader()
        .take((MAX_BODY_BYTES + 1) as u64)
        .read_to_end(&mut body);

    let resp = match read_result {
        Err(e) => HttpResponse::error(400, format!("failed to read request body: {e}")),
        Ok(_) if body.len() > MAX_BODY_BYTES => {
            HttpResponse::error(413, "request body exceeds 16 MiB limit")
        }
        Ok(_) => dispatch(ctx, &method, &url, &body, x_sample_rate.as_deref()),
    };

    let mut tiny_resp = Response::from_data(resp.body).with_status_code(StatusCode(resp.status));
    if let Ok(ct) = Header::from_bytes("Content-Type", resp.content_type) {
        tiny_resp = tiny_resp.with_header(ct);
    }
    if let Ok(cc) = Header::from_bytes("Cache-Control", "no-store") {
        tiny_resp = tiny_resp.with_header(cc);
    }
    let _ = req.respond(tiny_resp);
}
