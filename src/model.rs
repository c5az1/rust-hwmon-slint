/// Snapshot konsisten satu tik sampling — UI tidak pernah memutasi ini.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub timestamp_ms: u64,
    pub cpu: CpuInfo,
    pub memory: MemoryInfo,
    pub disks: Vec<DiskInfo>,
    pub networks: Vec<NetworkInfo>,
    pub gpus: Vec<GpuInfo>,
    pub processes: Vec<ProcessEntry>,
    pub system: SystemMisc,
}

#[derive(Debug, Clone, Default)]
pub struct CpuInfo {
    pub brand: String,
    pub utilization_pct: f32,
    pub utilization_pct_available: bool,
    pub per_core_pct: Vec<f32>,
    pub freq_mhz: f32,
    pub freq_base_mhz: f32,
    pub logical_count: usize,
    pub physical_cores: usize,
    pub power_watt: Option<f32>,
}

#[derive(Debug, Clone, Default)]
pub struct MemoryInfo {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub available_bytes: u64,
    pub cached_bytes: u64,
    pub commit_total_bytes: u64,
    pub commit_used_bytes: u64,
}

impl MemoryInfo {
    pub fn used_pct(&self) -> Option<f32> {
        if self.total_bytes == 0 { return None; }
        let pct = self.used_bytes as f32 / self.total_bytes as f32 * 100.0;
        pct.is_finite().then_some(pct)
    }
}

#[derive(Debug, Clone, Default)]
pub struct DiskInfo {
    pub id: String,
    pub mount: String,
    pub read_bps: f64,
    pub write_bps: f64,
    pub active_pct: Option<f32>,
    pub temperature_c: Option<f32>,
}

#[derive(Debug, Clone, Default)]
pub struct NetworkInfo {
    pub name: String,
    pub desc: String,
    pub kind: String,
    pub recv_bps: f64,
    pub sent_bps: f64,
}

#[derive(Debug, Clone, Default)]
pub struct GpuInfo {
    pub id: usize,
    pub name: String,
    pub util_pct: f32,
    pub util_pct_available: bool,
    pub mem_used_bytes: u64,
    pub mem_total_bytes: u64,
    pub shared_used_bytes: u64,
    pub shared_total_bytes: u64,
    pub temperature_c: Option<f32>,
    pub power_watt: Option<f32>,
    pub clock_mhz: Option<f32>,
    pub engines: Vec<GpuEngine>,
    pub is_discrete: bool,
}

#[derive(Debug, Clone, Default)]
pub struct GpuEngine {
    pub name: String,
    pub util_pct: f32,
}

#[derive(Debug, Clone, Default)]
pub struct ProcessEntry {
    pub pid: u32,
    pub name: String,
    pub display: String,
    pub cpu_pct: Option<f32>,
    pub mem_bytes: u64,
    pub gpu_util_pct: Option<f32>,
    pub handles: Option<u32>,
    pub threads: Option<u32>,
}

#[derive(Debug, Clone, Default)]
pub struct SystemMisc {
    pub hostname: String,
    pub os_name: String,
    pub process_count: usize,
    pub thread_count: usize,
    pub handle_count: usize,
}


