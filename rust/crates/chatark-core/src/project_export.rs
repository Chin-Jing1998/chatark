//! 项目内会话归档服务（Claude Code / Codex / Antigravity 三端，署名 Chin_Jing1998，北京时间）。

use crate::error::{CoreError, CoreResult};
use crate::exporter::{engine, export_session, gate, jsonl_parser, timeutil, titlegen, writer};
use chatark_shared::{
    SourceClient, TitleSourceKind, FILE_DATA_JS, FILE_HTML, FILE_JSONL, FILE_MD, FILE_META,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub const PROJECT_ARCHIVE_DIR: &str = "claude code对话记录";
pub const CODEX_PROJECT_ARCHIVE_DIR: &str = "codex对话记录";
pub const AGY_PROJECT_ARCHIVE_DIR: &str = "agy对话记录";
const AUTHOR: &str = "Chin_Jing1998";
const FIVE_FILES: [&str; 5] = [FILE_MD, FILE_HTML, FILE_DATA_JS, FILE_META, FILE_JSONL];

pub fn project_archive_dir_name(client: SourceClient) -> &'static str {
    match client {
        SourceClient::Claude => PROJECT_ARCHIVE_DIR,
        SourceClient::Codex => CODEX_PROJECT_ARCHIVE_DIR,
        SourceClient::Agy => AGY_PROJECT_ARCHIVE_DIR,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectExportInput {
    pub hook_event_name: String,
    pub session_id: String,
    pub transcript_path: String,
    pub cwd: String,
}

#[derive(Debug, Clone, Default)]
pub struct ProjectExportOptions<'a> {
    pub project_dir: Option<&'a str>,
    pub preferred_title: Option<&'a str>,
    pub central_library_root: Option<&'a Path>,
    pub source_override: Option<SourceClient>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectExportResult {
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dir: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_client: Option<SourceClient>,
}

fn sha256_file(path: &Path) -> CoreResult<String> {
    let mut f = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn ensure_real_directory(dir: &Path) -> CoreResult<()> {
    match fs::create_dir(dir) {
        Ok(()) => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(CoreError::Io(e)),
    }
    let meta = fs::symlink_metadata(dir)?;
    if !meta.is_dir() || meta.file_type().is_symlink() {
        return Err(CoreError::InvalidInput(format!(
            "归档位置不是独立目录：{}",
            dir.display()
        )));
    }
    Ok(())
}

const EXCLUDED_TEMP_PREFIXES: [&str; 4] = [
    "oil-agy-title-",
    ".oil-agy-title-",
    "oil-codex-title-",
    "chatark-titlegen-",
];

fn is_bare_temp_root(path: &Path) -> bool {
    let norm = path.to_string_lossy().replace('\\', "/");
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

pub fn is_internal_temp_project_dir(path: &Path) -> bool {
    path.components().any(|c| {
        c.as_os_str().to_str().is_some_and(|name| {
            EXCLUDED_TEMP_PREFIXES
                .iter()
                .any(|prefix| name.starts_with(prefix))
        })
    })
}

fn is_agents_config_dir(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| matches!(n, ".agents" | ".agent" | "_agents" | "_agent"))
}

fn is_excluded_project_dir(path: &Path) -> bool {
    is_agents_config_dir(path) || is_internal_temp_project_dir(path) || is_bare_temp_root(path)
}

/// 将单次会话归档至 `<projectDir>/{claude code对话记录|codex对话记录|agy对话记录}/<目录>/`。
pub async fn export_project_session(
    input: &ProjectExportInput,
    project_dir: Option<&str>,
) -> CoreResult<ProjectExportResult> {
    export_project_session_with_options(
        input,
        ProjectExportOptions {
            project_dir,
            ..Default::default()
        },
    )
    .await
}

/// 带完整选项（优先标题、集中库防碰撞、显式来源）的项目内会话归档。
pub async fn export_project_session_with_options(
    input: &ProjectExportInput,
    opts: ProjectExportOptions<'_>,
) -> CoreResult<ProjectExportResult> {
    if !matches!(input.hook_event_name.as_str(), "" | "SessionEnd" | "Stop") {
        return Ok(ProjectExportResult {
            status: "skipped".into(),
            dir: None,
            reason: Some("非对话完成或会话结束事件".into()),
            source_client: None,
        });
    }
    let transcript_path = Path::new(&input.transcript_path);
    if input.session_id.is_empty()
        || !transcript_path.is_absolute()
        || !input
            .transcript_path
            .to_ascii_lowercase()
            .ends_with(".jsonl")
    {
        return Err(CoreError::InvalidInput("会话标识或转录路径无效".into()));
    }

    let parsed = jsonl_parser::read_all(transcript_path).await?;
    if !gate::should_export(&parsed) {
        return Ok(ProjectExportResult {
            status: "skipped".into(),
            dir: None,
            reason: Some("无完整的用户提问与助手响应".into()),
            source_client: Some(opts.source_override.unwrap_or(parsed.source_client)),
        });
    }

    let source_client = opts.source_override.unwrap_or(parsed.source_client);
    let archive_dir_name = project_archive_dir_name(source_client);

    let mut conv =
        engine::build_from_records(&parsed.records, Some(parsed.stats), &input.transcript_path);
    if !conv.session_id.is_empty() && conv.session_id != input.session_id {
        return Err(CoreError::InvalidInput(
            "Hook 与转录的会话标识不一致".into(),
        ));
    }
    conv.session_id = input.session_id.clone();

    if let Some(reason) = export_session::skip_reason(&conv) {
        return Ok(ProjectExportResult {
            status: "skipped".into(),
            dir: None,
            reason: Some(reason.into()),
            source_client: Some(source_client),
        });
    }

    let preferred_title = opts
        .preferred_title
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let explicit_temp_only = opts
        .project_dir
        .is_some_and(|s| is_internal_temp_project_dir(Path::new(s)))
        || (!input.cwd.is_empty() && is_internal_temp_project_dir(Path::new(&input.cwd)));
    if explicit_temp_only {
        return Ok(ProjectExportResult {
            status: "skipped".into(),
            dir: None,
            reason: Some("内部临时工具目录不执行项目归档".into()),
            source_client: Some(source_client),
        });
    }

    let project_str = opts
        .project_dir
        .filter(|s| !s.is_empty() && !is_excluded_project_dir(Path::new(s)))
        .or_else(|| {
            (!input.cwd.is_empty() && !is_excluded_project_dir(Path::new(&input.cwd)))
                .then_some(input.cwd.as_str())
        })
        .or_else(|| {
            (!conv.cwd.is_empty() && !is_excluded_project_dir(Path::new(&conv.cwd)))
                .then_some(conv.cwd.as_str())
        })
        .ok_or_else(|| CoreError::NotFound("会话所属项目目录不存在".into()))?;

    let project_path = Path::new(project_str);
    if !project_path.is_absolute() || !project_path.is_dir() {
        return Err(CoreError::NotFound("会话所属项目目录不存在".into()));
    }

    let real_project = fs::canonicalize(project_path)?;
    if real_project.parent().is_none() || is_excluded_project_dir(&real_project) {
        return Ok(ProjectExportResult {
            status: "skipped".into(),
            dir: None,
            reason: Some("系统根目录或临时工具目录不执行项目归档".into()),
            source_client: Some(source_client),
        });
    }
    if conv.cwd.is_empty() {
        conv.cwd = real_project.to_string_lossy().into_owned();
    }

    let root = real_project.join(archive_dir_name);
    if let Some(central) = opts.central_library_root {
        let central_canon = fs::canonicalize(central).unwrap_or_else(|_| central.to_path_buf());
        let root_canon = fs::canonicalize(&root).unwrap_or_else(|_| root.clone());
        if root_canon == central_canon {
            return Ok(ProjectExportResult {
                status: "skipped".into(),
                dir: None,
                reason: Some("项目归档目录与集中历史库根路径重合，已由集中库保存".into()),
                source_client: Some(source_client),
            });
        }
    }

    ensure_real_directory(&root)?;

    // 首次创建 .gitignore，已有则保持原样
    let gi_path = root.join(".gitignore");
    if let Ok(mut f) = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&gi_path)
    {
        let _ = f.write_all(b"*\n!.gitignore\n");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&gi_path, fs::Permissions::from_mode(0o600));
        }
    }

    // 复用同 sessionId 的既有目录
    let mut target: Option<PathBuf> = None;
    if let Ok(rd) = fs::read_dir(&root) {
        for ent in rd.flatten() {
            if !ent.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                continue;
            }
            let cand = ent.path();
            if let Some(m) = writer::read_existing_meta(&cand).await {
                if m.session_id.as_deref() == Some(conv.session_id.as_str()) {
                    target = Some(cand);
                    break;
                }
            }
        }
    }

    // 新建目录前优先采用已解析标题，使目录名与内容标题保持一致
    if target.is_none() {
        if let Some(pt) = preferred_title {
            conv.title = pt.to_string();
        }
    }

    let target = match target {
        Some(t) => t,
        None => {
            let base = writer::folder_name(&conv);
            let first = root.join(&base);
            if fs::symlink_metadata(&first).is_ok() {
                let mut h = Sha256::new();
                h.update(conv.session_id.as_bytes());
                let digest8 = &hex::encode(h.finalize())[..8];
                let prefix = base.rsplit_once('_').map(|(p, _)| p).unwrap_or(&base);
                root.join(format!("{prefix}_{digest8}"))
            } else {
                first
            }
        }
    };

    ensure_real_directory(&target)?;
    let previous = writer::read_existing_meta(&target).await;
    if let Some(ref prev) = previous {
        if prev.session_id.as_deref() != Some(conv.session_id.as_str()) {
            return Err(CoreError::Conflict("归档目录已属于另一会话".into()));
        }
    }

    let source_hash = sha256_file(transcript_path)?;
    if let Some(ref prev) = previous {
        let prev_sha = prev.extra.get("sourceSha256").and_then(|v| v.as_str());
        if prev_sha == Some(source_hash.as_str()) {
            let all_exist = FIVE_FILES.iter().all(|name| {
                fs::symlink_metadata(target.join(name))
                    .map(|m| m.is_file())
                    .unwrap_or(false)
            });
            if all_exist
                && sha256_file(&target.join(FILE_JSONL)).ok().as_deref()
                    == Some(source_hash.as_str())
            {
                return Ok(ProjectExportResult {
                    status: "unchanged".into(),
                    dir: Some(target.to_string_lossy().into_owned()),
                    reason: None,
                    source_client: Some(source_client),
                });
            }
        }
    }

    if let Some(prev_title) = previous.as_ref().and_then(|p| p.title.clone()) {
        if let Some(pt) = preferred_title {
            if titlegen::is_fallback_allowed(Some(&prev_title)) {
                conv.title = pt.to_string();
            } else {
                conv.title = prev_title;
            }
        } else {
            conv.title = prev_title;
        }
    } else if let Some(pt) = preferred_title {
        conv.title = pt.to_string();
    }

    let revised_at = timeutil::now_iso_beijing();
    let mut arts = engine::text_artifacts(&conv, false);
    arts.md = format!(
        "---\nauthor: {AUTHOR}\nlast_modified_by: {AUTHOR}\nrevised_at: \"{revised_at}\"\n---\n\n{}",
        arts.md
    );
    arts.html = arts.html.replacen(
        "<head>",
        &format!(
            "<head>\n<meta name=\"author\" content=\"{AUTHOR}\">\n<meta name=\"last-modified-by\" content=\"{AUTHOR}\">\n<meta name=\"revised-at\" content=\"{revised_at}\">"
        ),
        1,
    );
    arts.data_js = format!(
        "// 作者：{AUTHOR}；修订时间：{revised_at}\n{}",
        arts.data_js
    );

    let title_source = previous
        .as_ref()
        .and_then(|p| p.title_source)
        .unwrap_or_else(|| {
            if preferred_title.is_some() {
                TitleSourceKind::Llm
            } else {
                TitleSourceKind::Local
            }
        });
    let mut write_res = writer::write_export(
        &conv,
        &arts,
        &target,
        Some(transcript_path),
        false,
        title_source,
    )?;

    if sha256_file(&target.join(FILE_JSONL))? != source_hash {
        return Err(CoreError::Conflict(
            "转录在导出期间变化，请重新导出该会话".into(),
        ));
    }

    write_res.meta.exported_at = Some(revised_at.clone());
    write_res.meta.source_client = Some(source_client);
    write_res.meta.extra.insert("author".into(), json!(AUTHOR));
    write_res.meta.extra.insert("creator".into(), json!(AUTHOR));
    write_res
        .meta
        .extra
        .insert("lastModifiedBy".into(), json!(AUTHOR));
    write_res
        .meta
        .extra
        .insert("revisedAt".into(), json!(revised_at));
    write_res
        .meta
        .extra
        .insert("sourceSha256".into(), json!(source_hash));
    write_res.meta.extra.insert(
        "projectDir".into(),
        json!(real_project.to_string_lossy().into_owned()),
    );

    let meta_json = serde_json::to_string_pretty(&write_res.meta)
        .map_err(|e| CoreError::Parse(e.to_string()))?
        + "\n";
    let tmp = target.join(format!(".meta.{}.tmp", std::process::id()));
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(meta_json.as_bytes())?;
        f.sync_all()?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }
    fs::rename(&tmp, target.join(FILE_META))?;

    Ok(ProjectExportResult {
        status: "written".into(),
        dir: Some(target.to_string_lossy().into_owned()),
        reason: None,
        source_client: Some(source_client),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn exports_three_agents_on_stop_and_dedups_second_run() {
        let tmp = tempfile::tempdir().unwrap();
        let proj = tmp.path().join("demo-proj");
        fs::create_dir_all(&proj).unwrap();

        // 1. Claude Code (Stop 事件)
        let cc_jsonl = tmp.path().join("cc.jsonl");
        fs::write(
            &cc_jsonl,
            concat!(
                r#"{"type":"user","sessionId":"cc-12345678","cwd":"/tmp","timestamp":"2026-12-19T02:00:00Z","message":{"role":"user","content":"帮我实现项目导出"}}"#,
                "\n",
                r#"{"type":"assistant","sessionId":"cc-12345678","timestamp":"2026-12-19T02:00:05Z","message":{"role":"assistant","model":"claude-sonnet-4-6","content":[{"type":"text","text":"已完成实现。"}]}}"#,
                "\n"
            ),
        )
        .unwrap();
        let cc_in = ProjectExportInput {
            hook_event_name: "Stop".into(),
            session_id: "cc-12345678".into(),
            transcript_path: cc_jsonl.to_string_lossy().into_owned(),
            cwd: proj.to_string_lossy().into_owned(),
        };
        let r1 = export_project_session_with_options(
            &cc_in,
            ProjectExportOptions {
                project_dir: Some(proj.to_str().unwrap()),
                preferred_title: Some("项目自动导出实现"),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(r1.status, "written");
        assert_eq!(r1.source_client, Some(SourceClient::Claude));
        assert!(r1.dir.as_deref().unwrap().contains(PROJECT_ARCHIVE_DIR));

        let r2 = export_project_session(&cc_in, Some(proj.to_str().unwrap()))
            .await
            .unwrap();
        assert_eq!(r2.status, "unchanged");

        // 2. AGY (Stop 事件)
        let agy_jsonl = tmp.path().join("transcript.jsonl");
        fs::write(
            &agy_jsonl,
            concat!(
                r#"{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","created_at":"2026-12-19T03:00:00Z","content":"<USER_REQUEST>\n配置 AGY 自动导出\n</USER_REQUEST>"}"#,
                "\n",
                r#"{"step_index":1,"source":"MODEL","type":"PLANNER_RESPONSE","created_at":"2026-12-19T03:00:04Z","model":"gemini-4-neon","content":"已配置 AGY 钩子。"}"#,
                "\n"
            ),
        )
        .unwrap();
        let agy_in = ProjectExportInput {
            hook_event_name: "Stop".into(),
            session_id: "agy-87654321".into(),
            transcript_path: agy_jsonl.to_string_lossy().into_owned(),
            cwd: proj.to_string_lossy().into_owned(),
        };
        let r3 = export_project_session_with_options(
            &agy_in,
            ProjectExportOptions {
                project_dir: Some(proj.to_str().unwrap()),
                preferred_title: Some("AGY 三端钩子配置"),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(r3.status, "written");
        assert_eq!(r3.source_client, Some(SourceClient::Agy));
        assert!(r3.dir.as_deref().unwrap().contains(AGY_PROJECT_ARCHIVE_DIR));
        assert!(proj
            .join(AGY_PROJECT_ARCHIVE_DIR)
            .join(".gitignore")
            .is_file());

        // 3. 防集中库根路径碰撞
        let central = proj.join(PROJECT_ARCHIVE_DIR);
        let r4 = export_project_session_with_options(
            &cc_in,
            ProjectExportOptions {
                project_dir: Some(proj.to_str().unwrap()),
                central_library_root: Some(&central),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert_eq!(r4.status, "skipped");
    }

    #[tokio::test]
    async fn skips_internal_title_editor_prompts_and_temp_dirs() {
        let tmp = tempfile::tempdir().unwrap();
        let proj = tmp.path().join("real-proj");
        let title_tmp_dir = tmp.path().join("oil-agy-title-abc123");
        fs::create_dir_all(&proj).unwrap();
        fs::create_dir_all(&title_tmp_dir).unwrap();

        // 1. 内部标题生成提示词即使 cwd 为正常项目目录也必须跳过
        let polluted_jsonl = tmp.path().join("polluted.jsonl");
        fs::write(
            &polluted_jsonl,
            concat!(
                r#"{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","created_at":"2026-12-19T05:09:07Z","content":"你是 Antigravity 会话标题编辑器。只依据输入 JSON 返回 JSON，不调用任何工具。"}"#,
                "\n",
                r#"{"step_index":1,"source":"MODEL","type":"PLANNER_RESPONSE","created_at":"2026-12-19T05:09:13Z","model":"gemini-flash","content":"{\"action\":\"keep\"}"}"#,
                "\n"
            ),
        )
        .unwrap();
        let polluted_in = ProjectExportInput {
            hook_event_name: "Stop".into(),
            session_id: "agy-titlegen-01".into(),
            transcript_path: polluted_jsonl.to_string_lossy().into_owned(),
            cwd: proj.to_string_lossy().into_owned(),
        };
        let r1 = export_project_session(&polluted_in, Some(proj.to_str().unwrap()))
            .await
            .unwrap();
        assert_eq!(r1.status, "skipped");
        assert!(!proj.join(AGY_PROJECT_ARCHIVE_DIR).exists());

        // 2. 内部临时工具目录（oil-agy-title-*）即使内容正常也必须跳过
        let normal_jsonl = tmp.path().join("normal.jsonl");
        fs::write(
            &normal_jsonl,
            concat!(
                r#"{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","created_at":"2026-12-19T05:10:00Z","content":"测试临时目录过滤"}"#,
                "\n",
                r#"{"step_index":1,"source":"MODEL","type":"PLANNER_RESPONSE","created_at":"2026-12-19T05:10:02Z","model":"gemini-flash","content":"收到"}"#,
                "\n"
            ),
        )
        .unwrap();
        let temp_in = ProjectExportInput {
            hook_event_name: "Stop".into(),
            session_id: "agy-temp-02".into(),
            transcript_path: normal_jsonl.to_string_lossy().into_owned(),
            cwd: title_tmp_dir.to_string_lossy().into_owned(),
        };
        let r2 = export_project_session(&temp_in, Some(title_tmp_dir.to_str().unwrap()))
            .await
            .unwrap();
        assert_eq!(r2.status, "skipped");
        assert!(!title_tmp_dir.join(AGY_PROJECT_ARCHIVE_DIR).exists());
    }
}
