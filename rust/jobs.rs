//! Long work (previews, downloads, auto-build, export) reports progress here; the editor listens on one SSE stream.
use serde_json::{json, Value};
use std::{collections::BTreeMap, future::Future, sync::{Arc, LazyLock, Mutex, atomic::{AtomicU64, Ordering}}, time::{Duration, Instant}};
use tokio::sync::broadcast;

static NEXT: AtomicU64 = AtomicU64::new(1);
pub static JOBS: LazyLock<Mutex<BTreeMap<String, Value>>> = LazyLock::new(Default::default);
pub static BUS: LazyLock<broadcast::Sender<String>> = LazyLock::new(|| broadcast::channel(512).0);

#[derive(Clone)]
pub struct Job { id: String, last: Arc<Mutex<Instant>> }

impl Job {
    fn patch(&self, force: bool, f: impl FnOnce(&mut Value)) {
        let text = {
            let mut all = JOBS.lock().unwrap();
            let Some(j) = all.get_mut(&self.id) else { return };
            f(j);
            let mut last = self.last.lock().unwrap();
            if !force && last.elapsed() < Duration::from_millis(120) { return; }
            *last = Instant::now();
            j.to_string()
        };
        let _ = BUS.send(text);
    }
    pub fn start(&self, total: usize, detail: &str) {
        self.patch(true, |j| { j["total"] = json!(total); j["done"] = json!(0); j["detail"] = json!(detail); });
    }
    pub fn detail(&self, d: &str) { self.patch(false, |j| j["detail"] = json!(d)); }
    pub fn tick(&self, d: &str) {
        self.patch(false, |j| { j["done"] = json!(j["done"].as_u64().unwrap_or(0) + 1); if !d.is_empty() { j["detail"] = json!(d); } });
    }
}

pub fn spawn<F, Fut>(kind: &str, title: String, work: F) -> Value
where F: FnOnce(Job) -> Fut, Fut: Future<Output = anyhow::Result<Value>> + Send + 'static {
    // The start time keeps ids unique across restarts, so a page left open never confuses two jobs.
    let id = format!("{:x}-{}", chrono::Utc::now().timestamp(), NEXT.fetch_add(1, Ordering::Relaxed));
    let v = json!({ "id": id, "kind": kind, "title": title, "status": "running", "done": 0, "total": 0, "detail": "" });
    JOBS.lock().unwrap().insert(id.clone(), v.clone());
    let _ = BUS.send(v.to_string());
    let job = Job { id: id.clone(), last: Arc::new(Mutex::new(Instant::now())) };
    let fut = work(job.clone());
    tokio::spawn(async move {
        // A nested task turns a panic into a failed job rather than one that spins forever.
        let r = match tokio::spawn(fut).await { Ok(r) => r, Err(e) => Err(anyhow::anyhow!("Something broke: {e}")) };
        job.patch(true, |j| match r {
            Ok(v) => { j["status"] = json!("done"); j["result"] = v; j["done"] = j["total"].clone(); }
            Err(e) => { eprintln!("job failed: {e:#}"); j["status"] = json!("error"); j["error"] = json!(format!("{e:#}")); }
        });
        release_memory();
        tokio::time::sleep(Duration::from_secs(600)).await;
        JOBS.lock().unwrap().remove(&id);
    });
    v
}

/// macOS keeps freed memory with the app in case it's wanted again. After decoding a book's worth of photos that can
/// be gigabytes, so hand it back.
fn release_memory() {
    #[cfg(target_os = "macos")]
    {
        extern "C" { fn malloc_zone_pressure_relief(zone: *mut std::ffi::c_void, goal: usize) -> usize; }
        // SAFETY: a null zone means every zone and 0 means as much as possible; it only releases unused pages.
        unsafe { malloc_zone_pressure_relief(std::ptr::null_mut(), 0); }
    }
}
