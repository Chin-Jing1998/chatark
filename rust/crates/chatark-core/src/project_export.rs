//! 项目内会话归档服务（Claude Code / Codex 双端，署名 Chin_Jing1998，北京时间）。

use crate::error::{CoreError, CoreResult};
use crate::exporter::{engine, gate, jsonl_parser, timeutil, writer};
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
const AUTHOR: &str = "Chin_Jing1998";
const FIVE_FILES: [&str; 5] = [FILE_MD, FILE_HTML, FILE_DATA_JS, FILE_META, FILE_JSONL];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectExportInput {
    pub hook_event_name: String,
    pub session_id: String,
    pub transcript_path: String,
    pub cwd: String,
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

/// 将单次会话归档至 `<projectDir>/{claude code对话记录|codex对话记录}/<目录>/`。
pub async fn export_project_session(
    input: &ProjectExportInput,
    project_dir: Option<&str>,
) -> CoreResult<ProjectExportResult> {
    if input.hook_event_name != "SessionEnd" {
        return Ok(ProjectExportResult {
            status: "skipped".into(),
            dir: None,
            reason: Some("非会话结束事件".into()),
            source_client: None,
        });
    }
    let transcript_path = Path::new(&input.transcript_path);
    if input.session_id.is_empty()
        || !transcript_path.is_absolute()
        || !input.transcript_path.ends_with(".jsonl")
    {
        return Err(CoreError::InvalidInput("会话标识或转录路径无效".into()));
    }

    let parsed = jsonl_parser::read_all(transcript_path).await?;
    if !gate::should_export(&parsed) {
        return Ok(ProjectExportResult {
            status: "skipped".into(),
            dir: None,
            reason: Some("无完整的用户提问与助手响应".into()),
            source_client: None,
        });
    }

    let source_client = parsed.source_client;
    let archive_dir_name = match source_client {
        SourceClient::Codex => CODEX_PROJECT_ARCHIVE_DIR,
        SourceClient::Claude | SourceClient::Agy => PROJECT_ARCHIVE_DIR,
    };

    let mut conv =
        engine::build_from_records(&parsed.records, Some(parsed.stats), &input.transcript_path);
    if !conv.session_id.is_empty() && conv.session_id != input.session_id {
        return Err(CoreError::InvalidInput(
            "Hook 与转录的会话标识不一致".into(),
        ));
    }
    conv.session_id = input.session_id.clone();

    let project_str = project_dir
        .filter(|s| !s.is_empty())
        .or_else(|| (!conv.cwd.is_empty()).then_some(conv.cwd.as_str()))
        .or_else(|| (!input.cwd.is_empty()).then_some(input.cwd.as_str()))
        .ok_or_else(|| CoreError::NotFound("会话所属项目目录不存在".into()))?;

    let project_path = Path::new(project_str);
    if !project_path.is_absolute() || !project_path.is_dir() {
        return Err(CoreError::NotFound("会话所属项目目录不存在".into()));
    }

    let real_project = fs::canonicalize(project_path)?;
    let root = real_project.join(archive_dir_name);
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
                    source_client: if source_client == SourceClient::Codex {
                        Some(SourceClient::Codex)
                    } else {
                        None
                    },
                });
            }
        }
    }

    if let Some(prev_title) = previous.as_ref().and_then(|p| p.title.clone()) {
        conv.title = prev_title;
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
        .unwrap_or(TitleSourceKind::Local);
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
    if source_client == SourceClient::Codex {
        write_res.meta.source_client = Some(SourceClient::Codex);
    }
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
        source_client: if source_client == SourceClient::Codex {
            Some(SourceClient::Codex)
        } else {
            None
        },
    })
}
