fn main() {
    println!("cargo:rerun-if-changed=worker-package/manifest.json");
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    println!("cargo:rerun-if-env-changed=MORA_BUNDLE_WORKER");
    let full = std::env::var("MORA_BUNDLE_WORKER").as_deref() == Ok("1");
    let manifest = if full || cfg!(debug_assertions) && !std::path::Path::new("worker-package/manifest.json").exists() {
        String::new()
    } else {
        std::fs::read_to_string("worker-package/manifest.json")
            .expect("Run python packaging/worker/package.py before building the installer")
    };
    std::fs::write(out.join("worker.json"), manifest).unwrap();
    tauri_build::build()
}
