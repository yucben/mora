//! CLI configuration parsing at the `study-host` boundary.

use study_host::importer::DEFAULT_WORKER_SCRIPT;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostConfig {
    pub host: String,
    pub port: u16,
    pub data_dir: PathBuf,
    pub ui_dir: PathBuf,
    pub worker_script: PathBuf,
    pub worker_cmd: Option<PathBuf>,
}

impl Default for HostConfig {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".to_string(),
            port: 4173,
            data_dir: PathBuf::from("./data/clips"),
            ui_dir: PathBuf::from("./ui"),
            worker_script: PathBuf::from(DEFAULT_WORKER_SCRIPT),
            worker_cmd: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliOutcome {
    Run(HostConfig),
    Help(String),
}

pub fn usage_text() -> String {
    format!(
        "Usage: study-host [--host <ip>] [--port <u16>] [--data-dir <path>] [--ui-dir <path>] [--worker-script <path>] [--worker-cmd <path>]\n\
         Defaults: --host 127.0.0.1 --port 4173 --data-dir ./data/clips --ui-dir ./ui --worker-script {DEFAULT_WORKER_SCRIPT}\n\
         Env: STUDY_IMPORT_WORKER_CMD (fallback for --worker-cmd), STUDY_UV_BIN (override uv binary)"
    )
}

pub fn parse_cli_args(args: &[String]) -> Result<CliOutcome, String> {
    parse_cli_args_with_env(args, std::env::var("STUDY_IMPORT_WORKER_CMD").ok())
}

fn parse_cli_args_with_env(
    args: &[String],
    env_worker_cmd: Option<String>,
) -> Result<CliOutcome, String> {
    let mut cfg = HostConfig::default();
    let mut worker_cmd_flag_set = false;
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "-h" || arg == "--help" {
            return Ok(CliOutcome::Help(usage_text()));
        }
        let (flag, val) = if let Some((k, v)) = arg.split_once('=') {
            (k, v.to_string())
        } else {
            i += 1;
            if i >= args.len() {
                return Err(format!("missing value for argument '{arg}'"));
            }
            (arg, args[i].clone())
        };

        match flag {
            "--host" => {
                if val.trim().is_empty() {
                    return Err("--host must not be empty".into());
                }
                cfg.host = val;
            }
            "--port" => {
                cfg.port = val
                    .parse::<u16>()
                    .map_err(|_| format!("invalid --port value '{val}'"))?;
            }
            "--data-dir" => {
                if val.trim().is_empty() {
                    return Err("--data-dir must not be empty".into());
                }
                cfg.data_dir = PathBuf::from(val);
            }
            "--ui-dir" => {
                if val.trim().is_empty() {
                    return Err("--ui-dir must not be empty".into());
                }
                cfg.ui_dir = PathBuf::from(val);
            }
            "--worker-script" => {
                if val.trim().is_empty() {
                    return Err("--worker-script must not be empty".into());
                }
                cfg.worker_script = PathBuf::from(val);
            }
            "--worker-cmd" => {
                if val.trim().is_empty() {
                    return Err("--worker-cmd must not be empty".into());
                }
                cfg.worker_cmd = Some(PathBuf::from(val));
                worker_cmd_flag_set = true;
            }
            other => return Err(format!("unknown argument '{other}'")),
        }
        i += 1;
    }

    if !worker_cmd_flag_set {
        if let Some(raw) = env_worker_cmd {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                cfg.worker_cmd = Some(PathBuf::from(trimmed));
            }
        }
    }

    Ok(CliOutcome::Run(cfg))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_parses_defaults_and_overrides() {
        let def = parse_cli_args_with_env(&[], None).unwrap();
        assert_eq!(def, CliOutcome::Run(HostConfig::default()));

        let args: Vec<String> = [
            "--host",
            "0.0.0.0",
            "--port=8080",
            "--data-dir",
            "/tmp/clips",
            "--ui-dir=/tmp/ui",
            "--worker-script",
            "/tmp/custom_worker.py",
            "--worker-cmd=/tmp/mock-worker",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let parsed = parse_cli_args_with_env(&args, Some("/env/ignored-worker".into())).unwrap();
        assert_eq!(
            parsed,
            CliOutcome::Run(HostConfig {
                host: "0.0.0.0".into(),
                port: 8080,
                data_dir: PathBuf::from("/tmp/clips"),
                ui_dir: PathBuf::from("/tmp/ui"),
                worker_script: PathBuf::from("/tmp/custom_worker.py"),
                worker_cmd: Some(PathBuf::from("/tmp/mock-worker")),
            })
        );
    }

    #[test]
    fn cli_uses_env_worker_cmd_only_when_flag_omitted() {
        let from_env = parse_cli_args_with_env(&[], Some("  /tmp/env-worker  ".into())).unwrap();
        assert_eq!(
            from_env,
            CliOutcome::Run(HostConfig {
                worker_cmd: Some(PathBuf::from("/tmp/env-worker")),
                ..HostConfig::default()
            })
        );

        let empty_env = parse_cli_args_with_env(&[], Some("   ".into())).unwrap();
        assert_eq!(empty_env, CliOutcome::Run(HostConfig::default()));
    }

    #[test]
    fn cli_rejects_bad_port_and_unknown_flags() {
        assert!(parse_cli_args(&["--port".into(), "notanumber".into()]).is_err());
        assert!(parse_cli_args(&["--unknown".into(), "x".into()]).is_err());
        assert!(parse_cli_args(&["--worker-script".into(), "   ".into()]).is_err());
        assert!(parse_cli_args(&["--worker-cmd".into(), "".into()]).is_err());
    }
}
