//! Dedicated-VRAM usage — the exact numbers Task Manager shows, with no
//! kernel driver, no admin requirement and no HWiNFO involvement.
//!
//! Two flat data sources, both vendor-neutral:
//!
//!   identity + total : DXGI. EnumAdapters1/GetDesc1 picks the adapter
//!                      with the most dedicated VRAM (the discrete card
//!                      on iGPU+dGPU systems) and yields its kernel LUID
//!                      plus the static total. Once per process — the
//!                      COM object is released immediately, nothing is
//!                      held. (IDXGIAdapter3::QueryVideoMemoryInfo was
//!                      considered and rejected: it reports per-PROCESS
//!                      usage, verified empirically — useless here.)
//!
//!   per-tick usage   : PDH counter `\GPU Adapter Memory(*)\Dedicated
//!                      Usage` (bytes, system-wide per adapter node —
//!                      this is literally Task Manager's data source).
//!                      Added via PdhAddEnglishCounterW so the path
//!                      resolves on any display language. The instance
//!                      whose `luid_0x.._0x.._phys_N` name matches the
//!                      DXGI adapter's LUID is the one we read.
//!
//! The DXGI vtable is spelled out by hand because windows-sys 0.61
//! dropped all COM interfaces. Layout verified against the Windows SDK
//! 10.0.26100 dxgi.h: EnumAdapters1 = factory slot 12, GetDesc1 =
//! adapter slot 10.
//!
//! IID_IDXGIFactory1 = 770aae78-f26f-4dba-a829-253c83d1b387

use std::ffi::c_void;
use windows_sys::Win32::System::Performance::*;

type Hr = i32;
const S_OK: Hr = 0;
/// EnumAdapters1 returns this once the list is exhausted.
const DXGI_ERROR_NOT_FOUND: Hr = 0x887A0002u32 as i32;
/// Microsoft Corporation — the Basic Render / RDP adapters. Never a real
/// VRAM owner; skipping it keeps RDP-only sessions sane.
const VENDOR_MICROSOFT: u32 = 0x1414;

#[repr(C)]
struct Guid {
    d1: u32,
    d2: u16,
    d3: u16,
    d4: [u8; 8],
}

const IID_FACTORY1: Guid = Guid {
    d1: 0x770aae78,
    d2: 0xf26f,
    d3: 0x4dba,
    d4: [0xa8, 0x29, 0x25, 0x3c, 0x83, 0xd1, 0xb3, 0x87],
};

#[repr(C)]
struct AdapterDesc1 {
    description: [u16; 128],
    vendor_id: u32,
    device_id: u32,
    subsys_id: u32,
    revision: u32,
    dedicated_video_memory: u64,
    dedicated_system_memory: u64,
    shared_system_memory: u64,
    luid: u64,
    flags: u32,
    _pad: u32,
}

type ReleaseFn = unsafe extern "system" fn(*mut c_void) -> u32;
type GetDesc1Fn = unsafe extern "system" fn(*mut c_void, *mut AdapterDesc1) -> Hr;
type EnumAdapters1Fn = unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> Hr;

/// IDXGIFactory1 vtable — EnumAdapters1 is slot 12; the leading slots
/// exist purely for positioning. IDXGIAdapter1 shares the IUnknown head
/// (slots 0-2) and adds GetDesc1 at slot 10.
#[repr(C)]
struct Factory1Vtbl {
    slots_0_11: [*const c_void; 12],
    enum_adapters1: EnumAdapters1Fn,
}

#[repr(C)]
struct Adapter1Vtbl {
    query_interface: *const c_void,
    add_ref: *const c_void,
    release: ReleaseFn,
    slots_3_9: [*const c_void; 7],
    get_desc1: GetDesc1Fn,
}

#[link(name = "dxgi", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateDXGIFactory1(riid: *const Guid, factory: *mut *mut c_void) -> Hr;
}

/// One snapshot of the chosen adapter's VRAM state.
#[derive(Debug, Clone, Copy)]
pub struct VramSample {
    pub used_gb: f64,
    pub total_gb: f64,
}

unsafe fn com_release(obj: *mut c_void) {
    if obj.is_null() {
        return;
    }
    // slots 0-2 are IUnknown on every COM object — reading Release
    // through the adapter-shaped vtable is valid for either object type
    let vt = obj as *const *const Adapter1Vtbl;
    unsafe { (((*vt).read()).release)(obj) };
}

/// Static adapter identity resolved once at startup.
struct AdapterId {
    /// lowercase hex tag matching the PDH instance name, e.g.
    /// "0x00000000_0x0000e783" (luid high/low parts)
    luid_tag: String,
    total_bytes: u64,
    name: String,
}

/// Locate the adapter with the largest dedicated VRAM. None when no real
/// GPU exists. Every COM object is released before returning.
fn resolve_adapter() -> Option<AdapterId> {
    unsafe {
        let mut factory: *mut c_void = std::ptr::null_mut();
        if CreateDXGIFactory1(&IID_FACTORY1, &mut factory) != S_OK || factory.is_null() {
            return None;
        }
        let fvt = factory as *const *const Factory1Vtbl;
        let enum1 = ((*fvt).read()).enum_adapters1;
        let mut best: Option<AdapterId> = None;
        for i in 0..32u32 {
            let mut ad: *mut c_void = std::ptr::null_mut();
            let hr = enum1(factory, i, &mut ad);
            if hr == DXGI_ERROR_NOT_FOUND || ad.is_null() {
                break;
            }
            let avt = ad as *const *const Adapter1Vtbl;
            let mut desc: AdapterDesc1 = std::mem::zeroed();
            let ok = (((*avt).read()).get_desc1)(ad, &mut desc) == S_OK;
            com_release(ad);
            if !ok || desc.vendor_id == VENDOR_MICROSOFT || desc.dedicated_video_memory == 0 {
                continue;
            }
            let nul = desc
                .description
                .iter()
                .position(|c| *c == 0)
                .unwrap_or(128);
            let name = String::from_utf16_lossy(&desc.description[..nul])
                .trim()
                .to_string();
            // LUID little-endian layout: low u32 first, high i32 second —
            // the PDH instance prints high then low, 8 hex digits each
            let lo = desc.luid as u32;
            let hi = (desc.luid >> 32) as u32;
            let id = AdapterId {
                luid_tag: format!("0x{hi:08x}_0x{lo:08x}"),
                total_bytes: desc.dedicated_video_memory,
                name,
            };
            let better = match &best {
                None => true,
                Some(b) => id.total_bytes > b.total_bytes,
            };
            if better {
                best = Some(id);
            }
        }
        com_release(factory);
        best
    }
}

/// PDH-backed VRAM usage tracker for the discrete adapter. Cheap enough
/// to poll every sensor tick (one collect + one formatted-array read).
pub struct VramTracker {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
    id: AdapterId,
}

// PDH handles are opaque process-wide handles — no thread affinity.
unsafe impl Send for VramTracker {}

impl VramTracker {
    pub fn new() -> Option<Self> {
        let id = resolve_adapter()?;
        unsafe {
            let mut query: PDH_HQUERY = std::ptr::null_mut();
            if PdhOpenQueryW(std::ptr::null(), 0, &mut query) != 0 || query.is_null() {
                return None;
            }
            let path: Vec<u16> = "\\GPU Adapter Memory(*)\\Dedicated Usage\0"
                .encode_utf16()
                .collect();
            let mut counter: PDH_HCOUNTER = std::ptr::null_mut();
            // English-counter variant — immune to display-language
            // localization of counter object names
            if PdhAddEnglishCounterW(query, path.as_ptr(), 0, &mut counter) != 0
                || counter.is_null()
            {
                PdhCloseQuery(query);
                return None;
            }
            // prime the counter instance list — the first collect can
            // come back empty on a cold query
            let _ = PdhCollectQueryData(query);
            crate::sensors::slog(&format!(
                "vram: tracking {} ({:.1} GB dedicated, luid {})",
                id.name,
                id.total_bytes as f64 / 1073741824.0,
                id.luid_tag
            ));
            Some(Self {
                query,
                counter,
                id,
            })
        }
    }

    /// Current usage of the tracked adapter. None = counter/instance
    /// missing this round (driver reload, GPU disabled) — the widget
    /// layer renders "---" rather than a stale number.
    pub fn sample(&mut self) -> Option<VramSample> {
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return None;
            }
            // two-call sizing dance for the formatted array
            let mut size = 0u32;
            let mut count = 0u32;
            let rc = PdhGetFormattedCounterArrayW(
                self.counter,
                PDH_FMT_LARGE,
                &mut size,
                &mut count,
                std::ptr::null_mut(),
            );
            if rc != PDH_MORE_DATA || size == 0 {
                return None;
            }
            let mut buf = vec![0u8; size as usize];
            let rc = PdhGetFormattedCounterArrayW(
                self.counter,
                PDH_FMT_LARGE,
                &mut size,
                &mut count,
                buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W,
            );
            if rc != 0 {
                return None;
            }
            let items = std::slice::from_raw_parts(
                buf.as_ptr() as *const PDH_FMT_COUNTERVALUE_ITEM_W,
                count as usize,
            );
            // sum every phys_N node of the matching adapter (multi-node
            // cards are rare but real — e.g. some datacenter parts)
            let mut bytes = 0u64;
            let mut found = false;
            for it in items {
                if it.szName.is_null() {
                    continue;
                }
                let mut len = 0usize;
                while *it.szName.add(len) != 0 {
                    len += 1;
                }
                let name = String::from_utf16_lossy(std::slice::from_raw_parts(it.szName, len))
                    .to_lowercase();
                if name.contains(&self.id.luid_tag) {
                    found = true;
                    if it.FmtValue.CStatus == PDH_CSTATUS_VALID_DATA {
                        bytes = bytes.saturating_add(it.FmtValue.Anonymous.largeValue as u64);
                    }
                }
            }
            if !found {
                return None;
            }
            Some(VramSample {
                used_gb: bytes as f64 / 1073741824.0,
                total_gb: self.id.total_bytes as f64 / 1073741824.0,
            })
        }
    }
}

impl Drop for VramTracker {
    fn drop(&mut self) {
        unsafe {
            if !self.query.is_null() {
                PdhCloseQuery(self.query);
            }
        }
    }
}

impl std::fmt::Debug for VramTracker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "VramTracker({})", self.id.name)
    }
}
