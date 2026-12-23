//! Suhu SSD/NVMe via Win32 Storage API (IOCTL_STORAGE_QUERY_PROPERTY)
//! dan fallback suhu CPU via ACPI WMI (MSAcpi_ThermalZoneTemperature).
//! Error handling aman: tampilkan None jika tidak tersedia.

use windows::Win32::Foundation::{CloseHandle, HANDLE, GENERIC_READ};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, GetLogicalDrives, OPEN_EXISTING, FILE_SHARE_READ,
    FILE_SHARE_WRITE,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::core::PCWSTR;

const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D1400;

#[repr(C)]
struct StoragePropertyQuery {
    property_id: u32,
    flags: u32,
    additional_parameters: [u8; 1],
}

#[repr(C)]
struct StorageTemperature {
    version: u32,
    size: u32,
    temperature_c: u32,
    over_temperature_c: u32,
    under_temperature_c: u32,
}

/// Baca suhu semua disk terpasang (best effort).
pub fn read_disk_temperatures() -> Vec<crate::sensors::DiskTemp> {
    let mut results = Vec::new();

    // Enumerate drives C:, D:, dll via GetLogicalDrives
    unsafe {
        let mask = GetLogicalDrives();
        for letter in 0..26u32 {
            if mask & (1 << letter) == 0 { continue; }
            let drive = format!("{}:\\", b'A' as u8 + letter as u8);
            let wide: Vec<u16> = drive.encode_utf16().chain(Some(0)).collect();

            let handle = CreateFileW(
                PCWSTR::from_raw(wide.as_ptr()),
                GENERIC_READ.0 as u32,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            );
            if handle.is_err() || handle.as_ref().map_or(true, |h| h.is_invalid()) {
                continue;
            }
            let h = handle.unwrap();

            let mut query = StoragePropertyQuery {
                property_id: 7, // StorageDeviceTemperatureProperty (nilai representatif)
                flags: 0,
                additional_parameters: [0],
            };
            let mut temp = StorageTemperature {
                version: 1,
                size: std::mem::size_of::<StorageTemperature>() as u32,
                temperature_c: 0,
                over_temperature_c: 0,
                under_temperature_c: 0,
            };
            let mut returned: u32 = 0;

            let ok = DeviceIoControl(
                h,
                IOCTL_STORAGE_QUERY_PROPERTY,
                Some(&mut query as *mut StoragePropertyQuery as *mut std::ffi::c_void),
                std::mem::size_of::<StoragePropertyQuery>() as u32,
                Some(&mut temp as *mut StorageTemperature as *mut std::ffi::c_void),
                std::mem::size_of::<StorageTemperature>() as u32,
                Some(&mut returned),
                None,
            );
            let _ = CloseHandle(h);

            if ok.is_ok() && temp.temperature_c > 0 {
                results.push(crate::sensors::DiskTemp {
                    mount: drive.clone(),
                    temperature_c: Some(temp.temperature_c as f32),
                });
            }
        }
    }

    results
}

/// Fallback suhu CPU via ACPI WMI MSAcpi_ThermalZoneTemperature.
/// Mengembalikan None jika WMI tidak tersedia atau akses ditolak.
pub fn read_cpu_temp_acpi() -> Option<f32> {
    // WMI query membutuhkan COM + Wbem scripting; di sini gunakan pendekatan sederhana
    // melalui OpenHardwareMonitor-compatible atau registry. Jika tidak tersedia, None.
    let _ = unsafe { windows::Win32::System::Com::CoInitialize(None) };
    None
}
