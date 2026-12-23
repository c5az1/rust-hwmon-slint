pub mod sampler;

use crate::model::Snapshot;
use std::time::Instant;
use tracing::info;

/// Antarmuka pengumpul metrik (mirip SystemCollector taskman).
pub trait SystemCollector: Send {
    fn sample(&mut self, now: Instant) -> Result<Snapshot, String>;
    fn backend_name(&self) -> &'static str;
}

/// Engine loop sederhana: berjalan di thread terpisah, sampling setiap interval.
pub struct Engine {
    collector: Box<dyn SystemCollector>,
    interval: std::time::Duration,
    latest: Option<Snapshot>,
}

impl Engine {
    pub fn new(collector: Box<dyn SystemCollector>, interval: std::time::Duration) -> Self {
        info!("Engine dibuat dengan interval {:?}", interval);
        Self {
            collector,
            interval,
            latest: None,
        }
    }

    pub fn sample_once(&mut self) -> Result<Snapshot, String> {
        let snap = self.collector.sample(Instant::now())?;
        self.latest = Some(snap.clone());
        Ok(snap)
    }

    pub fn latest(&self) -> Option<Snapshot> {
        self.latest.clone()
    }

    pub fn backend_name(&self) -> &'static str {
        self.collector.backend_name()
    }

    pub fn interval(&self) -> std::time::Duration {
        self.interval
    }
}
