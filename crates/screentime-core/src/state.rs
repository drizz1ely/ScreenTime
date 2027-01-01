use crate::rules::Rules;
use crate::update::UpdateState;
use crate::writer::Writer;
use chrono::Local;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

pub struct SysSnapshot {
    cpu: f32,
    mem_percent: f32,
    mem_used: u64,
    mem_total: u64,
    self_cpu: f32,
    self_mem: u64,
    samples: Vec<(f32, f32)>,
    updated: i64,
}

impl SysSnapshot {
    pub fn new() -> Self {
        SysSnapshot {
            cpu: 0.0,
            mem_percent: 0.0,
            mem_used: 0,
            mem_total: 0,
            self_cpu: 0.0,
            self_mem: 0,
            samples: Vec::new(),
            updated: 0,
        }
    }

    pub fn push(&mut self, cpu: f32, used: u64, total: u64, self_cpu: f32, self_mem: u64) {
        let mem_percent = if total > 0 {
            (used as f64 / total as f64 * 100.0) as f32
        } else {
            0.0
        };
        self.cpu = cpu;
        self.mem_percent = mem_percent;
        self.mem_used = used;
        self.mem_total = total;
        self.self_cpu = self_cpu;
        self.self_mem = self_mem;
        self.samples.push((cpu, mem_percent));
        if self.samples.len() > 60 {
            self.samples.remove(0);
        }
        self.updated = Local::now().timestamp();
    }

    pub fn cpu_value(&self) -> f32 {
        let n = self.samples.len().min(5);
        if n == 0 {
            0.0
        } else {
            self.samples[self.samples.len() - n..]
                .iter()
                .map(|s| s.0)
                .sum::<f32>()
                / n as f32
        }
    }

    pub fn mem_value(&self) -> f32 {
        let n = self.samples.len().min(5);
        if n == 0 {
            0.0
        } else {
            self.samples[self.samples.len() - n..]
                .iter()
                .map(|s| s.1)
                .sum::<f32>()
                / n as f32
        }
    }

    pub fn is_fresh(&self) -> bool {
        self.updated > 0 && Local::now().timestamp() - self.updated < 6
    }

    pub fn to_json(&self) -> Value {
        let n = self.samples.len();
        let take = n.min(5);
        let cpu5 = if take > 0 {
            self.samples[n - take..].iter().map(|s| s.0).sum::<f32>() / take as f32
        } else {
            0.0
        };
        let mem5 = if take > 0 {
            self.samples[n - take..].iter().map(|s| s.1).sum::<f32>() / take as f32
        } else {
            0.0
        };
        let fresh = self.updated > 0 && Local::now().timestamp() - self.updated < 6;
        json!({
            "available": fresh,
            "cpu": self.cpu,
            "cpu5": cpu5,
            "mem": self.mem_percent,
            "mem5": mem5,
            "mem_used": self.mem_used,
            "mem_total": self.mem_total,
            "cores": std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1),
            "self_cpu": self.self_cpu,
            "self_mem": self.self_mem,
            "cpu_series": self.samples.iter().map(|s| s.0).collect::<Vec<f32>>(),
            "mem_series": self.samples.iter().map(|s| s.1).collect::<Vec<f32>>(),
            "updated_at": self.updated,
        })
    }
}

impl Default for SysSnapshot {
    fn default() -> Self {
        Self::new()
    }
}

pub struct Shared {
    pub writer: Writer,
    pub rules: RwLock<Rules>,
    pub paused: AtomicBool,
    pub title_capture: AtomicBool,
    pub notif_paused: AtomicBool,
    pub today_secs: AtomicU64,
    pub sys: Mutex<SysSnapshot>,
    pub started_at: i64,
    pub version: &'static str,
    pub collector_beat: AtomicI64,
    pub update: Mutex<UpdateState>,
    pub limits_dirty: AtomicBool,
    pub sedentary_enabled: AtomicBool,
    pub sedentary_minutes: AtomicI64,
    pub sedentary_reset: AtomicBool,
    tray_refresh: Mutex<Option<TrayRefresh>>,
    notify_sender: Mutex<Option<NotifySender>>,
}

type TrayRefresh = Arc<dyn Fn() + Send + Sync>;
type NotifySender = Arc<dyn Fn(&str, &str) + Send + Sync>;

impl Shared {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        writer: Writer,
        rules: Rules,
        paused: bool,
        title_capture: bool,
        notif_paused: bool,
        update_enabled: bool,
        sedentary_enabled: bool,
        sedentary_minutes: i64,
        version: &'static str,
    ) -> Self {
        let now = Local::now().timestamp();
        Shared {
            writer,
            rules: RwLock::new(rules),
            paused: AtomicBool::new(paused),
            title_capture: AtomicBool::new(title_capture),
            notif_paused: AtomicBool::new(notif_paused),
            today_secs: AtomicU64::new(0),
            sys: Mutex::new(SysSnapshot::new()),
            started_at: now,
            version,
            // Consider the collector alive from startup; its first tick may
            // arrive slightly after the UI's initial runtime request.
            collector_beat: AtomicI64::new(now),
            update: Mutex::new(UpdateState::new(version, update_enabled)),
            limits_dirty: AtomicBool::new(false),
            sedentary_enabled: AtomicBool::new(sedentary_enabled),
            sedentary_minutes: AtomicI64::new(sedentary_minutes),
            sedentary_reset: AtomicBool::new(false),
            tray_refresh: Mutex::new(None),
            notify_sender: Mutex::new(None),
        }
    }

    pub fn set_tray_refresh(&self, f: impl Fn() + Send + Sync + 'static) {
        if let Ok(mut g) = self.tray_refresh.lock() {
            *g = Some(Arc::new(f));
        }
    }

    pub fn refresh_tray(&self) {
        if let Ok(g) = self.tray_refresh.lock() {
            if let Some(f) = g.as_ref() {
                f();
            }
        }
    }

    pub fn set_notify_sender(&self, f: impl Fn(&str, &str) + Send + Sync + 'static) {
        if let Ok(mut g) = self.notify_sender.lock() {
            *g = Some(Arc::new(f));
        }
    }

    pub fn notify_sender(&self) -> Option<NotifySender> {
        self.notify_sender.lock().ok().and_then(|g| g.clone())
    }

    pub fn reload_rules(&self) {
        if let Ok(conn) = crate::db::open_readonly() {
            let rules = Rules::load(&conn);
            if let Ok(mut guard) = self.rules.write() {
                *guard = rules;
            }
        }
    }

    pub fn runtime_json(&self) -> Value {
        let update_enabled = self.update.lock().map(|u| u.enabled).unwrap_or(false);
        let update_json = crate::update::current_json(self);
        json!({
            "version": self.version,
            "paused": self.paused.load(Ordering::Relaxed),
            "title_capture": self.title_capture.load(Ordering::Relaxed),
            "notif_paused": self.notif_paused.load(Ordering::Relaxed),
            "today_secs": self.today_secs.load(Ordering::Relaxed),
            "sedentary_enabled": self.sedentary_enabled.load(Ordering::Relaxed),
            "sedentary_minutes": self.sedentary_minutes.load(Ordering::Relaxed),
            "update_check": update_enabled,
            "update": update_json,
            "started_at": self.started_at,
            "collector_alive": Local::now().timestamp()
                - self.collector_beat.load(Ordering::Relaxed)
                < 15,
        })
    }
}

pub type SharedState = Arc<Shared>;
