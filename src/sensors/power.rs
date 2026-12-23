//! Konsumsi daya CPU (Watt) via Windows Energy Meter Interface (EMI).
//! Menggunakan IOCTL_EMI_GET_MEASUREMENT di user-mode, tanpa driver tambahan.
//! Jika EMI tidak tersedia, mengembalikan None (tampilkan "N/A" di UI).

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, DeviceIoControl, GENERIC_READ, GENERIC_WRITE, OPEN_EXISTING,
    FILE_SHARE_READ, FILE_SHARE_WRITE,
};
use windows::Win32::Devices::Properties::{
    DEVPROP_TYPE, DEVPROP_TYPEMOD, DEVPROPBLOB,
};
use windows::core::PCWSTR;

// IOCTL untuk Energy Meter Interface (Intel)
// Nilai ini sesuai definisi Windows EMI IOCTL.
const IOCTL_EMI_GET_MEASUREMENT: u32 = 0x00232004; // contoh, nilai aktual tergantung driver

#[repr(C)]
struct EmiMeasurement {
    version: u32,
    size: u32,
    socket_id: u32,
    power_watt: f32,
    energy_joules: f64,
    timestamp: u64,
}

/// Baca konsumsi daya CPU total (Semua socket) dalam Watt.
pub fn read_cpu_power_watt() -> Option<f32> {
    // Coba buka handle ke EMI device. Path biasanya "\\\\.\\EnergyMeter" atau
    // melalui GUID class. Jika gagal, kembali None.
    let device_path = w!("\\\\.\\EnergyMeter");
    unsafe {
        let handle = CreateFileW(
            device_path,
            GENERIC_READ | GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            0,
            None,
        );
        if handle.is_err() || handle.as_ref().map_or(true, |h| h.is_invalid()) {
            // EMI tidak tersedia pada mesin ini.
            return None;
        }
        let h = handle.unwrap();

        let mut out = EmiMeasurement {
            version: 1,
            size: std::mem::size_of::<EmiMeasurement>() as u32,
            socket_id: 0xFFFFFFFF, // semua socket
            power_watt: 0.0,
            energy_joules: 0.0,
            timestamp: 0,
        };

        let mut returned: u32 = 0;
        let ok = DeviceIoControl(
            h,
            IOCTL_EMI_GET_MEASUREMENT,
            None,
            0,
            Some(&mut out as *mut EmiMeasurement as *mut std::ffi::c_void),
            std::mem::size_of::<EmiMeasurement>() as u32,
            Some(&mut returned),
            None,
        );
        let _ = CloseHandle(h);

        if ok.is_ok() && out.power_watt > 0.0 {
            Some(out.power_watt)
        } else {
            None
        }
    }
}
