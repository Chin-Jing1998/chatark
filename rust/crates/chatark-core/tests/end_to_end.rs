//! 端到端集成测试：双端导出（Claude Code / Codex）、项目归档、全生命周期库操作与 convo:// 协议安全边界。
//! 作者：Chin_Jing1998；修订日期：2026-12-19（北京时间）。

use chatark_core::exporter::export_session::{export_session, ExportArgs, TitleMode};
use chatark_core::library::LibraryService;
use chatark_core::project_export::{
    export_project_session, ProjectExportInput, CODEX_PROJECT_ARCHIVE_DIR, PROJECT_ARCHIVE_DIR,
};
use chatark_core::protocol::handler::handle_convo_request;
use chatark_core::protocol::theme_state::ThemeState;
use chatark_shared::{
    file_viewer_url_for_platform, viewer_url_for_platform, MetaJson, OrgMetaPatch, SourceClient,
    ThemeMode, FILE_DATA_JS, FILE_HTML, FILE_JSONL, FILE_MD, FILE_META,
};
use std::fs;
use std::path::Path;
use tempfile::tempdir;

fn write_claude_fixture(path: &Path, session_id: &str, cwd: &str) {
    let cwd_json = serde_json::to_string(cwd).unwrap();
    let lines = [
        format!(
            r#"{{"type":"user","uuid":"u1","sessionId":"{session_id}","cwd":{cwd_json},"gitBranch":"main","timestamp":"2026-12-18T08:00:00.000Z","message":{{"role":"user","content":"请帮我把 Rust 项目中的异步文件监控加上防抖与路径安全校验 <script>alert(1)</script>"}}}}"#
        ),
        format!(
            r#"{{"type":"assistant","uuid":"a1","sessionId":"{session_id}","cwd":{cwd_json},"timestamp":"2026-12-18T08:00:05.000Z","message":{{"role":"assistant","model":"claude-sonnet-4-5","content":[{{"type":"thinking","thinking":"先读取 watcher 实现并检查防抖参数"}},{{"type":"tool_use","id":"t1","name":"Read","input":{{"file_path":"{cwd}/src/watch.rs"}}}}]}}}}"#
        ),
        format!(
            r#"{{"type":"user","uuid":"u2","sessionId":"{session_id}","cwd":{cwd_json},"timestamp":"2026-12-18T08:00:06.000Z","message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"t1","content":"fn watch() {{}}","is_error":false}}]}}}}"#
        ),
        format!(
            r#"{{"type":"assistant","uuid":"a2","sessionId":"{session_id}","cwd":{cwd_json},"timestamp":"2026-12-18T08:00:12.000Z","message":{{"role":"assistant","model":"claude-sonnet-4-5","content":[{{"type":"text","text":"已完成防抖（400ms）与相对路径点文件过滤，并补充了单元测试。"}}]}}}}"#
        ),
    ];
    fs::write(path, lines.join("\n") + "\n").unwrap();
}

fn write_codex_fixture(path: &Path, session_id: &str, cwd: &str) {
    let cwd_json = serde_json::to_string(cwd).unwrap();
    let lines = [
        format!(
            r#"{{"timestamp":"2026-12-18T09:10:00.000Z","type":"session_meta","payload":{{"id":"{session_id}","cwd":{cwd_json},"git":{{"branch":"feat/rust"}}}}}}"#
        ),
        format!(
            r#"{{"timestamp":"2026-12-18T09:10:00.500Z","type":"turn_context","payload":{{"cwd":{cwd_json},"model":"gpt-5.4"}}}}"#
        ),
        r#"{"timestamp":"2026-12-18T09:10:01.000Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"请排查 Tauri 自定义协议在 Windows 下的主机路由差异"}]}}"#.to_string(),
        r#"{"timestamp":"2026-12-18T09:10:03.000Z","type":"response_item","payload":{"type":"reasoning","summary":[{"text":"核对 WebView2 协议 URL 形式"}]}}"#.to_string(),
        r#"{"timestamp":"2026-12-18T09:10:04.000Z","type":"response_item","payload":{"type":"function_call","name":"exec_command","call_id":"call_1","arguments":"{\"cmd\":\"cargo test\"}"}}"#.to_string(),
        r#"{"timestamp":"2026-12-18T09:10:05.000Z","type":"response_item","payload":{"type":"function_call_output","call_id":"call_1","output":"test result: ok. 14 passed"}}"#.to_string(),
        r#"{"timestamp":"2026-12-18T09:10:08.000Z","type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Windows WebView2 需使用 http://convo.localhost/c/<host>/<file> 路由并复用同一路径校验函数。"}]}}"#.to_string(),
    ];
    fs::write(path, lines.join("\n") + "\n").unwrap();
}

#[tokio::test]
async fn claude_and_codex_full_export_and_idempotency() {
    let tmp = tempdir().unwrap();
    let project_dir = tmp.path().join("demo-project");
    let history_root = tmp.path().join("history");
    let user_data = tmp.path().join("user_data");
    fs::create_dir_all(&project_dir).unwrap();
    fs::create_dir_all(&history_root).unwrap();
    fs::create_dir_all(&user_data).unwrap();

    // 1. Claude Code 导出
    let claude_jsonl = tmp.path().join("claude-session.jsonl");
    write_claude_fixture(
        &claude_jsonl,
        "11111111-2222-3333-4444-555555555555",
        &project_dir.to_string_lossy(),
    );

    let out1 = export_session(ExportArgs {
        source_jsonl: claude_jsonl.clone(),
        history_root: history_root.clone(),
        user_data: Some(user_data.clone()),
        title_mode: TitleMode::Existing,
        use_title_lock: false,
        on_log: None,
    })
    .await;
    assert!(out1.ok, "Claude 导出失败：{:?}", out1.reason);
    let dir1 = Path::new(out1.dir.as_deref().unwrap());
    for name in [FILE_MD, FILE_HTML, FILE_DATA_JS, FILE_META, FILE_JSONL] {
        assert!(dir1.join(name).is_file(), "缺少导出文件：{name}");
    }
    let data_js = fs::read_to_string(dir1.join(FILE_DATA_JS)).unwrap();
    assert!(data_js.starts_with("window.CONVERSATION = "));
    assert!(
        !data_js.contains("<script>"),
        "data.js 中应转义 < 为 \\u003c 防止标签逃逸"
    );
    assert!(data_js.contains("\\u003cscript>"));

    // 再次导出同文件应命中 unchanged 快速路径
    let out1_again = export_session(ExportArgs {
        source_jsonl: claude_jsonl.clone(),
        history_root: history_root.clone(),
        user_data: Some(user_data.clone()),
        title_mode: TitleMode::Existing,
        use_title_lock: false,
        on_log: None,
    })
    .await;
    assert!(out1_again.ok);
    assert_eq!(out1_again.unchanged, Some(true));

    // 2. Codex 导出
    let codex_jsonl = tmp.path().join("rollout-2026-12-18-codex.jsonl");
    write_codex_fixture(
        &codex_jsonl,
        "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee",
        &project_dir.to_string_lossy(),
    );
    let out2 = export_session(ExportArgs {
        source_jsonl: codex_jsonl.clone(),
        history_root: history_root.clone(),
        user_data: Some(user_data.clone()),
        title_mode: TitleMode::Existing,
        use_title_lock: false,
        on_log: None,
    })
    .await;
    assert!(out2.ok, "Codex 导出失败：{:?}", out2.reason);
    let dir2 = Path::new(out2.dir.as_deref().unwrap());
    let meta2: MetaJson =
        serde_json::from_str(&fs::read_to_string(dir2.join(FILE_META)).unwrap()).unwrap();
    assert_eq!(meta2.model.as_deref(), Some("gpt-5.4"));
    assert_eq!(meta2.git_branch.as_deref(), Some("feat/rust"));
    assert_eq!(
        meta2.session_id.as_deref(),
        Some("aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee")
    );
    let md2 = fs::read_to_string(dir2.join(FILE_MD)).unwrap();
    assert!(md2.contains("Windows WebView2"));
}

#[tokio::test]
async fn project_archive_attribution_and_symlink_rejection() {
    let tmp = tempdir().unwrap();
    let project_dir = tmp.path().join("my-proj");
    fs::create_dir_all(&project_dir).unwrap();

    // Claude 项目内归档
    let claude_jsonl = tmp.path().join("c1.jsonl");
    write_claude_fixture(
        &claude_jsonl,
        "c1c1c1c1-2222-3333-4444-555555555555",
        &project_dir.to_string_lossy(),
    );
    let inp = ProjectExportInput {
        hook_event_name: "SessionEnd".into(),
        session_id: "c1c1c1c1-2222-3333-4444-555555555555".into(),
        transcript_path: claude_jsonl.to_string_lossy().into_owned(),
        cwd: project_dir.to_string_lossy().into_owned(),
    };
    let res = export_project_session(&inp, None).await.unwrap();
    assert_eq!(res.status, "written");
    let arc_dir = Path::new(res.dir.as_deref().unwrap());
    assert!(arc_dir.starts_with(
        project_dir
            .canonicalize()
            .unwrap()
            .join(PROJECT_ARCHIVE_DIR)
    ));
    assert!(project_dir
        .join(PROJECT_ARCHIVE_DIR)
        .join(".gitignore")
        .is_file());

    let md = fs::read_to_string(arc_dir.join(FILE_MD)).unwrap();
    assert!(md.contains("author: Chin_Jing1998"));
    assert!(md.contains("+08:00"));
    let html = fs::read_to_string(arc_dir.join(FILE_HTML)).unwrap();
    assert!(html.contains(r#"<meta name="author" content="Chin_Jing1998">"#));
    let meta: MetaJson =
        serde_json::from_str(&fs::read_to_string(arc_dir.join(FILE_META)).unwrap()).unwrap();
    assert_eq!(
        meta.extra.get("author").and_then(|v| v.as_str()),
        Some("Chin_Jing1998")
    );
    assert!(meta.extra.get("sourceSha256").is_some());

    // 幂等 unchanged
    let res2 = export_project_session(&inp, None).await.unwrap();
    assert_eq!(res2.status, "unchanged");

    // Codex 项目内归档落在 codex对话记录/
    let codex_jsonl = tmp.path().join("x1.jsonl");
    write_codex_fixture(
        &codex_jsonl,
        "d1d1d1d1-2222-3333-4444-555555555555",
        &project_dir.to_string_lossy(),
    );
    let inp_x = ProjectExportInput {
        hook_event_name: "SessionEnd".into(),
        session_id: "d1d1d1d1-2222-3333-4444-555555555555".into(),
        transcript_path: codex_jsonl.to_string_lossy().into_owned(),
        cwd: project_dir.to_string_lossy().into_owned(),
    };
    let res_x = export_project_session(&inp_x, None).await.unwrap();
    assert_eq!(res_x.status, "written");
    assert_eq!(res_x.source_client, Some(SourceClient::Codex));
    let arc_x = Path::new(res_x.dir.as_deref().unwrap());
    assert!(arc_x.starts_with(
        project_dir
            .canonicalize()
            .unwrap()
            .join(CODEX_PROJECT_ARCHIVE_DIR)
    ));

    // 符号链接归档根应被拒绝
    #[cfg(unix)]
    {
        let sym_proj = tmp.path().join("sym-proj");
        let decoy = tmp.path().join("decoy");
        fs::create_dir_all(&sym_proj).unwrap();
        fs::create_dir_all(&decoy).unwrap();
        std::os::unix::fs::symlink(&decoy, sym_proj.join(PROJECT_ARCHIVE_DIR)).unwrap();
        let err = export_project_session(&inp, Some(&sym_proj.to_string_lossy())).await;
        assert!(err.is_err(), "指向外部目录的符号链接归档根必须被拒绝");
    }
}

#[tokio::test]
async fn library_lifecycle_and_convo_protocol_security() {
    let tmp = tempdir().unwrap();
    let project_dir = tmp.path().join("workspace-app");
    let outside_dir = tmp.path().join("outside-secret");
    let history_root = tmp.path().join("library");
    let user_data = tmp.path().join("userdata");
    fs::create_dir_all(&project_dir).unwrap();
    fs::create_dir_all(&outside_dir).unwrap();
    fs::create_dir_all(&history_root).unwrap();
    fs::create_dir_all(&user_data).unwrap();

    // 项目内准备可预览的 Markdown、Rust 源码与禁止预览的无扩展名文件
    let md_file = project_dir.join("README.md");
    fs::write(
        &md_file,
        "# 标题\n\n<script>alert('xss')</script>\n\n正文段落",
    )
    .unwrap();
    let rs_file = project_dir.join("lib.rs");
    fs::write(&rs_file, "pub fn answer() -> usize { 42 }\n").unwrap();
    let extless = project_dir.join("Makefile");
    fs::write(&extless, "all:\n\techo hi\n").unwrap();
    let outside_file = outside_dir.join("secret.md");
    fs::write(&outside_file, "top secret").unwrap();

    // 先导出一条对话到 history_root
    let src = tmp.path().join("sess.jsonl");
    write_claude_fixture(
        &src,
        "99999999-2222-3333-4444-555555555555",
        &project_dir.to_string_lossy(),
    );
    let out = export_session(ExportArgs {
        source_jsonl: src,
        history_root: history_root.clone(),
        user_data: Some(user_data.clone()),
        title_mode: TitleMode::Existing,
        use_title_lock: false,
        on_log: None,
    })
    .await;
    assert!(out.ok);

    // 写入 config.json 使 LibraryService 指向隔离测试库
    fs::write(
        user_data.join("config.json"),
        serde_json::json!({ "historyRoot": history_root.to_string_lossy() }).to_string(),
    )
    .unwrap();

    let library = LibraryService::new(user_data.clone());
    let listed = library.list(None).await;
    assert_eq!(listed.total, 1);
    let item = listed.items[0].clone();

    // 组织元数据更新与搜索
    let patched = library
        .set_org(
            &item.id,
            &OrgMetaPatch {
                pinned: Some(true),
                favorite: Some(true),
                tags: Some(vec!["rust".into()]),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(patched.org.pinned);
    assert!(patched.org.favorite);
    assert_eq!(patched.org.tags, vec!["rust"]);

    let hits = library.search("400ms", 10).await;
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, item.id);

    // 协议测试（macOS 形态与 Windows 形态）
    let theme = ThemeState::new(true);
    theme.set_mode(ThemeMode::Dark);

    let mac_url = viewer_url_for_platform(&item.id, FILE_HTML, "darwin");
    let mac_uri: http::Uri = mac_url.parse().unwrap();
    let resp_mac = handle_convo_request(&mac_uri, &library, &theme).await;
    assert_eq!(resp_mac.status, 200);
    assert!(resp_mac.csp.is_some());
    let html_mac = String::from_utf8(resp_mac.body).unwrap();
    assert!(html_mac.contains("data-theme=\"dark\""));
    assert!(html_mac.contains("chatark-theme"));

    let win_url = viewer_url_for_platform(&item.id, FILE_HTML, "win32");
    let win_uri: http::Uri = win_url.parse().unwrap();
    let resp_win = handle_convo_request(&win_uri, &library, &theme).await;
    assert_eq!(resp_win.status, 200);

    // 路径穿越被拦截
    let host_only = chatark_shared::viewer_host(&item.id);
    let trav_uri: http::Uri = format!("convo://{host_only}/..%2F..%2Fetc%2Fpasswd")
        .parse()
        .unwrap();
    let resp_trav = handle_convo_request(&trav_uri, &library, &theme).await;
    assert_eq!(resp_trav.status, 403);

    // 对话目录内符号链接逃逸被拦截
    #[cfg(unix)]
    {
        let conv_dir = Path::new(out.dir.as_deref().unwrap());
        std::os::unix::fs::symlink(&outside_file, conv_dir.join("leak.md")).unwrap();
        let sym_uri: http::Uri = format!("convo://{host_only}/leak.md").parse().unwrap();
        let resp_sym = handle_convo_request(&sym_uri, &library, &theme).await;
        assert_eq!(resp_sym.status, 403);
    }

    // open-file 允许项目内 Markdown（且禁用原始 HTML 防 XSS）
    let md_uri: http::Uri = file_viewer_url_for_platform(&md_file.to_string_lossy(), "darwin")
        .parse()
        .unwrap();
    let resp_md = handle_convo_request(&md_uri, &library, &theme).await;
    assert_eq!(resp_md.status, 200);
    let md_html = String::from_utf8(resp_md.body).unwrap();
    assert!(!md_html.contains("<script>alert('xss')</script>"));
    assert!(md_html.contains("正文段落"));

    // open-file 允许项目内 Rust 代码语法高亮
    let rs_uri: http::Uri = file_viewer_url_for_platform(&rs_file.to_string_lossy(), "win32")
        .parse()
        .unwrap();
    let resp_rs = handle_convo_request(&rs_uri, &library, &theme).await;
    assert_eq!(resp_rs.status, 200);
    let rs_html = String::from_utf8(resp_rs.body).unwrap();
    assert!(rs_html.contains("answer"));

    // open-file 拒绝无扩展名文件与项目外文件
    let extless_uri: http::Uri = file_viewer_url_for_platform(&extless.to_string_lossy(), "darwin")
        .parse()
        .unwrap();
    assert_eq!(
        handle_convo_request(&extless_uri, &library, &theme)
            .await
            .status,
        403
    );

    let out_uri: http::Uri =
        file_viewer_url_for_platform(&outside_file.to_string_lossy(), "darwin")
            .parse()
            .unwrap();
    assert_eq!(
        handle_convo_request(&out_uri, &library, &theme)
            .await
            .status,
        403
    );

    // 移动分类与重命名
    let moved = library
        .move_conversation(&item.id, "文档处理")
        .await
        .unwrap();
    assert_eq!(moved.category, "文档处理");
    let renamed = library
        .rename_conversation_by_id(&moved.id, "新的自定义标题")
        .await
        .unwrap();
    assert_eq!(renamed.title, "新的自定义标题");
}
