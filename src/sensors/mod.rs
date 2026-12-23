pub mod power;
pub mod gpu;
pub mod storage;

use crate::model::{GpuInfo, DiskInfo};

/// Hasil pembacaan sensor tambahan (di luar snapshot engine utama).
#[derive(Debug, Clone, Default)]
pub struct SensorReadings {
    pub cpu_power_watt: Option<f32>,
    pub gpu_temps: Vec<GpuSensor>,
    pub disk_temps: Vec<DiskTemp>,
}

/// Sensor suhu/daya per GPU.
#[derive(Debug, Clone)]
pub struct GpuSensor {
    pub gpu_id: usize,
    pub temperature_c: Option<f32>,
    pub power_watt: Option<f32>,
    pub clock_mhz: Option<f32>,
}

#[derive(Debug, Clone)]
pub struct DiskTemp {
    pub mount: String,
    pub temperature_c: Option<f32>,
}

/// Gabungkan hasil sensor ke Snapshot yang sudah ada.
pub fn apply_to_snapshot(snap: &mut crate::model::Snapshot, sensors: &SensorReadings) {
    // CPU power
    if let Some(power) = sensors.cpu_power_watt {
        snap.cpu.power_watt = Some(power);
    }

    // GPU suhu/daya/clock — cocokkan berdasarkan id
    for gs in &sensors.gpu_temps {
        if let Some(gpu) = snap.gpus.iter_mut().find(|g| g.id == gs.gpu_id) {
            gpu.temperature_c = gs.temperature_c;
            gpu.power_watt = gs.power_watt;
            gpu.clock_mhz = gs.clock_mhz;
        }
    }

    // Disk suhu
    for dt in &sensors.disk_temps {
        if let Some(disk) = snap.disks.iter_mut().find(|d| d.mount == dt.mount) {
            disk.temperature_c = dt.temperature_c;
        }
    }
}

/// Baca semua sensor tambahan (dipanggil tiap 2 detik di engine thread).
pub fn read_all() -> SensorReadings {
    let mut readings = SensorReadings::default();

    // CPU power via EMI
    readings.cpu_power_watt = power::read_cpu_power_watt();

    // GPU via NVML + PDH/DXGI fallback
    readings.gpu_temps = gpu::read_all_gpu_sensors();

    // Disk temperature via storage IOCTL
    readings.disk_temps = storage::read_disk_temperatures();

    readings
}
