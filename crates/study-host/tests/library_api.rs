use std::fs;
use std::path::PathBuf;
use std::time::Duration;
use study_host::importer::{
    ImportConfig, DEFAULT_IMPORT_TIMEOUT_SECS, DEFAULT_PROBE_TIMEOUT_SECS, DEFAULT_WORKER_SCRIPT,
};
use study_host::router::{dispatch, AppContext, HttpMethod};

#[test]
fn library_exposes_router_and_importer_api_with_unchanged_defaults() {
    let base = std::env::temp_dir().join(format!(
        "study-host-lib-api-test-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&base);
    let data_dir = base.join("data/clips");
    let ui_dir = base.join("ui");
    fs::create_dir_all(&data_dir).unwrap();
    fs::create_dir_all(&ui_dir).unwrap();
    fs::write(ui_dir.join("index.html"), "<!doctype html><h1>OK</h1>").unwrap();

    let cfg = ImportConfig::default();
    assert_eq!(cfg.worker_script, PathBuf::from(DEFAULT_WORKER_SCRIPT));
    assert_eq!(cfg.worker_cmd, None);
    assert_eq!(
        cfg.probe_timeout,
        Duration::from_secs(DEFAULT_PROBE_TIMEOUT_SECS)
    );
    assert_eq!(
        cfg.import_timeout,
        Duration::from_secs(DEFAULT_IMPORT_TIMEOUT_SECS)
    );

    let ctx = AppContext::with_import_config(data_dir.clone(), ui_dir.clone(), cfg);
    let health = dispatch(&ctx, &HttpMethod::Get, "/api/health", &[], None);
    assert_eq!(health.status, 200);

    let index = dispatch(&ctx, &HttpMethod::Get, "/", &[], None);
    assert_eq!(index.status, 200);
    assert_eq!(index.content_type, "text/html; charset=utf-8");

    let ctx_default = AppContext::new(data_dir, ui_dir);
    let health_default = dispatch(&ctx_default, &HttpMethod::Get, "/api/health", &[], None);
    assert_eq!(health_default.status, 200);

    let _ = fs::remove_dir_all(&base);
}
