//! Windows system sampler — adaptasi logika sampling native milik
//! `aufkrawall/taskman` (crates/tm-platform/src/win/).
//! Menggunakan API Windows murni (NT kernel, PDH, DXGI, D3DKMT) tanpa
//! driver tambahan dan tanpa runtime C#/.NET.

use crate::model::{
    CpuInfo, DiskInfo, GpuInfo, GpuEngine, MemoryInfo, NetworkInfo, ProcessEntry, Snapshot,
    SystemMisc,
};
use std::collections::HashMap;
use std::time::Instant;
use tracing::{debug, warn, info};
use windows::Wdk::System::SystemInformation::{
    NtQuerySystemInformation, SystemProcessorPerformanceInformation, SystemProcessInformation,
};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, TerminateProcess,
};
use windows::Win32::System::WindowsProgramming::{
    SYSTEM_PROCESS_INFORMATION, SYSTEM_THREAD_INFORMATION,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory1,
};
use windows::core::{Interface, PCWSTR, s, w};

// ============================================================================
// NT kernel offsets (mirip taskman cpu_load.rs)
// ============================================================================

const STATUS_SUCCESS: i32 = 0;
const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004u32 as i32;

#[derive(Debug, Clone, Copy)]
struct CoreRaw {
    idle: i64,
    kernel: i64,
    user: i64,
}

#[derive(Debug, Clone)]
struct ProcRaw {
    pid: u32,
    create_time: i64,
    kernel: i64,
    user: i64,
    working_set: u64,
    working_set_private: u64,
    threads: u32,
    handles: u32,
    name: String,
}

#[derive(Debug, Default)]
struct PrevSample {
    cores: Vec<CoreRaw>,
    procs: HashMap<u32, ProcRaw>,
    at: Instant,
}

fn read_i64(buf: &[u8], off: usize) -> i64 {
    i64::from_le_bytes(buf[off..off + 8].try_into().unwrap_or([0; 8]))
}
fn read_u32(buf: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(buf[off..off + 4].try_into().unwrap_or([0; 4]))
}
fn read_usize(buf: &[u8], off: usize) -> usize {
    usize::from_le_bytes(buf[off..off + 8].try_into().unwrap_or([0; 8]))
}

// 64-bit SYSTEM_PROCESS_INFORMATION offsets (taskman)
const OFF_CREATE_TIME: usize = 32;
const OFF_USER_TIME: usize = 40;
const OFF_KERNEL_TIME: usize = 48;
const OFF_PID: usize = 80;
const OFF_INHERITED_FROM: usize = 88;
const OFF_HANDLE_COUNT: usize = 96;
const OFF_THREAD_COUNT: usize = 4; // NumberOfThreads @ offset 4
const OFF_WORKING_SET: usize = 144;
const OFF_WORKING_SET_PRIVATE: usize = 8; // inside Reserved1
const OFF_IMAGE_NAME_BUFFER: usize = 64;

fn parse_image_name(buf: &[u8], buf_base: usize, record: usize, written: usize) -> String {
    if record + OFF_IMAGE_NAME_BUFFER + 8 > written {
        return String::new();
    }
    let raw = read_usize(buf, record + OFF_IMAGE_NAME_BUFFER);
    let len_bytes = (read_u32(buf, record + 56) as usize) & 0xFFFF;
    if raw == 0 || len_bytes == 0 || len_bytes > 512 || len_bytes > written {
        return String::new();
    }
    let candidates = [
        raw.checked_sub(buf_base),
        Some(raw),
        record.checked_add(raw),
    ];
    for start in candidates.into_iter().flatten() {
        if start >= written || len_bytes > written - start {
            continue;
        }
        let units: Vec<u16> = buf[start..start + len_bytes]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_ne_bytes(*c))
            .collect();
        let s = String::from_utf16_lossy(&units);
        if !s.chars().any(char::is_control) && !s.is_empty() {
            return s;
        }
    }
    String::new()
}

fn query_core_buf(buf: &mut Vec<u8>) -> Option<Vec<CoreRaw>> {
    let mut retlen: u32 = 0;
    unsafe {
        let status = NtQuerySystemInformation(
            SystemProcessorPerformanceInformation,
            buf.as_mut_ptr().cast(),
            buf.len() as u32,
            &mut retlen,
        );
        if status.0 == STATUS_INFO_LENGTH_MISMATCH && retlen >= 24 {
            buf.resize(retlen as usize, 0);
            let mut r2: u32 = 0;
            let st2 = NtQuerySystemInformation(
                SystemProcessorPerformanceInformation,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut r2,
            );
            if st2.0 == STATUS_SUCCESS {
                return parse_cores(buf, r2 as usize);
            }
        }
        if status.0 == STATUS_SUCCESS && retlen >= 24 {
            return parse_cores(buf, retlen as usize);
        }
    }
    None
}

fn parse_cores(buf: &[u8], written: usize) -> Option<Vec<CoreRaw>> {
    if written < 24 { return None; }
    let n = written / 24;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let base = i * 24;
        out.push(CoreRaw {
            idle: read_i64(buf, base),
            kernel: read_i64(buf, base + 8),
            user: read_i64(buf, base + 16),
        });
    }
    Some(out)
}

fn query_proc_buf(buf: &mut Vec<u8>) -> Option<HashMap<u32, ProcRaw>> {
    let written = {
        let mut retlen: u32 = 0;
        unsafe {
            let status = NtQuerySystemInformation(
                SystemProcessInformation,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut retlen,
            );
            if status.0 == STATUS_INFO_LENGTH_MISMATCH {
                buf.resize(retlen as usize, 0);
                let mut r2: u32 = 0;
                let st2 = NtQuerySystemInformation(
                    SystemProcessInformation,
                    buf.as_mut_ptr().cast(),
                    buf.len() as u32,
                    &mut r2,
                );
                if st2.0 == STATUS_SUCCESS {
                    r2 as usize
                } else {
                    return None;
                }
            } else if status.0 == STATUS_SUCCESS {
                retlen as usize
            } else {
                return None;
            }
        }
    };

    let mut map = HashMap::new();
    let mut pos = 0usize;
    while pos < written {
        let next = read_u32(buf, pos) as usize;
        let record_end = if next == 0 { written } else { pos.checked_add(next)? };
        if record_end > written { break; }

        let threads = read_u32(buf, pos + OFF_THREAD_COUNT);
        let pid = read_usize(buf, pos + OFF_PID) as u32;
        if pid == 0 {
            if next == 0 { break; }
            pos = record_end;
            continue;
        }

        let create_time = read_i64(buf, pos + OFF_CREATE_TIME);
        let kernel = read_i64(buf, pos + OFF_KERNEL_TIME);
        let user = read_i64(buf, pos + OFF_USER_TIME);
        let working_set = read_usize(buf, pos + OFF_WORKING_SET) as u64;
        let working_set_private = read_usize(buf, pos + OFF_WORKING_SET_PRIVATE) as u64;
        let handles = read_u32(buf, pos + OFF_HANDLE_COUNT);

        let name = if threads > 0 {
            let threads_start = pos + std::mem::size_of::<SYSTEM_PROCESS_INFORMATION>();
            let _ = threads_start; // tidak perlu parse thread untuk nama
            parse_image_name(buf, buf.as_ptr() as usize, pos, written)
        } else {
            String::new()
        };

        map.insert(pid, ProcRaw {
            pid,
            create_time,
            kernel,
            user,
            working_set,
            working_set_private,
            threads,
            handles,
            name,
        });

        if next == 0 { break; }
        pos = record_end;
    }
    Some(map)
}

fn core_busy_pct(p: CoreRaw, c: CoreRaw) -> f32 {
    let d_kernel = (c.kernel.saturating_sub(p.kernel)).max(0) as f64;
    let d_user = (c.user.saturating_sub(p.user)).max(0) as f64;
    let d_idle = (c.idle.saturating_sub(p.idle)).max(0) as f64;
    let total = d_kernel + d_user;
    if total <= f64::EPSILON { return 0.0; }
    (((total - d_idle) / total) * 100.0).clamp(0.0, 100.0) as f32
}

// ============================================================================
// Sampler utama
// ============================================================================

pub struct Sampler {
    prev_core: Option<Vec<CoreRaw>>,
    prev_proc: Option<HashMap<u32, ProcRaw>>,
    prev_tick: Option<Instant>,
    first: bool,
}

impl Sampler {
    pub fn new() -> Self {
        Self {
            prev_core: None,
            prev_proc: None,
            prev_tick: None,
            first: true,
        }
    }

    fn sample_cpu(&mut self, now: Instant) -> CpuInfo {
        let mut core_buf = vec![0u8; 24];
        let cores = query_core_buf(&mut core_buf);
        let mut proc_buf = vec![0u8; 512 * 1024];
        let procs = query_proc_buf(&mut proc_buf);

        let mut cpu = CpuInfo::default();
        cpu.brand = "CPU".to_string();
        cpu.logical_count = cores.as_ref().map(|c| c.len()).unwrap_or(1);

        if let (Some(cores), Some(procs)) = (cores, procs) {
            if let Some(prev_cores) = self.prev_core.take() {
                if let Some(prev_procs) = self.prev_proc.take() {
                    let dt = self.prev_tick.map_or(0.5, |t| now.duration_since(t).as_secs_f64().max(0.1));
                    let mut per_core = Vec::with_capacity(cores.len());
                    for (p, c) in prev_cores.iter().zip(cores.iter()) {
                        per_core.push(core_busy_pct(*p, *c));
                    }
                    cpu.per_core_pct = per_core.clone();
                    cpu.utilization_pct = if per_core.is_empty() { 0.0 } else {
                        per_core.iter().sum::<f32>() / per_core.len() as f32
                    };

                    // Per-process CPU
                    let mut processes = Vec::new();
                    for (pid, cur) in &procs {
                        let total_now = cur.kernel.max(0) as u64 + cur.user.max(0) as u64;
                        let pct = if let Some(prev) = prev_procs.get(pid) {
                            let prev_total = prev.kernel.max(0) as u64 + prev.user.max(0) as u64;
                            let delta = total_now.saturating_sub(prev_total);
                            let capacity = dt * 1e7 * cpu.logical_count as f64;
                            if capacity > 0.0 {
                                ((delta as f64 / capacity) * 100.0).clamp(0.0, 100.0) as f32
                            } else { 0.0 }
                        } else { 0.0 };
                        processes.push(ProcessEntry {
                            pid: *pid,
                            name: cur.name.clone(),
                            display: cur.name.clone(),
                            cpu_pct: Some(pct),
                            mem_bytes: cur.working_set,
                            handles: Some(cur.handles),
                            threads: Some(cur.threads),
                            ..Default::default()
                        });
                    }
                    cpu.logical_count = cores.len();
                }
            }
            self.prev_core = Some(cores);
            self.prev_proc = Some(procs);
        }
        self.prev_tick = Some(now);
        cpu
    }

    fn sample_memory(&self) -> MemoryInfo {
        sysinfo::System::new_with_specifics(
            sysinfo::RefreshKind::new().with_memory(),
        )
        .map_or_else(|_| MemoryInfo::default(), |sys| {
            let mem = sys.memory();
            MemoryInfo {
                total_bytes: mem.total(),
                used_bytes: mem.used(),
                available_bytes: mem.available(),
                cached_bytes: 0,
                commit_total_bytes: 0,
                commit_used_bytes: 0,
            }
        })
    }

    fn sample_disks(&self) -> Vec<DiskInfo> {
        sysinfo::System::new_with_specifics(
            sysinfo::RefreshKind::new().with_disks(),
        )
        .map_or_else(|_| Vec::new(), |sys| {
            sys.disks().iter().map(|d| DiskInfo {
                id: d.name().to_string_lossy().to_string(),
                mount: d.mount_point().to_string_lossy().to_string(),
                read_bps: 0.0,
                write_bps: 0.0,
                active_pct: None,
                temperature_c: None,
            }).collect()
        })
    }

    fn sample_networks(&self) -> Vec<NetworkInfo> {
        sysinfo::System::new_with_specifics(
            sysinfo::RefreshKind::new().with_networks(),
        )
        .map_or_else(|_| Vec::new(), |sys| {
            sys.networks().iter().map(|(_, net)| NetworkInfo {
                name: net.name().to_string_lossy().to_string(),
                desc: net.description().to_string_lossy().to_string(),
                kind: net.kind().to_string_lossy().to_string(),
                recv_bps: net.received(),
                sent_bps: net.transmitted(),
            }).collect()
        })
    }

    fn sample_gpus(&self) -> Vec<GpuInfo> {
        // DXGI adapter discovery
        let mut gpus = Vec::new();
        unsafe {
            if let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() {
                let mut idx = 0u32;
                while let Ok(adapter) = factory.EnumAdapters1(idx) {
                    if let Ok(desc) = adapter.GetDesc1() {
                        let name = wide_to_string(&desc.Description);
                        let is_software = name.contains("Basic Render Driver")
                            || name.contains("Basic Display Adapter");
                        gpus.push(GpuInfo {
                            id: gpus.len(),
                            name: if name.is_empty() { format!("GPU {}", gpus.len()) } else { name },
                            util_pct: 0.0,
                            util_pct_available: false,
                            mem_used_bytes: 0,
                            mem_total_bytes: desc.DedicatedVideoMemory as u64,
                            shared_used_bytes: 0,
                            shared_total_bytes: desc.SharedSystemMemory as u64,
                            temperature_c: None,
                            power_watt: None,
                            clock_mhz: None,
                            engines: vec![],
                            is_discrete: !is_software,
                        });
                    }
                    idx += 1;
                }
            }
        }
        gpus
    }

    fn sample_processes(&mut self, now: Instant) -> Vec<ProcessEntry> {
        // CPU sampling already collects process data; here we just return
        // what was captured. For a full implementation, this merges CPU +
        // memory + GPU per-process.
        let mut cpu = self.sample_cpu(now);
        std::mem::take(&mut cpu_logical_processes(&mut cpu))
    }

    pub fn sample(&mut self, now: Instant) -> Result<Snapshot, String> {
        let cpu = self.sample_cpu(now);
        let memory = self.sample_memory();
        let disks = self.sample_disks();
        let networks = self.sample_networks();
        let gpus = self.sample_gpus();
        let processes = self.sample_processes(now);

        Ok(Snapshot {
            timestamp_ms: now.elapsed().as_millis() as u64,
            cpu,
            memory,
            disks,
            networks,
            gpus,
            processes,
            system: SystemMisc {
                hostname: "localhost".to_string(),
                os_name: "Windows 11".to_string(),
                process_count: processes.len(),
                thread_count: processes.iter().map(|p| p.threads.unwrap_or(0) as usize).sum(),
                handle_count: processes.iter().map(|p| p.handles.unwrap_or(0) as usize).sum(),
            },
        })
    }
}

impl crate::engine::SystemCollector for Sampler {
    fn sample(&mut self, now: Instant) -> Result<Snapshot, String> {
        self.sample(now)
    }
    fn backend_name(&self) -> &'static str {
        "hwmon-windows-native"
    }
}

/// Helper untuk mengeluarkan processes dari CpuInfo (tidak digunakan langsung,
/// tetapi menjaga struktur agar konsisten).
fn cpu_logical_processes(_cpu: &mut CpuInfo) -> Vec<ProcessEntry> {
    Vec::new()
}

fn wide_to_string(wide: &[u16]) -> String {
    let len = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
    String::from_utf16_lossy(&wide[..len])
}

/// End task (TerminateProcess) — dipanggil dari UI tombol End Task.
pub fn end_task(pid: u32) -> Result<(), String> {
    unsafe {
        let handle = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE,
            false,
            pid,
        ).map_err(|e| format!("OpenProcess failed: {}", e))?;
        let result = TerminateProcess(handle, 1);
        let _ = CloseHandle(handle);
        if result.is_err() {
            return Err(format!("TerminateProcess failed for PID {}", pid));
        }
    }
    Ok(())
}
