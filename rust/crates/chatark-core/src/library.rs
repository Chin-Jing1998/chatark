//! 历史库统一状态服务（本地库 + AGY 只读实时索引、搜索索引、原生详情加载、mtime 探针与写操作）。
//! 作者：Chin_Jing1998；修订日期：2026-12-19（北京时间）。

use crate::agy::{agy_brain_dir, read_live_org_map, scan_agy_records, update_live_org};
use crate::detail::{load_conversation_detail, read_native_file_preview};
use crate::error::{CoreError, CoreResult};
use crate::fs::move_op::move_to_category;
use crate::fs::parse_dir::parse_conversation_dir;
use crate::fs::refresh_gate::{RescanCoalescer, SuppressionGate, DEFAULT_GRACE_MS};
use crate::fs::rename::rename_conversation;
use crate::fs::scan::scan_library;
use crate::fs::sensitive_roots::is_dangerous_root;
use crate::fs::trash::trash_path;
use crate::migration::{acquire_migration_lock, migrate_library, release_migration_lock};
use crate::org::update_org_meta;
use crate::search::{SearchService, SearchSource};
use crate::settings::{get_library_root_for, set_library_root_for};
use chatark_shared::{
    viewer_host, ConversationDetail, ConversationRecord, ConversationSummary, ListQuery,
    ListResult, ListSort, MigrationOutcome, MigrationProgress, NativeFilePreview, OrgMetaPatch,
    RelocateFailure, RelocateResult, RescanSummary, ScanResult, SearchHit, SourceClient,
    TitleSourceKind, UNCATEGORIZED,
};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::{Mutex, RwLock};

const REFRESH_PROBE_MIN_MS: u64 = 1000;

struct LibraryState {
    loaded: bool,
    records: Vec<ConversationRecord>,
    by_id: HashMap<String, usize>,
    host_to_dir: HashMap<String, PathBuf>,
    last_probe: HashMap<String, u128>,
    last_probe_at: Option<Instant>,
}

type ChangeCallback = Arc<dyn Fn() + Send + Sync>;

/// 线程安全核心库服务，供 Tauri 桌面端与无头 CLI 共享。
#[derive(Clone)]
pub struct LibraryService {
    user_data: PathBuf,
    agy_root: Option<PathBuf>,
    state: Arc<RwLock<LibraryState>>,
    search: SearchService,
    coalescer: Arc<RescanCoalescer>,
    gate: Arc<RwLock<Option<SuppressionGate>>>,
    on_change: Arc<RwLock<Option<ChangeCallback>>>,
    op_lock: Arc<Mutex<()>>,
}

impl LibraryService {
    pub fn new(user_data: PathBuf) -> Self {
        Self::new_with_agy(user_data, None)
    }

    pub fn new_with_agy(user_data: PathBuf, agy_root: Option<PathBuf>) -> Self {
        Self {
            user_data,
            agy_root,
            state: Arc::new(RwLock::new(LibraryState {
                loaded: false,
                records: Vec::new(),
                by_id: HashMap::new(),
                host_to_dir: HashMap::new(),
                last_probe: HashMap::new(),
                last_probe_at: None,
            })),
            search: SearchService::new(),
            coalescer: Arc::new(RescanCoalescer::new()),
            gate: Arc::new(RwLock::new(None)),
            on_change: Arc::new(RwLock::new(None)),
            op_lock: Arc::new(Mutex::new(())),
        }
    }

    /// 绑定库变更广播回调并初始化 SuppressionGate。
    pub async fn set_on_change(&self, cb: Arc<dyn Fn() + Send + Sync>) {
        *self.on_change.write().await = Some(Arc::clone(&cb));
        let svc = self.clone();
        let replay = Arc::new(move || {
            let svc2 = svc.clone();
            let cb2 = Arc::clone(&cb);
            tokio::spawn(async move {
                let _ = svc2.rescan().await;
                cb2();
            });
        });
        *self.gate.write().await = Some(SuppressionGate::new(replay));
    }

    pub fn user_data(&self) -> &Path {
        &self.user_data
    }

    pub fn get_root(&self) -> PathBuf {
        get_library_root_for(&self.user_data)
    }

    pub async fn notify_external_change(&self) {
        if let Some(gate) = self.gate.read().await.clone() {
            gate.notify().await;
        } else {
            let _ = self.rescan().await;
            if let Some(cb) = self.on_change.read().await.clone() {
                cb();
            }
        }
    }

    pub async fn run_suppressed<F, Fut, T>(&self, f: F) -> T
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = T>,
    {
        let gate = self.gate.read().await.clone();
        if let Some(ref g) = gate {
            g.begin().await;
        }
        let out = f().await;
        if let Some(ref g) = gate {
            g.end(DEFAULT_GRACE_MS).await;
        }
        out
    }

    fn capture_probe(root: &Path) -> HashMap<String, u128> {
        let mut map = HashMap::new();
        let mtime_ns = |p: &Path| -> u128 {
            std::fs::metadata(p)
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        };
        map.insert(String::new(), mtime_ns(root));
        if let Ok(rd) = std::fs::read_dir(root) {
            for ent in rd.flatten() {
                let name = ent.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') {
                    continue;
                }
                if ent.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    map.insert(name, mtime_ns(&ent.path()));
                }
            }
        }
        map
    }

    fn rebuild_indices(st: &mut LibraryState) {
        st.by_id.clear();
        st.host_to_dir.clear();
        for (idx, r) in st.records.iter().enumerate() {
            st.by_id.insert(r.id.clone(), idx);
            st.host_to_dir
                .insert(viewer_host(&r.id), PathBuf::from(&r.abs_path));
        }
    }

    pub async fn ensure_loaded(&self) {
        if self.state.read().await.loaded {
            return;
        }
        let _ = self.rescan().await;
    }

    /// 触发合流全量重扫（本地历史库 + 可选 AGY 只读实时库），刷新内存索引与搜索源。
    pub async fn rescan(&self) -> Arc<ScanResult> {
        let svc = self.clone();
        self.coalescer
            .run(move || {
                let svc = svc.clone();
                async move {
                    let root = svc.get_root();
                    let root_for_probe = root.clone();
                    let probe =
                        tokio::task::spawn_blocking(move || Self::capture_probe(&root_for_probe))
                            .await
                            .unwrap_or_default();
                    let mut result = scan_library(&root).await;

                    // 合并 AGY 实时只读历史（与本地归档按 session_id 去重）
                    if let Some(agy_dir) = svc.agy_root.clone() {
                        let existing_sids: HashSet<String> = result
                            .records
                            .iter()
                            .filter(|r| !r.session_id.is_empty())
                            .map(|r| r.session_id.clone())
                            .collect();
                        let ud = svc.user_data.clone();
                        let agy_records = tokio::task::spawn_blocking(move || {
                            let live_org = read_live_org_map(&ud);
                            scan_agy_records(&agy_dir, &existing_sids, &live_org)
                        })
                        .await
                        .unwrap_or_default();
                        result.records.extend(agy_records);
                    }

                    let search_sources: Vec<SearchSource> = result
                        .records
                        .iter()
                        .map(SearchSource::from_record)
                        .collect();
                    {
                        let mut st = svc.state.write().await;
                        st.records = result.records.clone();
                        st.loaded = true;
                        st.last_probe = probe;
                        st.last_probe_at = None;
                        Self::rebuild_indices(&mut st);
                    }
                    svc.search.set_sources(search_sources).await;
                    result
                }
            })
            .await
    }

    pub async fn rescan_summary(&self) -> RescanSummary {
        let res = self.rescan().await;
        RescanSummary {
            total: res.records.len(),
            scanned_dirs: res.scanned_dirs,
            skipped: res.skipped.len(),
            skipped_items: res.skipped.iter().take(50).cloned().collect(),
            took_ms: res.took_ms,
        }
    }

    /// 1000ms 节流 mtime 探针：若磁盘有外部变动则重扫并返回 true。
    pub async fn refresh_if_stale(&self) -> bool {
        if let Some(gate) = self.gate.read().await.clone() {
            if gate.is_suppressed().await {
                return false;
            }
        }
        {
            let mut st = self.state.write().await;
            if !st.loaded {
                return false;
            }
            if let Some(last) = st.last_probe_at {
                if last.elapsed().as_millis() < u128::from(REFRESH_PROBE_MIN_MS) {
                    return false;
                }
            }
            st.last_probe_at = Some(Instant::now());
        }
        let root = self.get_root();
        let current = tokio::task::spawn_blocking(move || Self::capture_probe(&root))
            .await
            .unwrap_or_default();
        let changed = {
            let st = self.state.read().await;
            st.last_probe != current
        };
        if changed {
            let _ = self.rescan().await;
            true
        } else {
            false
        }
    }

    pub async fn list(&self, query: Option<ListQuery>) -> ListResult {
        self.ensure_loaded().await;
        let _ = self.refresh_if_stale().await;

        let st = self.state.read().await;
        let mut by_category: BTreeMap<String, usize> = BTreeMap::new();
        let mut by_source: BTreeMap<String, usize> = BTreeMap::new();
        for src in SourceClient::ALL {
            by_source.insert(src.as_str().to_string(), 0);
        }
        for r in &st.records {
            *by_category.entry(r.category.clone()).or_insert(0) += 1;
            *by_source.entry(r.source.as_str().to_string()).or_insert(0) += 1;
        }

        let q = query.unwrap_or_default();
        let mut items: Vec<ConversationSummary> = st
            .records
            .iter()
            .filter(|r| {
                q.category
                    .as_deref()
                    .map(str::trim)
                    .filter(|c| !c.is_empty())
                    .is_none_or(|cat| r.category == cat)
            })
            .filter(|r| q.source.is_none_or(|src| r.source == src))
            .map(ConversationRecord::to_summary)
            .collect();

        match q.sort.unwrap_or(ListSort::StartedDesc) {
            ListSort::StartedDesc => items.sort_by(|a, b| b.started_at.cmp(&a.started_at)),
            ListSort::StartedAsc => items.sort_by(|a, b| a.started_at.cmp(&b.started_at)),
            ListSort::Title => items.sort_by(|a, b| a.title.cmp(&b.title)),
            ListSort::SizeDesc => items.sort_by_key(|a| std::cmp::Reverse(a.total_size_bytes)),
        }

        let total = items.len();
        ListResult {
            items,
            total,
            by_category,
            by_source,
        }
    }

    pub async fn get(&self, id: &str) -> Option<ConversationRecord> {
        self.ensure_loaded().await;
        let st = self.state.read().await;
        let &idx = st.by_id.get(id)?;
        st.records.get(idx).cloned()
    }

    /// 读取指定会话的非 HTML 原生详情结构。
    pub async fn get_detail(&self, id: &str) -> CoreResult<ConversationDetail> {
        let rec = self
            .get(id)
            .await
            .ok_or_else(|| CoreError::NotFound(format!("未找到对话: {id}")))?;
        load_conversation_detail(&rec).await
    }

    /// 读取白名单范围内的原生文件内容（用于零 iframe 文件预览）。
    pub async fn read_file_preview(&self, abs_path: &Path) -> NativeFilePreview {
        let roots = self.allowed_file_roots().await;
        read_native_file_preview(abs_path, &roots).await
    }

    pub async fn resolve_host(&self, host: &str) -> Option<PathBuf> {
        let st = self.state.read().await;
        st.host_to_dir.get(host).cloned()
    }

    pub async fn all_session_ids(&self) -> HashSet<String> {
        self.ensure_loaded().await;
        let st = self.state.read().await;
        st.records
            .iter()
            .filter(|r| !r.session_id.is_empty())
            .map(|r| r.session_id.clone())
            .collect()
    }

    /// 预览白名单根目录：历史库根 + AGY brain 目录 + 所有已加载对话的有效绝对路径 cwd（排除敏感根）。
    pub async fn allowed_file_roots(&self) -> Vec<PathBuf> {
        let mut roots = Vec::new();
        let lib_root = self.get_root();
        if !lib_root.as_os_str().is_empty() && !is_dangerous_root(&lib_root) {
            roots.push(lib_root);
        }
        if let Some(ref agy_dir) = self.agy_root {
            let brain = agy_brain_dir(agy_dir);
            if brain.is_dir() && !is_dangerous_root(&brain) {
                roots.push(brain);
            }
        }
        let st = self.state.read().await;
        let mut seen: HashSet<String> = HashSet::new();
        for r in &st.records {
            if let Some(cwd) = r.meta.cwd.as_deref().map(str::trim) {
                if cwd.is_empty() {
                    continue;
                }
                let p = Path::new(cwd);
                if p.is_absolute() && !is_dangerous_root(p) && seen.insert(cwd.to_string()) {
                    roots.push(p.to_path_buf());
                }
            }
        }
        roots
    }

    async fn sync_search_sources(&self) {
        let sources: Vec<SearchSource> = {
            let st = self.state.read().await;
            st.records.iter().map(SearchSource::from_record).collect()
        };
        self.search.set_sources(sources).await;
    }

    pub async fn search(&self, q: &str, limit: usize) -> Vec<SearchHit> {
        self.ensure_loaded().await;
        self.search.query(q, limit).await
    }

    pub async fn move_conversation(
        &self,
        id: &str,
        to_category: &str,
    ) -> CoreResult<ConversationSummary> {
        let _guard = self.op_lock.lock().await;
        self.ensure_loaded().await;
        let rec = self
            .get(id)
            .await
            .ok_or_else(|| CoreError::NotFound(format!("未找到对话: {id}")))?;
        if rec.readonly {
            return Err(CoreError::InvalidInput(
                "AGY 实时索引记录为只读状态，不可直接移动原目录".into(),
            ));
        }
        let root = self.get_root();
        let abs_dir = PathBuf::from(&rec.abs_path);
        let cat = to_category.trim().to_string();

        let new_abs = self
            .run_suppressed(|| async {
                tokio::task::spawn_blocking(move || move_to_category(&root, &abs_dir, &cat))
                    .await
                    .map_err(|e| CoreError::Other(e.to_string()))?
            })
            .await?;

        let dir_name = new_abs
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let rel_path = format!("{}/{dir_name}", to_category.trim());
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let updated = parse_conversation_dir(&new_abs, to_category.trim(), &rel_path, now_ms);
        let summary = updated.to_summary();

        {
            let mut st = self.state.write().await;
            if let Some(&idx) = st.by_id.get(id) {
                st.records[idx] = updated;
                Self::rebuild_indices(&mut st);
            }
        }
        self.sync_search_sources().await;
        Ok(summary)
    }

    pub async fn trash_conversation(&self, id: &str) -> CoreResult<()> {
        let _guard = self.op_lock.lock().await;
        self.ensure_loaded().await;
        let rec = self
            .get(id)
            .await
            .ok_or_else(|| CoreError::NotFound(format!("未找到对话: {id}")))?;
        if rec.readonly {
            return Err(CoreError::InvalidInput(
                "AGY 实时索引记录为只读状态，受安全策略保护禁止删除原目录".into(),
            ));
        }
        let abs_dir = PathBuf::from(&rec.abs_path);

        self.run_suppressed(|| async {
            tokio::task::spawn_blocking(move || trash_path(&abs_dir))
                .await
                .map_err(|e| CoreError::Other(e.to_string()))?
        })
        .await?;

        {
            let mut st = self.state.write().await;
            if let Some(&idx) = st.by_id.get(id) {
                st.records.remove(idx);
                Self::rebuild_indices(&mut st);
            }
        }
        self.sync_search_sources().await;
        Ok(())
    }

    pub async fn rename_conversation_by_id(
        &self,
        id: &str,
        new_title: &str,
    ) -> CoreResult<ConversationSummary> {
        let _guard = self.op_lock.lock().await;
        self.ensure_loaded().await;
        let rec = self
            .get(id)
            .await
            .ok_or_else(|| CoreError::NotFound(format!("未找到对话: {id}")))?;
        if rec.readonly {
            return Err(CoreError::InvalidInput(
                "AGY 实时索引记录为只读状态，不可重命名原目录".into(),
            ));
        }
        let abs_dir = PathBuf::from(&rec.abs_path);
        let title_owned = new_title.to_string();

        let new_abs = self
            .run_suppressed(|| async {
                tokio::task::spawn_blocking(move || {
                    rename_conversation(&abs_dir, &title_owned, TitleSourceKind::User)
                })
                .await
                .map_err(|e| CoreError::Other(e.to_string()))?
            })
            .await?;

        let dir_name = new_abs
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let rel_path = if rec.category == UNCATEGORIZED {
            dir_name
        } else {
            format!("{}/{dir_name}", rec.category)
        };
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let updated = parse_conversation_dir(&new_abs, &rec.category, &rel_path, now_ms);
        let summary = updated.to_summary();

        {
            let mut st = self.state.write().await;
            if let Some(&idx) = st.by_id.get(id) {
                st.records[idx] = updated;
                Self::rebuild_indices(&mut st);
            }
        }
        self.sync_search_sources().await;
        Ok(summary)
    }

    pub async fn set_org(&self, id: &str, patch: &OrgMetaPatch) -> CoreResult<ConversationSummary> {
        let _guard = self.op_lock.lock().await;
        self.ensure_loaded().await;
        let rec = self
            .get(id)
            .await
            .ok_or_else(|| CoreError::NotFound(format!("未找到对话: {id}")))?;
        let patch_owned = patch.clone();

        let new_org = if rec.readonly {
            let ud = self.user_data.clone();
            let cid = rec.id.clone();
            tokio::task::spawn_blocking(move || update_live_org(&ud, &cid, &patch_owned))
                .await
                .map_err(|e| CoreError::Other(e.to_string()))??
        } else {
            let abs_dir = PathBuf::from(&rec.abs_path);
            self.run_suppressed(|| async {
                tokio::task::spawn_blocking(move || update_org_meta(&abs_dir, &patch_owned))
                    .await
                    .map_err(|e| CoreError::Other(e.to_string()))?
            })
            .await?
        };

        let summary = {
            let mut st = self.state.write().await;
            if let Some(&idx) = st.by_id.get(id) {
                st.records[idx].org = new_org;
                st.records[idx].to_summary()
            } else {
                return Err(CoreError::NotFound(format!("未找到对话: {id}")));
            }
        };
        self.sync_search_sources().await;
        Ok(summary)
    }

    /// 将「未归类」对话全部移入各自 meta.category（缺省移入「其他」）。
    pub async fn relocate_uncategorized(&self) -> CoreResult<RelocateResult> {
        let _guard = self.op_lock.lock().await;
        self.ensure_loaded().await;
        let strays: Vec<ConversationRecord> = {
            let st = self.state.read().await;
            st.records
                .iter()
                .filter(|r| !r.readonly && r.category == UNCATEGORIZED)
                .cloned()
                .collect()
        };
        let root = self.get_root();
        let mut moved = 0usize;
        let mut failed = Vec::new();

        self.run_suppressed(|| async {
            for r in strays {
                let target_cat = r
                    .meta
                    .category
                    .as_deref()
                    .map(str::trim)
                    .filter(|c| !c.is_empty() && *c != UNCATEGORIZED)
                    .unwrap_or("其他")
                    .to_string();
                let root_c = root.clone();
                let abs_c = PathBuf::from(&r.abs_path);
                let res = tokio::task::spawn_blocking(move || {
                    move_to_category(&root_c, &abs_c, &target_cat)
                })
                .await
                .map_err(|e| CoreError::Other(e.to_string()));
                match res {
                    Ok(Ok(_)) => moved += 1,
                    Ok(Err(e)) => failed.push(RelocateFailure {
                        title: r.title,
                        message: e.to_string(),
                    }),
                    Err(e) => failed.push(RelocateFailure {
                        title: r.title,
                        message: e.to_string(),
                    }),
                }
            }
        })
        .await;

        let _ = self.rescan().await;
        Ok(RelocateResult { moved, failed })
    }

    /// 更换库根并迁移旧数据（含全局 migration.lock 互斥与进度回调）。
    pub async fn set_root<F>(&self, new_root: &Path, on_progress: F) -> CoreResult<MigrationOutcome>
    where
        F: Fn(MigrationProgress) + Send + Sync + 'static,
    {
        let _guard = self.op_lock.lock().await;
        if !new_root.is_absolute() {
            return Err(CoreError::InvalidInput("新保存路径必须为绝对路径".into()));
        }
        let old_root = self.get_root();
        if is_dangerous_root(new_root) {
            return Err(CoreError::InvalidInput(
                "不能将用户主目录、桌面、文稿或系统根目录设为保存路径".into(),
            ));
        }
        if is_dangerous_root(&old_root) {
            return Err(CoreError::InvalidInput(
                "当前保存路径为系统敏感目录，禁止自动迁移".into(),
            ));
        }

        if old_root == new_root {
            set_library_root_for(&self.user_data, new_root)?;
            let _ = self.rescan().await;
            return Ok(MigrationOutcome {
                moved_files: 0,
                source_kept: Vec::new(),
            });
        }

        if !acquire_migration_lock(&self.user_data) {
            return Err(CoreError::Conflict("已有路径迁移任务正在进行中".into()));
        }

        let user_data = self.user_data.clone();
        let new_root_owned = new_root.to_path_buf();
        let on_progress = Arc::new(on_progress);

        let outcome = self
            .run_suppressed(|| async {
                let ud = user_data.clone();
                let old_c = old_root.clone();
                let new_c = new_root_owned.clone();
                let cb = Arc::clone(&on_progress);
                tokio::task::spawn_blocking(move || {
                    migrate_library(
                        &old_c,
                        &new_c,
                        |p| cb(p),
                        || set_library_root_for(&ud, &new_c),
                    )
                })
                .await
                .map_err(|e| CoreError::Other(e.to_string()))?
            })
            .await;

        release_migration_lock(&self.user_data);

        if outcome.is_ok() {
            let _ = self.rescan().await;
        }
        outcome
    }
}
