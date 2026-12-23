//! Multi-GPU sensor: NVIDIA via NVML, Intel/AMD fallback via PDH/DXGI (D3DKMT).
//! Suhu, daya, dan clock per adapter.

use nvml_wrapper::{Nvml, Device};
use windows::core::w;
use crate::model::GpuInfo;

/// Baca semua sensor GPU yang tersedia.
pub fn read_all_gpu_sensors() -> Vec<crate::sensors::GpuSensor> {
    let mut sensors = Vec::new();

    // 1. NVIDIA via NVML
    if let Ok(nvml) = Nvml::init() {
        if let Ok(devices) = nvml.device_count() {
            for i in 0..devices {
                if let Ok(device) = nvml.device_by_index(i) {
                    let temp = device.temperature(nvml_wrapper::enum_wrappers::device::TemperatureSensor::Gpu).ok().map(|t| t as f32);
                    let power = device.power_usage().ok().map(|p| p as f32 / 1000.0); // mW -> W
                    let clock = device.clock_info(nvml_wrapper::enum_wrappers::device::Clock::Graphics).ok().map(|c| c as f32);
                    sensors.push(crate::sensors::GpuSensor {
                        gpu_id: i as usize,
                        temperature_c: temp,
                        power_watt: power,
                        clock_mhz: clock,
                    });
                }
            }
        }
    }

    // 2. Fallback untuk Intel/AMD via D3DKMT (temperature dari KMTQAITYPE_ADAPTERPERFDATA)
    // Ini dilakukan di engine sampler (dxgi + d3dkmt); di sini kita tambahkan placeholder

    sensors
}

/// Coba baca suhu GPU Intel/AMD via D3DKMT (mirip taskman gpu.rs query_adapter_temperature).
pub fn read_gpu_temp_d3dkmt() -> Option<f32> {
    // D3DKMT memerlukan gdi32.dll function pointers; implementasi penuh
    // ada di taskman. Di sini stub yang aman (None = tidak tersedia).
    let _ = unsafe { windows::Win32::System::LibraryLoader::LoadLibraryW(w!("gdi32.dll")) };
    None
}
