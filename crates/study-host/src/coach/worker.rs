//! A single, bounded system curl process per request. Its only input is a
//! private pipe. No config files, proxy, redirects, shell or PATH lookup.
use super::Settings;
use crate::importer::WorkerProcess;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::process::{Command, Stdio};

const MAX: u64 = 512 * 1024;

pub fn valid_endpoint(url: &str) -> bool {
    let Ok(uri) = url.parse::<hyper::Uri>() else {
        return false;
    };
    let Some(host) = uri.host() else { return false };
    !host.is_empty()
        && url.len() <= 2048
        && url
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"/:._-[]~".contains(&c))
        && (url.starts_with("https://")
            || (url.starts_with("http://") && matches!(host, "127.0.0.1" | "[::1]" | "localhost")))
}

#[cfg(windows)]
fn curl() -> Result<Command, ()> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
    let mut buffer = [0u16; 1024];
    // SAFETY: writable UTF-16 buffer and its capacity in code units.
    let n = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if n == 0 || n >= buffer.len() {
        return Err(());
    }
    let dir = PathBuf::from(OsString::from_wide(&buffer[..n]));
    Ok(Command::new(dir.join("curl.exe")))
}

#[cfg(not(windows))]
fn curl() -> Result<Command, ()> {
    Ok(Command::new("/usr/bin/curl"))
}

pub fn chat(config: &Settings, instruction: &str, context: Value) -> Result<String, ()> {
    let payload = json!({
        "model":config.model,
        "messages":[
            {"role":"system", "content": instruction},
            {"role":"user", "content":context.to_string()}
        ],
        "stream":false
    });
    let mut url = config.endpoint.trim_end_matches('/').to_owned();
    if !url.ends_with("/chat/completions") {
        url.push_str("/chat/completions");
    }
    // Double-quote the JSON for curl's config syntax. Credentials and URL
    // have a restricted alphabet, and JSON has no literal line breaks.
    let mut input = format!("url = \"{url}\"\n");
    if !config.api_key.is_empty() {
        input.push_str(&format!(
            "header = \"Authorization: Bearer {}\"\n",
            config.api_key
        ));
    }
    input.push_str(&format!("data-raw = {}\n", json!(payload.to_string())));
    if input.len() > MAX as usize {
        return Err(());
    }
    let mut worker = WorkerProcess::spawn(
        curl()?
            .args([
                "-q",
                "--silent",
                "--fail",
                "--globoff",
                "--noproxy",
                "*",
                "--connect-timeout",
                "8",
                "--max-time",
                "45",
                "--header",
                "Content-Type: application/json",
                "--config",
                "-",
            ])
            .env_remove("SSLKEYLOGFILE")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null()),
    )
    .map_err(|_| ())?;
    let child = &mut worker.child;
    let mut bytes = Vec::new();
    let sent = child.stdin.take().unwrap().write_all(input.as_bytes());
    if sent.is_err()
        || child
            .stdout
            .take()
            .unwrap()
            .take(MAX + 1)
            .read_to_end(&mut bytes)
            .is_err()
        || bytes.len() as u64 > MAX
    {
        return Err(());
    }
    if !child.wait().map_err(|_| ())?.success() {
        return Err(());
    }
    let response: Value = serde_json::from_slice(&bytes).map_err(|_| ())?;
    let content = response["choices"][0]["message"]["content"]
        .as_str()
        .ok_or(())?
        .trim();
    if content.is_empty() || config.contains_key(content) {
        return Err(());
    }
    Ok(content.to_owned())
}

#[test]
fn endpoint_boundaries() {
    for url in [
        "http://127.0.0.1:8010/v1",
        "http://[::1]/v1",
        "https://example.org/chat/completions",
    ] {
        assert!(valid_endpoint(url), "{url}");
    }
    for url in [
        "http://example.org",
        "http://127.0.0.1.example.org",
        "http://localhost@evil.org",
        "http://localhost\\@example.org",
        "https://example.org?key=secret",
        "https://example.org\nheader=b",
        "file:///path",
        "https://a:b@c",
    ] {
        assert!(!valid_endpoint(url), "{url}");
    }
}
