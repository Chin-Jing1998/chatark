//! ChatArk 无头 CLI 调度器（供独立二进制 chatark-cli 与主桌面二进制早入口共用）。
//! 支持 Claude Code / Codex / Antigravity (AGY) 三端自动导出至项目目录与集中历史库。
//! 作者：Chin_Jing1998；修订日期：2026-12-19（北京时间）。

use chatark_core::agy::{agy_brain_dir, agy_root, load_agy_summary_info};
use chatark_core::app_paths::{auto_export_log_path, resolve_user_data_dir, session_lock_path};
use chatark_core::export_log::{append_log, rotate_if_large};
use chatark_core::exporter::export_session::{
    export_session, ExportArgs, ExportOutcome, TitleMode,
};
use chatark_core::exporter::session_locator::list_sessions;
use chatark_core::exporter::titlegen_env::TITLEGEN_ENV_MARK;
use chatark_core::fs::file_lock::{release_file_lock, wait_for_file_lock};
use chatark_core::hook::{get_hook_status_all, install_hooks, uninstall_hooks, HookPaths};
use chatark_core::library_maintain::{run_library_maintain, MaintainOptions};
use chatark_core::migration::is_migration_locked;
use chatark_core::project_export::{
    export_project_session_with_options, is_internal_temp_project_dir, ProjectExportInput,
    ProjectExportOptions,
};
use chatark_core::settings::get_library_root_for;
use chatark_shared::{HookTarget, SourceClient};
use serde::Deserialize;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tokio::io::AsyncReadExt;

const SESSION_LOCK_STALE_MS: i64 = 10 * 60 * 1000;
const SESSION_LOCK_WAIT_MS: u64 = 25_000;
const SESSION_LOCK_POLL_MS: u64 = 150;
const STDIN_MAX_BYTES: usize = 1024 * 1024;
const STDIN_TIMEOUT_MS: u64 = 1000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeadlessCmd {
    Maintain {
        dry_run: bool,
        confirm: bool,
        limit: Option<usize>,
        user_data: Option<PathBuf>,
    },
    ExportStdin {
        user_data: Option<PathBuf>,
        session: Option<String>,
        reason: Option<String>,
        agent: Option<String>,
        no_detach: bool,
    },
    ExportWorker {
        transcript_path: Option<PathBuf>,
        user_data: Option<PathBuf>,
        session: Option<String>,
        reason: Option<String>,
        agent: Option<String>,
        cwd: Option<String>,
        event: Option<String>,
    },
    ExportTarget {
        target: String,
        user_data: Option<PathBuf>,
    },
    HookStatus {
        user_data: Option<PathBuf>,
    },
    InstallHooks {
        target: HookTarget,
        replace_python: bool,
        user_data: Option<PathBuf>,
    },
    UninstallHooks {
        target: HookTarget,
        user_data: Option<PathBuf>,
    },
}

fn flag_value(argv: &[String], flag: &str) -> Option<String> {
    for (i, arg) in argv.iter().enumerate() {
        if arg == flag {
            if let Some(next) = argv.get(i + 1) {
                if !next.is_empty() && !next.starts_with("--") {
                    return Some(next.clone());
                }
            }
        }
    }
    None
}

fn has_flag(argv: &[String], flag: &str) -> bool {
    argv.iter().any(|a| a == flag)
}

fn parse_hook_target(raw: Option<String>) -> HookTarget {
    match raw.as_deref().map(|s| s.to_ascii_lowercase()).as_deref() {
        Some("claude") => HookTarget::Claude,
        Some("codex") => HookTarget::Codex,
        Some("agy" | "antigravity") => HookTarget::Agy,
        _ => HookTarget::All,
    }
}

/// 按精确优先级解析无头参数：
/// `--library-maintain` > `--export-stdin` > `--export-worker` > `--export <target>` > `--hook-status` / `--install-hooks` / `--uninstall-hooks`。
pub fn parse_headless_args(argv: &[String]) -> Option<HeadlessCmd> {
    let user_data = flag_value(argv, "--user-data").map(PathBuf::from);

    if has_flag(argv, "--library-maintain") {
        let limit = flag_value(argv, "--limit")
            .and_then(|s| s.parse::<usize>().ok())
            .filter(|&n| n > 0);
        return Some(HeadlessCmd::Maintain {
            dry_run: has_flag(argv, "--dry-run"),
            confirm: has_flag(argv, "--confirm"),
            limit,
            user_data,
        });
    }

    if has_flag(argv, "--export-stdin") {
        return Some(HeadlessCmd::ExportStdin {
            user_data,
            session: flag_value(argv, "--session"),
            reason: flag_value(argv, "--reason"),
            agent: flag_value(argv, "--agent"),
            no_detach: has_flag(argv, "--no-detach"),
        });
    }

    if has_flag(argv, "--export-worker") {
        let transcript_path = flag_value(argv, "--export-worker")
            .or_else(|| flag_value(argv, "--transcript"))
            .map(PathBuf::from);
        let session = flag_value(argv, "--session");
        if transcript_path.is_none() && session.is_none() {
            return None;
        }
        return Some(HeadlessCmd::ExportWorker {
            transcript_path,
            user_data,
            session,
            reason: flag_value(argv, "--reason"),
            agent: flag_value(argv, "--agent"),
            cwd: flag_value(argv, "--cwd"),
            event: flag_value(argv, "--event"),
        });
    }

    if has_flag(argv, "--export") {
        let target = flag_value(argv, "--export")?;
        return Some(HeadlessCmd::ExportTarget { target, user_data });
    }

    if has_flag(argv, "--hook-status") {
        return Some(HeadlessCmd::HookStatus { user_data });
    }

    if has_flag(argv, "--install-hooks") {
        return Some(HeadlessCmd::InstallHooks {
            target: parse_hook_target(flag_value(argv, "--install-hooks")),
            replace_python: has_flag(argv, "--replace-python"),
            user_data,
        });
    }

    if has_flag(argv, "--uninstall-hooks") {
        return Some(HeadlessCmd::UninstallHooks {
            target: parse_hook_target(flag_value(argv, "--uninstall-hooks")),
            user_data,
        });
    }

    None
}

#[derive(Debug, Default, Deserialize)]
struct StdinPayload {
    #[serde(alias = "transcriptPath")]
    transcript_path: Option<String>,
    #[serde(alias = "conversationId")]
    session_id: Option<String>,
    #[serde(alias = "hookEventName")]
    hook_event_name: Option<String>,
    cwd: Option<String>,
    #[serde(alias = "workspacePaths")]
    workspace_paths: Option<Vec<String>>,
    #[serde(alias = "terminationReason")]
    reason: Option<String>,
    stop_hook_active: Option<bool>,
    #[serde(alias = "continuationActive")]
    continuation_active: Option<bool>,
    #[serde(alias = "fullyIdle")]
    fully_idle: Option<bool>,
}

fn emit_hook_stdout_ok() {
    let mut stdout = std::io::stdout();
    let _ = writeln!(stdout, "{{}}");
    let _ = stdout.flush();
}

const SKIP_ENV_MARKS: [&str; 3] = [
    TITLEGEN_ENV_MARK,
    "OIL_AGY_TITLE_WORKER",
    "OIL_CODEX_TITLE_WORKER",
];

fn active_skip_env_mark() -> Option<&'static str> {
    SKIP_ENV_MARKS.into_iter().find(|key| {
        std::env::var_os(key)
            .and_then(|v| v.into_string().ok())
            .is_some_and(|v| {
                let t = v.trim();
                !t.is_empty() && t != "0" && !t.eq_ignore_ascii_case("false")
            })
    })
}

fn is_bare_temp_root(p: &Path) -> bool {
    let norm = p.to_string_lossy().replace('\\', "/");
    let trimmed = norm.trim_end_matches('/');
    if matches!(trimmed, "/tmp" | "/private/tmp") {
        return true;
    }
    let sys_tmp = std::env::temp_dir();
    let sys_norm = sys_tmp.to_string_lossy().replace('\\', "/");
    if trimmed == sys_norm.trim_end_matches('/') {
        return true;
    }
    if let Ok(canon) = fs::canonicalize(&sys_tmp) {
        let canon_norm = canon.to_string_lossy().replace('\\', "/");
        if trimmed == canon_norm.trim_end_matches('/') {
            return true;
        }
    }
    false
}

fn is_valid_project_candidate(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let p = Path::new(trimmed);
    if !p.is_absolute() || p.parent().is_none() {
        return false;
    }
    if is_internal_temp_project_dir(p) || is_bare_temp_root(p) {
        return false;
    }
    !p.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| matches!(n, ".agents" | ".agent" | "_agents" | "_agent"))
}

fn payload_points_to_internal_temp(cwd: Option<&str>, workspace_paths: Option<&[String]>) -> bool {
    if cwd.is_some_and(|s| is_internal_temp_project_dir(Path::new(s.trim()))) {
        return true;
    }
    if let Some(paths) = workspace_paths {
        if !paths.is_empty()
            && paths
                .iter()
                .all(|p| is_internal_temp_project_dir(Path::new(p.trim())))
        {
            return true;
        }
    }
    false
}

fn pick_project_cwd(cwd: Option<&str>, workspace_paths: Option<&[String]>) -> Option<String> {
    if let Some(c) = cwd.map(str::trim).filter(|s| is_valid_project_candidate(s)) {
        return Some(c.to_string());
    }
    if let Some(paths) = workspace_paths {
        for cand in paths {
            let t = cand.trim();
            if is_valid_project_candidate(t) {
                return Some(t.to_string());
            }
        }
    }
    None
}

fn detect_agent_kind(
    explicit: Option<&str>,
    transcript_path: Option<&str>,
    has_workspace_paths: bool,
) -> SourceClient {
    if let Some(a) = explicit {
        match a.to_ascii_lowercase().as_str() {
            "codex" => return SourceClient::Codex,
            "agy" | "antigravity" => return SourceClient::Agy,
            "claude" => return SourceClient::Claude,
            _ => {}
        }
    }
    if let Some(tp) = transcript_path {
        let norm = tp.replace('\\', "/");
        if norm.contains("/.gemini/antigravity/")
            || norm.contains("/antigravity-cli/")
            || norm.contains("/antigravity-ide/")
        {
            return SourceClient::Agy;
        }
        if norm.contains("/.codex/") {
            return SourceClient::Codex;
        }
    }
    if has_workspace_paths {
        return SourceClient::Agy;
    }
    SourceClient::Claude
}

async fn read_stdin_bounded() -> Result<Vec<u8>, &'static str> {
    let mut stdin = tokio::io::stdin();
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let fut = async {
        loop {
            match stdin.read(&mut chunk).await {
                Ok(0) => return Ok(buf),
                Ok(n) => {
                    if buf.len() + n > STDIN_MAX_BYTES {
                        return Err("too-large");
                    }
                    buf.extend_from_slice(&chunk[..n]);
                }
                Err(_) => return Err("read-error"),
            }
        }
    };
    match tokio::time::timeout(Duration::from_millis(STDIN_TIMEOUT_MS), fut).await {
        Ok(res) => res,
        Err(_) => Err("timeout"),
    }
}

struct SpawnWorkerParams<'a> {
    self_exec: &'a Path,
    transcript_path: Option<&'a Path>,
    user_data: &'a Path,
    session: Option<&'a str>,
    reason: Option<&'a str>,
    agent: SourceClient,
    cwd: Option<&'a str>,
    event: &'a str,
    log_path: &'a Path,
}

fn spawn_detached_worker(params: SpawnWorkerParams<'_>) -> std::io::Result<u32> {
    if let Some(parent) = params.log_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let out_file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(params.log_path)?;
    let err_file = out_file.try_clone()?;

    let mut cmd = Command::new(params.self_exec);
    cmd.arg("--export-worker");
    if let Some(tp) = params.transcript_path {
        cmd.arg("--transcript").arg(tp);
    }
    cmd.arg("--user-data")
        .arg(params.user_data)
        .arg("--agent")
        .arg(params.agent.as_str())
        .arg("--event")
        .arg(params.event);
    if let Some(sid) = params.session.filter(|s| !s.is_empty()) {
        cmd.arg("--session").arg(sid);
    }
    if let Some(c) = params.cwd.filter(|s| !s.is_empty()) {
        cmd.arg("--cwd").arg(c);
    }
    if let Some(r) = params.reason.filter(|s| !s.is_empty()) {
        cmd.arg("--reason").arg(r);
    }

    cmd.current_dir(std::env::temp_dir())
        .stdin(Stdio::null())
        .stdout(Stdio::from(out_file))
        .stderr(Stdio::from(err_file));

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: setsid() 在 fork 后的子进程内脱离控制终端与父会话，无内存分配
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
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        cmd.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
    }

    let child = cmd.spawn()?;
    Ok(child.id())
}

fn is_jsonl_file(p: &Path) -> bool {
    p.is_file()
        && p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("jsonl"))
}

async fn resolve_worker_transcript(
    explicit: Option<&Path>,
    session_id: Option<&str>,
    agent: SourceClient,
) -> Option<PathBuf> {
    if let Some(tp) = explicit {
        if is_jsonl_file(tp) {
            return Some(tp.to_path_buf());
        }
        for _ in 0..3 {
            tokio::time::sleep(Duration::from_millis(200)).await;
            if is_jsonl_file(tp) {
                return Some(tp.to_path_buf());
            }
        }
    }

    let sid = session_id.filter(|s| !s.is_empty())?;
    if agent == SourceClient::Agy {
        let cand = agy_brain_dir(&agy_root())
            .join(sid)
            .join(".system_generated")
            .join("logs")
            .join("transcript.jsonl");
        if is_jsonl_file(&cand) {
            return Some(cand);
        }
        for _ in 0..3 {
            tokio::time::sleep(Duration::from_millis(200)).await;
            if is_jsonl_file(&cand) {
                return Some(cand);
            }
        }
        return None;
    }

    for attempt in 0..2 {
        let sid_owned = sid.to_string();
        let found = tokio::task::spawn_blocking(move || {
            list_sessions()
                .into_iter()
                .find(|s| s.session_id == sid_owned)
                .map(|s| s.path)
        })
        .await
        .ok()
        .flatten();
        if let Some(p) = found.filter(|p| is_jsonl_file(p)) {
            return Some(p);
        }
        if attempt == 0 {
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }
    None
}

struct WorkerArgs<'a> {
    transcript_path: Option<&'a Path>,
    user_data: &'a Path,
    session: Option<&'a str>,
    reason: Option<&'a str>,
    agent: Option<&'a str>,
    cwd: Option<&'a str>,
    event: Option<&'a str>,
}

async fn run_worker(args: WorkerArgs<'_>) -> i32 {
    let started = Instant::now();
    let log_path = auto_export_log_path(args.user_data);
    let initial_agent = detect_agent_kind(
        args.agent,
        args.transcript_path.and_then(|p| p.to_str()),
        false,
    );

    // AGY 在 Stop 钩子触发瞬间可能仍在落盘最后一行，后台短暂等待后读取完整轨迹
    if initial_agent == SourceClient::Agy && std::env::var_os("CHATARK_NO_SETTLE").is_none() {
        tokio::time::sleep(Duration::from_millis(250)).await;
    }

    let Some(transcript_path) =
        resolve_worker_transcript(args.transcript_path, args.session, initial_agent).await
    else {
        append_log(
            &log_path,
            &[
                ("mode", "worker".into()),
                ("agent", initial_agent.as_str().into()),
                ("sid", args.session.unwrap_or("").into()),
                ("result", "missing-transcript".into()),
            ],
        );
        return 0;
    };

    let eff_agent = detect_agent_kind(args.agent, transcript_path.to_str(), false);
    let sid = args
        .session
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            if eff_agent == SourceClient::Agy {
                transcript_path
                    .ancestors()
                    .nth(3)
                    .and_then(|p| p.file_name())
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "unknown".into())
            } else {
                transcript_path
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "unknown".into())
            }
        });

    let lock_key = format!("{}_{}", eff_agent.as_str(), sid);
    let lock = session_lock_path(args.user_data, &lock_key);
    if !wait_for_file_lock(
        &lock,
        SESSION_LOCK_STALE_MS,
        SESSION_LOCK_WAIT_MS,
        SESSION_LOCK_POLL_MS,
    )
    .await
    {
        append_log(
            &log_path,
            &[
                ("mode", "worker".into()),
                ("agent", eff_agent.as_str().into()),
                ("sid", sid),
                ("result", "lock-timeout".into()),
            ],
        );
        return 0;
    }

    let event_name =
        args.event
            .filter(|s| !s.is_empty())
            .unwrap_or(if eff_agent == SourceClient::Agy {
                "Stop"
            } else {
                "SessionEnd"
            });
    let history_root = get_library_root_for(args.user_data);

    let mut summary: Vec<(&str, String)> = vec![
        ("mode", "worker".into()),
        ("agent", eff_agent.as_str().into()),
        ("event", event_name.into()),
        ("sid", sid.clone()),
    ];

    let exit_code = if eff_agent == SourceClient::Agy {
        let agy_info = load_agy_summary_info(&agy_root(), &sid);
        if agy_info.as_ref().is_some_and(|i| i.is_subagent) {
            summary.push(("result", "skip-subagent".into()));
            0
        } else {
            let effective_cwd = args
                .cwd
                .filter(|s| is_valid_project_candidate(s))
                .map(str::to_string)
                .or_else(|| {
                    agy_info
                        .as_ref()
                        .map(|i| i.cwd.clone())
                        .filter(|s| is_valid_project_candidate(s))
                })
                .unwrap_or_default();
            let preferred_title = agy_info
                .as_ref()
                .map(|i| i.title.as_str())
                .filter(|s| !s.is_empty());

            let input = ProjectExportInput {
                hook_event_name: event_name.to_string(),
                session_id: sid.clone(),
                transcript_path: transcript_path.to_string_lossy().into_owned(),
                cwd: effective_cwd.clone(),
            };
            match export_project_session_with_options(
                &input,
                ProjectExportOptions {
                    project_dir: (!effective_cwd.is_empty()).then_some(effective_cwd.as_str()),
                    preferred_title,
                    central_library_root: Some(&history_root),
                    source_override: Some(SourceClient::Agy),
                },
            )
            .await
            {
                Ok(res) => {
                    summary.push(("result", res.status.clone()));
                    summary.push(("project_result", res.status));
                    if let Some(d) = res.dir {
                        summary.push(("project_dir", d));
                    }
                    if let Some(r) = res.reason {
                        summary.push(("project_reason", r));
                    }
                    0
                }
                Err(e) => {
                    summary.push(("result", "project-failed".into()));
                    summary.push(("project_reason", e.to_string()));
                    0
                }
            }
        }
    } else {
        let project_only = std::env::var("CHATARK_PROJECT_ONLY").as_deref() == Ok("1");
        let mut preferred_title: Option<String> = None;
        let mut central_skipped = false;
        let mut central_gate_failed = false;

        if !project_only {
            let log_path_c = log_path.clone();
            let sid_c = sid.clone();
            let on_log = move |fields: &[(&str, String)]| {
                let mut all = vec![("mode", "worker-step".into()), ("sid", sid_c.clone())];
                all.extend_from_slice(fields);
                append_log(&log_path_c, &all);
            };
            let outcome = export_session(ExportArgs {
                source_jsonl: transcript_path.clone(),
                history_root: history_root.clone(),
                user_data: Some(args.user_data.to_path_buf()),
                title_mode: TitleMode::Llm,
                use_title_lock: true,
                on_log: Some(&on_log),
            })
            .await;

            let result_tag = if outcome.ok {
                if outcome.unchanged.unwrap_or(false) {
                    "unchanged"
                } else {
                    "ok"
                }
            } else if outcome.skipped.unwrap_or(false) {
                central_skipped = true;
                "skipped"
            } else {
                central_gate_failed = true;
                "failed"
            };
            summary.push(("result", result_tag.into()));
            summary.push((
                "titled",
                if outcome.titled.unwrap_or(false) {
                    "1".into()
                } else {
                    "0".into()
                },
            ));
            if let Some(ref d) = outcome.dir {
                summary.push(("dir", d.clone()));
            }
            if let Some(ref m) = outcome.meta {
                if let Some(ref t) = m.title {
                    summary.push(("title", t.clone()));
                    if !t.trim().is_empty() {
                        preferred_title = Some(t.clone());
                    }
                }
            }
            if let Some(ref r) = outcome.reason {
                summary.push(("reason", r.clone()));
            }
        } else {
            summary.push(("result", "project-only".into()));
        }

        if !central_skipped && !central_gate_failed {
            let env_cwd = if eff_agent == SourceClient::Codex {
                std::env::var("CODEX_PROJECT_DIR").ok()
            } else {
                std::env::var("CLAUDE_PROJECT_DIR").ok()
            };
            let effective_cwd = args
                .cwd
                .filter(|s| is_valid_project_candidate(s))
                .map(str::to_string)
                .or_else(|| env_cwd.filter(|s| is_valid_project_candidate(s)))
                .unwrap_or_default();

            let input = ProjectExportInput {
                hook_event_name: event_name.to_string(),
                session_id: sid.clone(),
                transcript_path: transcript_path.to_string_lossy().into_owned(),
                cwd: effective_cwd.clone(),
            };
            match export_project_session_with_options(
                &input,
                ProjectExportOptions {
                    project_dir: (!effective_cwd.is_empty()).then_some(effective_cwd.as_str()),
                    preferred_title: preferred_title.as_deref(),
                    central_library_root: Some(&history_root),
                    source_override: Some(eff_agent),
                },
            )
            .await
            {
                Ok(res) => {
                    summary.push(("project_result", res.status));
                    if let Some(d) = res.dir {
                        summary.push(("project_dir", d));
                    }
                    if let Some(r) = res.reason {
                        summary.push(("project_reason", r));
                    }
                }
                Err(e) => {
                    summary.push(("project_result", "failed".into()));
                    summary.push(("project_reason", e.to_string()));
                }
            }
        }
        0
    };

    release_file_lock(&lock);

    summary.push(("ms", started.elapsed().as_millis().to_string()));
    if let Some(r) = args.reason {
        summary.push(("hook_reason", r.to_string()));
    }
    append_log(&log_path, &summary);
    exit_code
}

/// 执行无头命令并返回标准退出码。
pub async fn run_headless_cli(cmd: HeadlessCmd, self_exec: &Path) -> i32 {
    match cmd {
        HeadlessCmd::ExportStdin {
            user_data,
            session,
            reason,
            agent,
            no_detach,
        } => {
            let ud = user_data.unwrap_or_else(resolve_user_data_dir);
            let log_path = auto_export_log_path(&ud);

            if let Some(mark) = active_skip_env_mark() {
                append_log(
                    &log_path,
                    &[
                        ("mode", "stdin".into()),
                        ("result", "skip-titlegen".into()),
                        ("env", mark.into()),
                    ],
                );
                emit_hook_stdout_ok();
                return 0;
            }

            let raw = match read_stdin_bounded().await {
                Ok(b) => b,
                Err(code) => {
                    append_log(
                        &log_path,
                        &[("mode", "stdin".into()), ("result", code.into())],
                    );
                    emit_hook_stdout_ok();
                    return 0;
                }
            };

            let payload: StdinPayload = match serde_json::from_slice(&raw) {
                Ok(p) => p,
                Err(_) => {
                    append_log(
                        &log_path,
                        &[("mode", "stdin".into()), ("result", "bad-payload".into())],
                    );
                    emit_hook_stdout_ok();
                    return 0;
                }
            };

            let eff_agent = detect_agent_kind(
                agent.as_deref(),
                payload.transcript_path.as_deref(),
                payload.workspace_paths.is_some(),
            );
            let eff_sid_preview = payload
                .session_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .or(session.as_deref())
                .unwrap_or("");

            if payload.stop_hook_active == Some(true) || payload.continuation_active == Some(true) {
                append_log(
                    &log_path,
                    &[
                        ("mode", "stdin".into()),
                        ("agent", eff_agent.as_str().into()),
                        ("sid", eff_sid_preview.into()),
                        ("result", "skip-continuing".into()),
                    ],
                );
                emit_hook_stdout_ok();
                return 0;
            }
            if payload_points_to_internal_temp(
                payload.cwd.as_deref(),
                payload.workspace_paths.as_deref(),
            ) {
                append_log(
                    &log_path,
                    &[
                        ("mode", "stdin".into()),
                        ("agent", eff_agent.as_str().into()),
                        ("sid", eff_sid_preview.into()),
                        ("result", "skip-internal-temp".into()),
                    ],
                );
                emit_hook_stdout_ok();
                return 0;
            }
            let eff_event = payload
                .hook_event_name
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or(if eff_agent == SourceClient::Agy {
                    "Stop"
                } else {
                    "SessionEnd"
                });
            if !matches!(eff_event, "Stop" | "SessionEnd") {
                append_log(
                    &log_path,
                    &[
                        ("mode", "stdin".into()),
                        ("agent", eff_agent.as_str().into()),
                        ("result", "skip-event".into()),
                        ("event", eff_event.into()),
                    ],
                );
                emit_hook_stdout_ok();
                return 0;
            }

            let eff_tp = payload
                .transcript_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(PathBuf::from);
            let eff_sid = payload
                .session_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .or(session);
            let eff_cwd =
                pick_project_cwd(payload.cwd.as_deref(), payload.workspace_paths.as_deref());
            let eff_reason = payload.reason.or(reason);

            if eff_tp.is_none() && eff_sid.is_none() {
                append_log(
                    &log_path,
                    &[
                        ("mode", "stdin".into()),
                        ("agent", eff_agent.as_str().into()),
                        ("result", "missing-target".into()),
                    ],
                );
                emit_hook_stdout_ok();
                return 0;
            }

            if is_migration_locked(&ud) {
                append_log(
                    &log_path,
                    &[
                        ("mode", "stdin".into()),
                        ("result", "skip-migrating".into()),
                    ],
                );
                emit_hook_stdout_ok();
                return 0;
            }

            rotate_if_large(&log_path);

            if no_detach || std::env::var_os("APPIMAGE").is_some() {
                let _ = run_worker(WorkerArgs {
                    transcript_path: eff_tp.as_deref(),
                    user_data: &ud,
                    session: eff_sid.as_deref(),
                    reason: eff_reason.as_deref(),
                    agent: Some(eff_agent.as_str()),
                    cwd: eff_cwd.as_deref(),
                    event: Some(eff_event),
                })
                .await;
                emit_hook_stdout_ok();
                return 0;
            }

            match spawn_detached_worker(SpawnWorkerParams {
                self_exec,
                transcript_path: eff_tp.as_deref(),
                user_data: &ud,
                session: eff_sid.as_deref(),
                reason: eff_reason.as_deref(),
                agent: eff_agent,
                cwd: eff_cwd.as_deref(),
                event: eff_event,
                log_path: &log_path,
            }) {
                Ok(child_pid) => {
                    let mut fields = vec![
                        ("mode", "stdin".into()),
                        ("agent", eff_agent.as_str().into()),
                        ("event", eff_event.into()),
                        ("result", "spawned".into()),
                        ("worker_pid", child_pid.to_string()),
                        ("sid", eff_sid.unwrap_or_default()),
                    ];
                    if payload.fully_idle == Some(false) {
                        fields.push(("fully_idle", "false".into()));
                    }
                    append_log(&log_path, &fields);
                }
                Err(e) => {
                    append_log(
                        &log_path,
                        &[
                            ("mode", "stdin".into()),
                            ("agent", eff_agent.as_str().into()),
                            ("result", "spawn-failed".into()),
                            ("error", e.to_string()),
                        ],
                    );
                }
            }
            emit_hook_stdout_ok();
            0 // 永远返回 0 并输出 {}，绝不阻断三端 Agent 对话完成或退出
        }
        HeadlessCmd::ExportWorker {
            transcript_path,
            user_data,
            session,
            reason,
            agent,
            cwd,
            event,
        } => {
            let ud = user_data.unwrap_or_else(resolve_user_data_dir);
            run_worker(WorkerArgs {
                transcript_path: transcript_path.as_deref(),
                user_data: &ud,
                session: session.as_deref(),
                reason: reason.as_deref(),
                agent: agent.as_deref(),
                cwd: cwd.as_deref(),
                event: event.as_deref(),
            })
            .await
        }
        HeadlessCmd::ExportTarget { target, user_data } => {
            let ud = user_data.unwrap_or_else(resolve_user_data_dir);
            let source_path = if target.to_lowercase().ends_with(".jsonl") {
                Some(PathBuf::from(&target))
            } else {
                list_sessions()
                    .into_iter()
                    .find(|s| s.session_id == target)
                    .map(|s| s.path)
            };

            let outcome = match source_path {
                Some(p) => {
                    export_session(ExportArgs {
                        source_jsonl: p,
                        history_root: get_library_root_for(&ud),
                        user_data: Some(ud),
                        title_mode: TitleMode::Llm,
                        use_title_lock: true,
                        on_log: None,
                    })
                    .await
                }
                None => ExportOutcome {
                    ok: false,
                    dir: None,
                    meta: None,
                    reason: Some(format!("未找到会话: {target}")),
                    skipped: None,
                    unchanged: None,
                    title_source: None,
                    titled: None,
                },
            };

            if let Ok(line) = serde_json::to_string(&outcome) {
                let mut stdout = std::io::stdout();
                let _ = writeln!(stdout, "{line}");
                let _ = stdout.flush();
            }
            if outcome.ok || outcome.skipped.unwrap_or(false) {
                0
            } else {
                1
            }
        }
        HeadlessCmd::Maintain {
            dry_run,
            confirm,
            limit,
            user_data,
        } => {
            let ud = user_data.unwrap_or_else(resolve_user_data_dir);
            let root = get_library_root_for(&ud);
            let report = run_library_maintain(
                &root,
                MaintainOptions {
                    dry_run,
                    confirm,
                    limit,
                    user_data: Some(ud),
                },
            )
            .await;
            if let Ok(pretty) = serde_json::to_string_pretty(&report) {
                let mut stdout = std::io::stdout();
                let _ = writeln!(stdout, "{pretty}");
                let _ = stdout.flush();
            }
            0
        }
        HeadlessCmd::HookStatus { user_data } => {
            let ud = user_data.unwrap_or_else(resolve_user_data_dir);
            let paths = HookPaths::default_paths();
            let is_packaged =
                self_exec.to_string_lossy().contains(".app/") || !cfg!(debug_assertions);
            let st = get_hook_status_all(&paths, self_exec, &ud, is_packaged);
            if let Ok(pretty) = serde_json::to_string_pretty(&st) {
                let mut stdout = std::io::stdout();
                let _ = writeln!(stdout, "{pretty}");
                let _ = stdout.flush();
            }
            0
        }
        HeadlessCmd::InstallHooks {
            target,
            replace_python,
            user_data,
        } => {
            let ud = user_data.unwrap_or_else(resolve_user_data_dir);
            let paths = HookPaths::default_paths();
            let is_packaged =
                self_exec.to_string_lossy().contains(".app/") || !cfg!(debug_assertions);
            match install_hooks(&paths, target, self_exec, &ud, is_packaged, replace_python).await {
                Ok(st) => {
                    if let Ok(pretty) = serde_json::to_string_pretty(&st) {
                        let mut stdout = std::io::stdout();
                        let _ = writeln!(stdout, "{pretty}");
                        let _ = stdout.flush();
                    }
                    0
                }
                Err(e) => {
                    eprintln!("安装钩子失败：{e}");
                    1
                }
            }
        }
        HeadlessCmd::UninstallHooks { target, user_data } => {
            let ud = user_data.unwrap_or_else(resolve_user_data_dir);
            let paths = HookPaths::default_paths();
            let is_packaged =
                self_exec.to_string_lossy().contains(".app/") || !cfg!(debug_assertions);
            match uninstall_hooks(&paths, target, self_exec, &ud, is_packaged).await {
                Ok(st) => {
                    if let Ok(pretty) = serde_json::to_string_pretty(&st) {
                        let mut stdout = std::io::stdout();
                        let _ = writeln!(stdout, "{pretty}");
                        let _ = stdout.flush();
                    }
                    0
                }
                Err(e) => {
                    eprintln!("卸载钩子失败：{e}");
                    1
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_headless_flags_in_precedence_order() {
        let a = vec![
            "chatark".into(),
            "--export-stdin".into(),
            "--agent".into(),
            "agy".into(),
            "--user-data".into(),
            "/tmp/ud".into(),
            "--no-detach".into(),
        ];
        assert_eq!(
            parse_headless_args(&a),
            Some(HeadlessCmd::ExportStdin {
                user_data: Some(PathBuf::from("/tmp/ud")),
                session: None,
                reason: None,
                agent: Some("agy".into()),
                no_detach: true,
            })
        );

        let b = vec!["chatark".into(), "--export-worker".into()];
        assert_eq!(parse_headless_args(&b), None);

        let c = vec![
            "chatark".into(),
            "--library-maintain".into(),
            "--dry-run".into(),
            "--limit".into(),
            "20".into(),
        ];
        assert_eq!(
            parse_headless_args(&c),
            Some(HeadlessCmd::Maintain {
                dry_run: true,
                confirm: false,
                limit: Some(20),
                user_data: None,
            })
        );

        let d = vec!["chatark".into(), "--install-hooks".into(), "codex".into()];
        assert_eq!(
            parse_headless_args(&d),
            Some(HeadlessCmd::InstallHooks {
                target: HookTarget::Codex,
                replace_python: false,
                user_data: None,
            })
        );
    }

    #[test]
    fn picks_real_project_cwd_skipping_agents_folder() {
        let ws = vec![
            "/Users/tester/work/.agents".to_string(),
            "/Users/tester/work/chatark".to_string(),
        ];
        assert_eq!(
            pick_project_cwd(Some("/Users/tester/work/.agents"), Some(&ws)),
            Some("/Users/tester/work/chatark".to_string())
        );
        assert_eq!(
            pick_project_cwd(Some("/"), Some(&ws)),
            Some("/Users/tester/work/chatark".to_string())
        );
        assert_eq!(
            pick_project_cwd(
                Some("/private/var/folders/7j/abc/T/oil-agy-title-ps_it3xe"),
                None
            ),
            None
        );
        assert_eq!(pick_project_cwd(Some("/tmp"), None), None);
        assert!(payload_points_to_internal_temp(
            Some("/private/var/folders/7j/abc/T/oil-agy-title-ps_it3xe"),
            None
        ));
        assert!(!payload_points_to_internal_temp(
            Some("/Users/tester/work/chatark"),
            Some(&ws)
        ));
    }
}
