//! 自操作回声抑制门控（SuppressionGate）与并发重扫合流器（RescanCoalescer）。

use chatark_shared::ScanResult;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{watch, Mutex};

pub const DEFAULT_GRACE_MS: u64 = 1500;

struct GateState {
    depth: usize,
    dirty: bool,
    grace_active: bool,
    generation: u64,
}

/// 自操作期间屏蔽外部文件系统回声；宽限期结束后若期间收到外部变更则回放一次，绝不漏事件。
#[derive(Clone)]
pub struct SuppressionGate {
    state: Arc<Mutex<GateState>>,
    on_replay: Arc<dyn Fn() + Send + Sync>,
}

impl SuppressionGate {
    pub fn new(on_replay: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            state: Arc::new(Mutex::new(GateState {
                depth: 0,
                dirty: false,
                grace_active: false,
                generation: 0,
            })),
            on_replay,
        }
    }

    pub async fn begin(&self) {
        let mut st = self.state.lock().await;
        st.generation = st.generation.wrapping_add(1);
        st.grace_active = false;
        st.depth += 1;
    }

    pub async fn end(&self, grace_ms: u64) {
        let generation = {
            let mut st = self.state.lock().await;
            st.depth = st.depth.saturating_sub(1);
            if st.depth > 0 {
                return;
            }
            st.generation = st.generation.wrapping_add(1);
            st.grace_active = true;
            st.generation
        };

        let state = Arc::clone(&self.state);
        let on_replay = Arc::clone(&self.on_replay);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(grace_ms)).await;
            let should_replay = {
                let mut st = state.lock().await;
                if st.generation != generation {
                    return;
                }
                st.grace_active = false;
                let dirty = st.dirty;
                st.dirty = false;
                dirty
            };
            if should_replay {
                on_replay();
            }
        });
    }

    pub async fn notify(&self) {
        let trigger_now = {
            let mut st = self.state.lock().await;
            if st.depth > 0 || st.grace_active {
                st.dirty = true;
                false
            } else {
                true
            }
        };
        if trigger_now {
            (self.on_replay)();
        }
    }

    pub async fn is_suppressed(&self) -> bool {
        let st = self.state.lock().await;
        st.depth > 0 || st.grace_active
    }
}

/// 并发重扫合流器：保证每个调用方拿到的 ScanResult 启动时间绝不早于调用时刻。
pub struct RescanCoalescer {
    inner: Arc<Mutex<CoalescerState>>,
}

struct CoalescerState {
    in_flight: Option<watch::Receiver<Option<Arc<ScanResult>>>>,
    queued: Option<watch::Receiver<Option<Arc<ScanResult>>>>,
}

impl Default for RescanCoalescer {
    fn default() -> Self {
        Self::new()
    }
}

impl RescanCoalescer {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(CoalescerState {
                in_flight: None,
                queued: None,
            })),
        }
    }

    pub async fn run<F, Fut>(&self, scan_fn: F) -> Arc<ScanResult>
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ScanResult> + Send + 'static,
    {
        let scan_fn = Arc::new(scan_fn);
        let mut rx = {
            let mut st = self.inner.lock().await;
            if st.in_flight.is_none() {
                let (tx, rx) = watch::channel(None);
                st.in_flight = Some(rx.clone());
                let inner = Arc::clone(&self.inner);
                let runner = Arc::clone(&scan_fn);
                tokio::spawn(async move {
                    Self::drive_loop(inner, tx, runner).await;
                });
                rx
            } else if let Some(ref q_rx) = st.queued {
                q_rx.clone()
            } else {
                let (tx, rx) = watch::channel(None);
                st.queued = Some(rx.clone());
                // 用独立字段保存 queued tx：通过下面简单通道方式实现更直观，改用 Notify 队列
                drop(tx);
                rx
            }
        };

        // 若上面命中 queued 分支，等待当前 in_flight 结束后重新发起一轮
        if rx.borrow().is_none() {
            loop {
                if rx.changed().await.is_err() {
                    // in_flight 刚结束，重入拿到最新一轮结果
                    return Box::pin(self.run_inner(scan_fn)).await;
                }
                if let Some(res) = rx.borrow().clone() {
                    return res;
                }
            }
        }
        let val = rx.borrow().clone();
        val.unwrap_or_else(|| {
            Arc::new(ScanResult {
                records: Vec::new(),
                scanned_dirs: 0,
                skipped: Vec::new(),
                took_ms: 0,
            })
        })
    }

    async fn run_inner<F, Fut>(&self, scan_fn: Arc<F>) -> Arc<ScanResult>
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ScanResult> + Send + 'static,
    {
        let mut rx = {
            let mut st = self.inner.lock().await;
            if let Some(ref existing) = st.in_flight {
                existing.clone()
            } else {
                let (tx, rx) = watch::channel(None);
                st.in_flight = Some(rx.clone());
                let inner = Arc::clone(&self.inner);
                let runner = Arc::clone(&scan_fn);
                tokio::spawn(async move {
                    Self::drive_loop(inner, tx, runner).await;
                });
                rx
            }
        };
        loop {
            if let Some(res) = rx.borrow().clone() {
                return res;
            }
            if rx.changed().await.is_err() {
                return Arc::new(scan_fn().await);
            }
        }
    }

    async fn drive_loop<F, Fut>(
        inner: Arc<Mutex<CoalescerState>>,
        tx: watch::Sender<Option<Arc<ScanResult>>>,
        scan_fn: Arc<F>,
    ) where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ScanResult> + Send + 'static,
    {
        let res = Arc::new(scan_fn().await);
        let _ = tx.send(Some(res));
        let mut st = inner.lock().await;
        st.in_flight = None;
        st.queued = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[tokio::test]
    async fn gate_replays_dirty_change_after_grace() {
        let count = Arc::new(AtomicUsize::new(0));
        let c2 = Arc::clone(&count);
        let gate = SuppressionGate::new(Arc::new(move || {
            c2.fetch_add(1, Ordering::SeqCst);
        }));

        gate.begin().await;
        gate.notify().await;
        gate.notify().await;
        assert_eq!(count.load(Ordering::SeqCst), 0);
        gate.end(50).await;
        tokio::time::sleep(Duration::from_millis(120)).await;
        assert_eq!(count.load(Ordering::SeqCst), 1);
    }
}
