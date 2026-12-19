//! ChatArk 无头 CLI 调度器（供独立二进制 chatark-cli 与主桌面二进制早入口共用）。
//! 作者：Chin_Jing1998；修订日期：2026-12-18（北京时间）。

use chatark_core::app_paths::{auto_export_log_path, resolve_user_data_dir, session_lock_path};
use chatark_core::export_log::{append_log, rotate_if_large};
use chatark_core::exporter::export_session::{
    export_session, ExportArgs, ExportOutcome, TitleMode,
};
use chatark_core::exporter::session_locator::list_sessions;
use chatark_core::exporter::titlegen_env::TITLEGEN_ENV_MARK;
use chatark_core::fs::file_lock::{acquire_file_lock, release_file_lock};
use chatark_core::library_maintain::{run_library_maintain, MaintainOptions};
use chatark_core::migration::is_migration_locked;
use chatark_core::settings::get_library_root_for;
use serde::Deserialize;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tokio::io::AsyncReadExt;

const SESSION_LOCK_STALE_MS: i64 = 10 * 60 * 1000;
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
        no_detach: bool,
    },
    ExportWorker {
        transcript_path: PathBuf,
        user_data: Option<PathBuf>,
        session: Option<String>,
        reason: Option<String>,
    },
    ExportTarget {
        target: String,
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

/// 按原 cli.ts 精确优先级解析无头参数：
/// `--library-maintain` > `--export-stdin` > `--export-worker <path>` > `--export <target>`。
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
            no_detach: has_flag(argv, "--no-detach"),
        });
    }

    if has_flag(argv, "--export-worker") {
        let transcript = flag_value(argv, "--export-worker")?;
        return Some(HeadlessCmd::ExportWorker {
            transcript_path: PathBuf::from(transcript),
            user_data,
            session: flag_value(argv, "--session"),
            reason: flag_value(argv, "--reason"),
        });
    }

    if has_flag(argv, "--export") {
        let target = flag_value(argv, "--export")?;
        return Some(HeadlessCmd::ExportTarget { target, user_data });
    }

    None
}

#[derive(Debug, Deserialize)]
struct StdinPayload {
    transcript_path: Option<String>,
    session_id: Option<String>,
    reason: Option<String>,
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

fn spawn_detached_worker(
    self_exec: &Path,
    transcript_path: &Path,
    user_data: &Path,
    session: Option<&str>,
    reason: Option<&str>,
    log_path: &Path,
) -> std::io::Result<u32> {
    if let Some(parent) = log_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let out_file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)?;
    let err_file = out_file.try_clone()?;

    let mut cmd = Command::new(self_exec);
    cmd.arg("--export-worker")
        .arg(transcript_path)
        .arg("--user-data")
        .arg(user_data);
    if let Some(sid) = session.filter(|s| !s.is_empty()) {
        cmd.arg("--session").arg(sid);
    }
    if let Some(r) = reason.filter(|s| !s.is_empty()) {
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

async fn run_worker(
    transcript_path: &Path,
    user_data: &Path,
    session: Option<&str>,
    reason: Option<&str>,
) -> i32 {
    let started = Instant::now();
    let log_path = auto_export_log_path(user_data);
    let sid = session
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            transcript_path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "unknown".into())
        });

    let lock = session_lock_path(user_data, &sid);
    if !acquire_file_lock(&lock, SESSION_LOCK_STALE_MS) {
        append_log(
            &log_path,
            &[
                ("mode", "worker".into()),
                ("sid", sid),
                ("result", "skip-duplicate".into()),
            ],
        );
        return 0;
    }

    let history_root = get_library_root_for(user_data);
    let log_path_c = log_path.clone();
    let sid_c = sid.clone();
    let on_log = move |fields: &[(&str, String)]| {
        let mut all = vec![("mode", "worker-step".into()), ("sid", sid_c.clone())];
        all.extend_from_slice(fields);
        append_log(&log_path_c, &all);
    };

    let outcome = export_session(ExportArgs {
        source_jsonl: transcript_path.to_path_buf(),
        history_root,
        user_data: Some(user_data.to_path_buf()),
        title_mode: TitleMode::Llm,
        use_title_lock: true,
        on_log: Some(&on_log),
    })
    .await;

    release_file_lock(&lock);

    let result_tag = if outcome.ok {
        if outcome.unchanged.unwrap_or(false) {
            "unchanged"
        } else {
            "ok"
        }
    } else if outcome.skipped.unwrap_or(false) {
        "skipped"
    } else {
        "failed"
    };

    let mut summary = vec![
        ("mode", "worker".into()),
        ("sid", sid),
        ("result", result_tag.into()),
        ("ms", started.elapsed().as_millis().to_string()),
        (
            "titled",
            if outcome.titled.unwrap_or(false) {
                "1".into()
            } else {
                "0".into()
            },
        ),
    ];
    if let Some(ref d) = outcome.dir {
        summary.push(("dir", d.clone()));
    }
    if let Some(ref m) = outcome.meta {
        if let Some(ref t) = m.title {
            summary.push(("title", t.clone()));
        }
    }
    if let Some(ref r) = outcome.reason {
        summary.push(("reason", r.clone()));
    } else if let Some(r) = reason {
        summary.push(("hook_reason", r.to_string()));
    }
    append_log(&log_path, &summary);

    if outcome.ok || outcome.skipped.unwrap_or(false) {
        0
    } else {
        1
    }
}

/// 执行无头命令并返回标准退出码。
pub async fn run_headless_cli(cmd: HeadlessCmd, self_exec: &Path) -> i32 {
    match cmd {
        HeadlessCmd::ExportStdin {
            user_data,
            session,
            reason,
            no_detach,
        } => {
            let ud = user_data.unwrap_or_else(resolve_user_data_dir);
            let log_path = auto_export_log_path(&ud);

            if std::env::var_os(TITLEGEN_ENV_MARK).is_some() {
                append_log(
                    &log_path,
                    &[("mode", "stdin".into()), ("result", "skip-titlegen".into())],
                );
                return 0;
            }

            let raw = match read_stdin_bounded().await {
                Ok(b) => b,
                Err(code) => {
                    append_log(
                        &log_path,
                        &[("mode", "stdin".into()), ("result", code.into())],
                    );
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
                    return 0;
                }
            };

            let Some(tp_str) = payload.transcript_path.as_deref().filter(|s| !s.is_empty()) else {
                append_log(
                    &log_path,
                    &[("mode", "stdin".into()), ("result", "missing-path".into())],
                );
                return 0;
            };
            let tp = Path::new(tp_str);
            let is_jsonl = tp
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("jsonl"));
            if !is_jsonl || !tp.is_file() {
                append_log(
                    &log_path,
                    &[
                        ("mode", "stdin".into()),
                        ("result", "invalid-path".into()),
                        ("path", tp_str.into()),
                    ],
                );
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
                return 0;
            }

            rotate_if_large(&log_path);

            let eff_sid = payload.session_id.or(session);
            let eff_reason = payload.reason.or(reason);

            if no_detach || std::env::var_os("APPIMAGE").is_some() {
                let _ = run_worker(tp, &ud, eff_sid.as_deref(), eff_reason.as_deref()).await;
                return 0;
            }

            match spawn_detached_worker(
                self_exec,
                tp,
                &ud,
                eff_sid.as_deref(),
                eff_reason.as_deref(),
                &log_path,
            ) {
                Ok(child_pid) => {
                    append_log(
                        &log_path,
                        &[
                            ("mode", "stdin".into()),
                            ("result", "spawned".into()),
                            ("worker_pid", child_pid.to_string()),
                            ("sid", eff_sid.unwrap_or_default()),
                        ],
                    );
                }
                Err(e) => {
                    append_log(
                        &log_path,
                        &[
                            ("mode", "stdin".into()),
                            ("result", "spawn-failed".into()),
                            ("error", e.to_string()),
                        ],
                    );
                }
            }
            0 // 永远返回 0，绝不阻断 Claude Code 会话退出
        }
        HeadlessCmd::ExportWorker {
            transcript_path,
            user_data,
            session,
            reason,
        } => {
            let ud = user_data.unwrap_or_else(resolve_user_data_dir);
            run_worker(&transcript_path, &ud, session.as_deref(), reason.as_deref()).await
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
    }
}
