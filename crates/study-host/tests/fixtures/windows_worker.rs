use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{self, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.get(1).map(String::as_str) == Some("__sleep_child") {
        thread::sleep(Duration::from_secs(10));
        return;
    }
    match args.get(1).map(String::as_str).unwrap_or("") {
        "probe" => probe(&args),
        "import" => import(&args),
        _ => process::exit(3),
    }
}

fn arg_value(args: &[String], flag: &str) -> String {
    args.iter()
        .position(|arg| arg == flag)
        .and_then(|idx| args.get(idx + 1))
        .cloned()
        .unwrap_or_default()
}

fn spawn_tree_child() {
    let exe = env::current_exe().expect("current exe");
    let _child = Command::new(exe)
        .arg("__sleep_child")
        .stdin(Stdio::null())
        .spawn()
        .expect("tree child must start");
}

fn probe(args: &[String]) {
    let url = arg_value(args, "--url");
    if url.contains("hangtree") {
        spawn_tree_child();
        thread::sleep(Duration::from_secs(10));
        return;
    }
    if url.contains("spawntree") {
        spawn_tree_child();
        print_probe();
        return;
    }
    if url.contains("failprobe") {
        eprintln!("yt-dlp stderr: video unavailable");
        process::exit(1);
    }
    if url.contains("hangprobe") {
        thread::sleep(Duration::from_secs(5));
        return;
    }
    print_probe();
}

fn print_probe() {
    println!("{{\"video_id\":\"dQw4w9WgXcQ\",\"title\":\"Demo Interview\",\"channel\":\"Demo Channel\",\"duration_sec\":420,\"default_start_sec\":30,\"default_end_sec\":120,\"suggested_clip_id\":\"yt-demo-0030-0200\",\"chapters\":[{{\"title\":\"Intro\",\"start_sec\":0,\"end_sec\":45}},{{\"title\":\"Main Topic\",\"start_sec\":45,\"end_sec\":210}}]}}");
}

fn import(args: &[String]) {
    let url = arg_value(args, "--url");
    let clip_id = arg_value(args, "--clip-id");
    let title = arg_value(args, "--title");
    let clips_dir = PathBuf::from(arg_value(args, "--clips-dir"));
    let kind = arg_value(args, "--kind");

    if clip_id.starts_with("hangtree") {
        spawn_tree_child();
        thread::sleep(Duration::from_secs(10));
        return;
    }
    if clip_id.starts_with("spawntree") {
        spawn_tree_child();
    }
    if clip_id == "will-fail" {
        eprintln!("whisper worker boom on bad stream");
        process::exit(2);
    }

    let gate_dir = clips_dir
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default();
    let gated = clip_id == "gated-clip";
    if gated {
        io::stderr().write_all(b"warning: \xff\n").unwrap();
        eprintln!("PROGRESS:{{\"stage\":\"transcribing\",\"progress_pct\":55}}");
        let _ = io::stderr().flush();
        let _ = fs::write(gate_dir.join("started.flag"), "ok");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !gate_dir.join("release.flag").exists() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
    } else {
        eprintln!("PROGRESS:{{\"stage\":\"downloading\",\"progress_pct\":30}}");
        eprintln!("PROGRESS:{{\"stage\":\"transcribing\",\"progress_pct\":75}}");
        let _ = io::stderr().flush();
    }

    let short = gated || clip_id.starts_with("spawntree");
    let frames = if short { 16_000 } else { 32_000 };
    let duration_ms = if short { 1000 } else { 2000 };
    let clip_dir = clips_dir.join(&clip_id);
    let _ = fs::create_dir_all(&clip_dir);
    write_wav(&clip_dir.join("audio.wav"), frames);

    let segments = if short {
        r#"{"id":1,"original_start_ms":0,"original_end_ms":900,"padded_start_ms":0,"padded_end_ms":1000,"text":"Hello world."}"#
    } else {
        r#"{"id":1,"original_start_ms":0,"original_end_ms":900,"padded_start_ms":0,"padded_end_ms":1000,"text":"Welcome back to the show."},{"id":2,"original_start_ms":1000,"original_end_ms":1900,"padded_start_ms":950,"padded_end_ms":2000,"text":"Today we look at real English speech."}"#
    };
    let detail = format!(
        "{{\"id\":\"{}\",\"title\":\"{}\",\"source\":\"{}\",\"kind\":\"{}\",\"duration_ms\":{},\"proper_nouns\":[],\"segments\":[{}]}}",
        escape_json(&clip_id),
        escape_json(&title),
        escape_json(&url),
        escape_json(&kind),
        duration_ms,
        segments
    );
    let _ = fs::write(clip_dir.join("segments.json"), detail);
    let _ = fs::write(
        clip_dir.join("blindspots.md"),
        format!("# Blind Spots — {}\n", title),
    );
    let segment_count = if short { 1 } else { 2 };
    println!(
        "{{\"id\":\"{}\",\"title\":\"{}\",\"source\":\"{}\",\"kind\":\"{}\",\"duration_ms\":{},\"segment_count\":{},\"blindspot_count\":0}}",
        escape_json(&clip_id),
        escape_json(&title),
        escape_json(&url),
        escape_json(&kind),
        duration_ms,
        segment_count
    );
}

fn escape_json(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn write_wav(path: &Path, frames: usize) {
    let data_len = (frames * 2) as u32;
    let mut out = Vec::with_capacity(44 + frames * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&16000u32.to_le_bytes());
    out.extend_from_slice(&(16000u32 * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    out.resize(44 + frames * 2, 0);
    let _ = fs::write(path, out);
}
