//! 项目级会话归档独立原生二进制（对应原 src/main/project-export.ts）。
//! 作者：Chin_Jing1998；修订日期：2026-12-18（北京时间）。

use chatark_core::app_paths::{home_dir, resolve_user_data_dir};
use chatark_core::exporter::export_session::{export_session, ExportArgs, TitleMode};
use chatark_core::exporter::timeutil::now_iso_beijing;
use chatark_core::exporter::titlegen_env::TITLEGEN_ENV_MARK;
use chatark_core::fs::file_lock::{release_file_lock, wait_for_file_lock};
use chatark_core::project_export::{export_project_session, ProjectExportInput};
use chatark_core::settings::get_library_root_for;
use chatark_shared::SourceClient;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::Duration;
use tokio::io::AsyncReadExt;

const MAX_LOG_BYTES: u64 = 1024 * 1024;
const STDIN_MAX_BYTES: usize = 1024 * 1024;
const STDIN_TIMEOUT_MS: u64 = 1000;

fn resolve_state_dir(transcript_path: Option<&str>) -> PathBuf {
    if let Ok(v) = std::env::var("CODEX_PROJECT_EXPORT_STATE") {
        if !v.trim().is_empty() {
            return PathBuf::from(v);
        }
    }
    if let Ok(v) = std::env::var("CLAUDE_PROJECT_EXPORT_STATE") {
        if !v.trim().is_empty() {
            return PathBuf::from(v);
        }
    }
    if transcript_path.is_some_and(|p| p.contains("/.codex/") || p.contains("\\.codex\\")) {
        return home_dir()
            .join(".local")
            .join("share")
            .join("codex-project-export");
    }
    home_dir()
        .join(".local")
        .join("share")
        .join("claude-project-export")
}

fn append_json_log(state_dir: &Path, mut payload: serde_json::Map<String, Value>) {
    let _ = fs::create_dir_all(state_dir);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(state_dir, fs::Permissions::from_mode(0o700));
    }
    let log_file = state_dir.join("export.log");
    if let Ok(meta) = fs::metadata(&log_file) {
        if meta.len() > MAX_LOG_BYTES {
            let mut bak = log_file.as_os_str().to_os_string();
            bak.push(".1");
            let _ = fs::rename(&log_file, bak);
        }
    }
    payload.insert("time".into(), json!(now_iso_beijing()));
    if let Ok(line) = serde_json::to_string(&Value::Object(payload)) {
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&log_file) {
            let _ = writeln!(f, "{line}");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&log_file, fs::Permissions::from_mode(0o600));
            }
        }
    }
}

async fn read_stdin_input() -> anyhow::Result<ProjectExportInput> {
    let mut stdin = tokio::io::stdin();
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let fut = async {
        loop {
            let n = stdin.read(&mut chunk).await?;
            if n == 0 {
                break;
            }
            if buf.len() + n > STDIN_MAX_BYTES {
                anyhow::bail!("退出事件输入过大");
            }
            buf.extend_from_slice(&chunk[..n]);
        }
        Ok::<Vec<u8>, anyhow::Error>(buf)
    };
    let bytes = tokio::time::timeout(Duration::from_millis(STDIN_TIMEOUT_MS), fut)
        .await
        .map_err(|_| anyhow::anyhow!("未收到退出事件输入"))??;
    let parsed: ProjectExportInput =
        serde_json::from_slice(&bytes).map_err(|_| anyhow::anyhow!("退出事件输入无效"))?;
    Ok(parsed)
}

async fn run_worker(raw_json: &str) -> anyhow::Result<()> {
    let input: ProjectExportInput = serde_json::from_str(raw_json)?;
    let state_dir = resolve_state_dir(Some(&input.transcript_path));
    let mut h = Sha256::new();
    h.update(format!("{}{}", input.session_id, input.transcript_path).as_bytes());
    let key = hex::encode(h.finalize());
    let lock = state_dir.join("locks").join(format!("{key}.lock"));

    if !wait_for_file_lock(&lock, 600_000, 60_000, 200).await {
        anyhow::bail!("等待同一会话导出超时");
    }

    let res = async {
        let project_dir = std::env::var("CODEX_PROJECT_DIR")
            .ok()
            .filter(|s| !s.is_empty())
            .or_else(|| {
                std::env::var("CLAUDE_PROJECT_DIR")
                    .ok()
                    .filter(|s| !s.is_empty())
            });
        let result = export_project_session(&input, project_dir.as_deref()).await?;
        let mut central_dir: Option<String> = None;
        if result.source_client == Some(SourceClient::Codex)
            && std::env::var("CHATARK_PROJECT_ONLY").as_deref() != Ok("1")
        {
            let ud = resolve_user_data_dir();
            let central = export_session(ExportArgs {
                source_jsonl: PathBuf::from(&input.transcript_path),
                history_root: get_library_root_for(&ud),
                user_data: Some(ud),
                title_mode: TitleMode::Llm,
                use_title_lock: true,
                on_log: None,
            })
            .await;
            central_dir = central.dir;
        }
        let mut log_obj = serde_json::Map::new();
        log_obj.insert("sessionId".into(), json!(input.session_id));
        log_obj.insert("status".into(), json!(result.status));
        if let Some(d) = result.dir {
            log_obj.insert("dir".into(), json!(d));
        }
        if let Some(r) = result.reason {
            log_obj.insert("reason".into(), json!(r));
        }
        if let Some(sc) = result.source_client {
            log_obj.insert("sourceClient".into(), json!(sc));
        }
        if let Some(cd) = central_dir {
            log_obj.insert("centralDir".into(), json!(cd));
        }
        append_json_log(&state_dir, log_obj);
        Ok::<(), anyhow::Error>(())
    }
    .await;

    release_file_lock(&lock);
    res
}

async fn run() -> anyhow::Result<()> {
    #[cfg(unix)]
    {
        // SAFETY: 进程级权限掩码，确保生成日志与锁仅当前用户可读
        unsafe {
            libc::umask(0o077);
        }
    }
    if std::env::var_os(TITLEGEN_ENV_MARK).is_some() {
        return Ok(());
    }

    let argv: Vec<String> = std::env::args().collect();
    if argv.get(1).map(String::as_str) == Some("--worker") {
        let payload = argv
            .get(2)
            .ok_or_else(|| anyhow::anyhow!("缺少 --worker JSON 参数"))?;
        return run_worker(payload).await;
    }

    let input = read_stdin_input().await?;
    if !matches!(input.hook_event_name.as_str(), "SessionEnd" | "Stop") {
        return Ok(());
    }
    let state_dir = resolve_state_dir(Some(&input.transcript_path));
    fs::create_dir_all(&state_dir)?;
    let log_file = state_dir.join("export.log");
    let out_fd = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_file)?;
    let err_fd = out_fd.try_clone()?;

    let self_exec = std::env::current_exe()?;
    let payload_str = serde_json::to_string(&input)?;
    let mut cmd = Command::new(self_exec);
    cmd.arg("--worker")
        .arg(payload_str)
        .stdin(Stdio::null())
        .stdout(Stdio::from(out_fd))
        .stderr(Stdio::from(err_fd));

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        unsafe {
            cmd.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000 | 0x0000_0008);
    }

    cmd.spawn()?;
    Ok(())
}

#[tokio::main]
async fn main() -> ExitCode {
    if let Err(err) = run().await {
        let mut obj = serde_json::Map::new();
        obj.insert("status".into(), json!("error"));
        obj.insert("error".into(), json!(err.to_string()));
        append_json_log(&resolve_state_dir(None), obj);
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}
