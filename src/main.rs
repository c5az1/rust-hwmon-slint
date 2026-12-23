use slint::ModelRc;
use slint::Model;
use std::collections::VecDeque;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

slint::include_modules!();

mod engine;
mod sensors;
mod model;

use crate::engine::{Engine, SystemCollector};
use crate::engine::sampler::Sampler;
use crate::sensors::{self, SensorReadings};
use crate::model::Snapshot;

const HISTORY_LEN: usize = 60; // 60 sampel × 2 detik = 2 menit riwayat

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter("hwmon_slint=info,warn")
        .init();

    tracing::info!("Hardware & Process Monitor dimulai");

    let ui = AppWindow::new().unwrap();
    let ui_handle = ui.as_weak();

    let (tx, rx) = mpsc::channel::<UiUpdate>();

    // ---- Engine thread: sampling tiap 2 detik ----
    let engine_interval = Duration::from_secs(2);
    thread::spawn(move || {
        let mut engine = Engine::new(Box::new(Sampler::new()), engine_interval);
        tracing::info!("Engine sampling backend: {}", engine.backend_name());

        // Buffer riwayat per metrik (kapasitas 60 = 2 menit)
        let mut hist_cpu: VecDeque<f32> = VecDeque::with_capacity(HISTORY_LEN);
        let mut hist_power: VecDeque<f32> = VecDeque::with_capacity(HISTORY_LEN);
        let mut hist_clock: VecDeque<f32> = VecDeque::with_capacity(HISTORY_LEN);
        let mut hist_mem: VecDeque<f32> = VecDeque::with_capacity(HISTORY_LEN);
        let mut hist_intel_gpu: VecDeque<f32> = VecDeque::with_capacity(HISTORY_LEN);
        let mut hist_dgpu: VecDeque<f32> = VecDeque::with_capacity(HISTORY_LEN);
        let mut hist_net: VecDeque<f32> = VecDeque::with_capacity(HISTORY_LEN);
        let mut hist_disk: VecDeque<f32> = VecDeque::with_capacity(HISTORY_LEN);

        loop {
            match engine.sample_once() {
                Ok(mut snap) => {
                    let sensors = sensors::read_all();
                    sensors::apply_to_snapshot(&mut snap, &sensors);

                    // Push ke riwayat
                    hist_cpu.push_back(snap.cpu.utilization_pct);
                    if hist_cpu.len() > HISTORY_LEN { hist_cpu.pop_front(); }

                    let power = snap.cpu.power_watt.unwrap_or(0.0);
                    hist_power.push_back(power);
                    if hist_power.len() > HISTORY_LEN { hist_power.pop_front(); }

                    let clock_ghz = snap.cpu.freq_mhz / 1000.0;
                    hist_clock.push_back(clock_ghz);
                    if hist_clock.len() > HISTORY_LEN { hist_clock.pop_front(); }

                    let mem_pct = snap.memory.used_pct().unwrap_or(0.0);
                    hist_mem.push_back(mem_pct);
                    if hist_mem.len() > HISTORY_LEN { hist_mem.pop_front(); }

                    let intel_gpu = snap.gpus.iter()
                        .find(|g| !g.is_discrete).or_else(|| snap.gpus.first().cloned());
                    let intel_val = intel_gpu.as_ref().map_or(0.0, |g| g.util_pct);
                    hist_intel_gpu.push_back(intel_val);
                    if hist_intel_gpu.len() > HISTORY_LEN { hist_intel_gpu.pop_front(); }

                    let dgpu = snap.gpus.iter()
                        .find(|g| g.is_discrete && g.id > 0)
                        .or_else(|| snap.gpus.iter().nth(1).cloned());
                    let dgpu_val = dgpu.as_ref().map_or(0.0, |g| g.util_pct);
                    hist_dgpu.push_back(dgpu_val);
                    if hist_dgpu.len() > HISTORY_LEN { hist_dgpu.pop_front(); }

                    let net_recv: f64 = snap.networks.iter().map(|n| n.recv_bps).sum();
                    let net_sent: f64 = snap.networks.iter().map(|n| n.sent_bps).sum();
                    let net_total = (net_recv + net_sent) / (1024.0 * 1024.0);
                    hist_net.push_back(net_total as f32);
                    if hist_net.len() > HISTORY_LEN { hist_net.pop_front(); }

                    let disk_read: f64 = snap.disks.iter().map(|d| d.read_bps).sum();
                    let disk_write: f64 = snap.disks.iter().map(|d| d.write_bps).sum();
                    let disk_total = (disk_read + disk_write) / (1024.0 * 1024.0);
                    hist_disk.push_back(disk_total as f32);
                    if hist_disk.len() > HISTORY_LEN { hist_disk.pop_front(); }

                    // Bangun model proses untuk ListView
                    let processes = build_process_model(&snap.processes);

                    let update = UiUpdate {
                        cpu_text: format_cpu(snap.cpu.utilization_pct, snap.cpu.utilization_pct_available),
                        cpu_power_text: format_power(snap.cpu.power_watt),
                        cpu_clock_text: format_clock(snap.cpu.freq_mhz),
                        mem_text: format_mem_pct(&snap.memory),
                        mem_sub: format_mem_sub(&snap.memory),
                        intel_gpu_text: format_intel_gpu(&intel_gpu),
                        intel_gpu_sub: format_intel_gpu_sub(&intel_gpu),
                        dgpu_text: format_dgpu(&dgpu),
                        dgpu_sub: format_dgpu_sub(&dgpu),
                        net_text: format!("{:.2} MB/s", net_total),
                        disk_text: format!("{:.2} MB/s", disk_total),
                        cpu_spark_path: spark_path(&hist_cpu),
                        cpu_power_spark_path: spark_path(&hist_power),
                        cpu_clock_spark_path: spark_path(&hist_clock),
                        mem_spark_path: spark_path(&hist_mem),
                        intel_gpu_spark_path: spark_path(&hist_intel_gpu),
                        dgpu_spark_path: spark_path(&hist_dgpu),
                        net_spark_path: spark_path(&hist_net),
                        disk_spark_path: spark_path(&hist_disk),
                        processes,
                    };
                    let _ = tx.send(update);
                }
                Err(e) => {
                    tracing::warn!("Sampling gagal: {}", e);
                }
            }

            thread::sleep(engine.interval());
        }
    });

    // ---- UI thread ----
    thread::spawn(move || {
        while let Ok(update) = rx.recv() {
            let ui = ui_handle.clone();
            slint::invoke_from_event_loop(move || {
                let ui = ui.unwrap();

                ui.set_cpu_text(update.cpu_text.into());
                ui.set_cpu_power_text(update.cpu_power_text.into());
                ui.set_cpu_clock_text(update.cpu_clock_text.into());
                ui.set_mem_text(update.mem_text.into());
                ui.set_mem_sub(update.mem_sub.into());
                ui.set_intel_gpu_text(update.intel_gpu_text.into());
                ui.set_intel_gpu_sub(update.intel_gpu_sub.into());
                ui.set_dgpu_text(update.dgpu_text.into());
                ui.set_dgpu_sub(update.dgpu_sub.into());
                ui.set_net_text(update.net_text.into());
                ui.set_disk_text(update.disk_text.into());

                ui.set_cpu_spark_path(update.cpu_spark_path.into());
                ui.set_cpu_power_spark_path(update.cpu_power_spark_path.into());
                ui.set_cpu_clock_spark_path(update.cpu_clock_spark_path.into());
                ui.set_mem_spark_path(update.mem_spark_path.into());
                ui.set_intel_gpu_spark_path(update.intel_gpu_spark_path.into());
                ui.set_dgpu_spark_path(update.dgpu_spark_path.into());
                ui.set_net_spark_path(update.net_spark_path.into());
                ui.set_disk_spark_path(update.disk_spark_path.into());

                ui.set_processes(update.processes.clone());
            }).unwrap();
        }
    });

    // Callback End Task dari UI
    {
        let ui = ui.as_weak();
        ui.on_end_task(move |pid: i32| {
            if let Err(e) = crate::engine::sampler::end_task(pid as u32) {
                tracing::warn!("End task gagal untuk PID {}: {}", pid, e);
            }
            let _ = ui.unwrap();
        });
    }

    // Callback search dari UI (hanya simpan query, filtering dapat ditambahkan nanti)
    {
        ui.on_search_changed(move |query: slint::SharedString| {
            tracing::debug!("Search query: {}", query);
        });
    }

    ui.run().unwrap();
}

#[derive(Clone, Debug)]
struct UiUpdate {
    cpu_text: String,
    cpu_power_text: String,
    cpu_clock_text: String,
    mem_text: String,
    mem_sub: String,
    intel_gpu_text: String,
    intel_gpu_sub: String,
    dgpu_text: String,
    dgpu_sub: String,
    net_text: String,
    disk_text: String,
    cpu_spark_path: String,
    cpu_power_spark_path: String,
    cpu_clock_spark_path: String,
    mem_spark_path: String,
    intel_gpu_spark_path: String,
    dgpu_spark_path: String,
    net_spark_path: String,
    disk_spark_path: String,
    processes: slint::ModelRc<ProcessItem>,
}

// ---------- Format helpers ----------

fn format_cpu(pct: f32, available: bool) -> String {
    if available { format!("{:.1}%", pct) } else { "N/A".to_string() }
}

fn format_power(watt: Option<f32>) -> String {
    match watt { Some(p) => format!("{:.1} W", p), None => "N/A".to_string() }
}

fn format_clock(mhz: f32) -> String {
    if mhz > 0.0 { format!("{:.2} GHz", mhz / 1000.0) } else { "-- GHz".to_string() }
}

fn format_mem_pct(mem: &crate::model::MemoryInfo) -> String {
    if mem.total_bytes > 0 {
        let pct = mem.used_pct().unwrap_or(0.0);
        format!("{:.1}%", pct)
    } else { "N/A".to_string() }
}

fn format_mem_sub(mem: &crate::model::MemoryInfo) -> String {
    if mem.total_bytes > 0 {
        let used_gb = mem.used_bytes as f64 / (1024.0_f64.powi(3));
        let total_gb = mem.total_bytes as f64 / (1024.0_f64.powi(3));
        format!("{:.1}/{:.1} GB", used_gb, total_gb)
    } else { "N/A".to_string() }
}

fn format_intel_gpu(g: &Option<crate::model::GpuInfo>) -> String {
    match g {
        Some(gpu) if gpu.util_pct_available => format!("{:.1}%", gpu.util_pct),
        Some(_) => "N/A".to_string(),
        None => "N/A".to_string(),
    }
}

fn format_intel_gpu_sub(_g: &Option<crate::model::GpuInfo>) -> String {
    "Intel HD".to_string()
}

fn format_dgpu(g: &Option<crate::model::GpuInfo>) -> String {
    match g {
        Some(gpu) => {
            let temp = gpu.temperature_c.map_or_else(|| "N/A".to_string(), |t| format!("{}°C", t as i32));
            let power = gpu.power_watt.map_or_else(|| "N/A".to_string(), |p| format!("{:.1} W", p));
            format!("{} / {}", temp, power)
        }
        None => "N/A".to_string(),
    }
}

fn format_dgpu_sub(_g: &Option<crate::model::GpuInfo>) -> String {
    String::new()
}

/// Buat SVG path untuk sparkline dari buffer riwayat.
/// Path: M x0 y0 L x1 y1 L x2 y2 ... (skala 0..100 px lebar, 0..30 px tinggi)
fn spark_path<T: Copy + Into<f32>>(hist: &VecDeque<T>) -> String {
    let n = hist.len();
    if n < 2 {
        return "M 0 15 L 100 15".to_string();
    }
    // Normalisasi nilai ke 0..1 untuk skala vertikal (viewbox-height = 30)
    let vals: Vec<f32> = hist.iter().map(|v| (*v).into()).collect();
    let max_val = vals.iter().cloned().fold(0.0f32, f32::max);
    let scale = if max_val > 0.0 { 25.0 / max_val } else { 1.0 };
    let step = 100.0 / (n - 1) as f32;

    let mut path = format!("M 0 {}", 15.0 - vals[0] * scale);
    for i in 1..n {
        let x = i as f32 * step;
        let y = 15.0 - vals[i] * scale;
        path.push_str(&format!(" L {} {}", x, y));
    }
    path
}

/// Bangun ModelRc<ProcessItem> dari daftar proses snapshot.
/// ProcessItem adalah tipe yang dihasilkan oleh Slint dari `export struct ProcessItem` di ui/app.slint.
fn build_process_model(procs: &[crate::model::ProcessEntry]) -> slint::ModelRc<ProcessItem> {
    let mut items: Vec<ProcessItem> = Vec::new();
    for p in procs.iter().take(200) {
        let cpu = p.cpu_pct.map_or_else(|| "N/A".to_string(), |c| format!("{:.1}", c));
        let mem_mb = p.mem_bytes as f64 / (1024.0 * 1024.0);
        let ram = format!("{:.1} MB", mem_mb);
        let gpu = p.gpu_util_pct.map_or_else(|| "N/A".to_string(), |g| format!("{:.1}", g));
        items.push(ProcessItem {
            pid: p.pid as i32,
            name: p.display.clone().into(),
            cpu: cpu.into(),
            ram: ram.into(),
            gpu: gpu.into(),
        });
    }
    slint::ModelRc::from(items)
}
