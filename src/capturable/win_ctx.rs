use std::mem::zeroed;
use std::{mem, ptr};
use winapi::shared::dxgi::{
    CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory1, IDXGIOutput, IID_IDXGIFactory1,
    DXGI_OUTPUT_DESC,
};

use winapi::shared::windef::*;
use winapi::shared::winerror::*;
use winapi::um::wingdi::DEVMODEW;
use winapi::um::winuser::*;
use wio::com::ComPtr;

pub fn normalize_refresh_hz(raw_hz: u32) -> u32 {
    match raw_hz {
        59 => 60,
        119 => 120,
        143 => 144,
        164 => 165,
        239 => 240,
        359 => 360,
        other => other,
    }
}

pub fn query_display_refresh_hz(device_name: &[u16]) -> Option<u32> {
    if device_name.is_empty() || device_name[0] == 0 {
        return None;
    }
    unsafe {
        let mut dm: DEVMODEW = mem::zeroed();
        dm.dmSize = mem::size_of::<DEVMODEW>() as u16;
        if EnumDisplaySettingsW(device_name.as_ptr(), ENUM_CURRENT_SETTINGS, &mut dm) != 0
            && dm.dmDisplayFrequency > 1
        {
            Some(normalize_refresh_hz(dm.dmDisplayFrequency))
        } else {
            None
        }
    }
}

// from https://github.com/bryal/dxgcap-rs/blob/009b746d1c19c4c10921dd469eaee483db6aa002/src/lib.r
fn hr_failed(hr: HRESULT) -> bool {
    hr < 0
}

fn create_dxgi_factory_1() -> ComPtr<IDXGIFactory1> {
    unsafe {
        let mut factory = ptr::null_mut();
        let hr = CreateDXGIFactory1(&IID_IDXGIFactory1, &mut factory);
        if hr_failed(hr) {
            panic!("Failed to create DXGIFactory1, {:x}", hr)
        } else {
            ComPtr::from_raw(factory as *mut IDXGIFactory1)
        }
    }
}

fn get_adapter_outputs(adapter: &IDXGIAdapter1) -> Vec<ComPtr<IDXGIOutput>> {
    let mut outputs = Vec::new();
    for i in 0.. {
        unsafe {
            let mut output = ptr::null_mut();
            if hr_failed(adapter.EnumOutputs(i, &mut output)) {
                break;
            } else {
                let mut out_desc = zeroed();
                (*output).GetDesc(&mut out_desc);
                if out_desc.AttachedToDesktop != 0 {
                    outputs.push(ComPtr::from_raw(output))
                } else {
                    break;
                }
            }
        }
    }
    outputs
}

#[derive(Clone)]
pub struct WinCtx {
    outputs: Vec<DXGI_OUTPUT_DESC>,
    union_rect: RECT,
}

impl WinCtx {
    pub fn new() -> WinCtx {
        let mut desktops: Vec<DXGI_OUTPUT_DESC> = Vec::new();
        let mut union: RECT;
        unsafe {
            union = mem::zeroed();
            let factory = create_dxgi_factory_1();
            for a in 0.. {
                let mut adapter = ptr::null_mut();
                if factory.EnumAdapters1(a, &mut adapter) == DXGI_ERROR_NOT_FOUND {
                    break;
                }
                let adp = ComPtr::from_raw(adapter);
                let outputs = get_adapter_outputs(&adp);
                for o in outputs {
                    let mut desc: DXGI_OUTPUT_DESC = mem::zeroed();
                    o.GetDesc(ptr::addr_of_mut!(desc));
                    desktops.push(desc);
                    UnionRect(
                        ptr::addr_of_mut!(union),
                        ptr::addr_of!(union),
                        ptr::addr_of!(desc.DesktopCoordinates),
                    );
                }
            }
        }
        WinCtx {
            outputs: desktops,
            union_rect: union,
        }
    }
    pub fn get_outputs(&self) -> &Vec<DXGI_OUTPUT_DESC> {
        &self.outputs
    }
    pub fn get_union_rect(&self) -> &RECT {
        &self.union_rect
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normalize_refresh_hz() {
        assert_eq!(normalize_refresh_hz(59), 60);
        assert_eq!(normalize_refresh_hz(60), 60);
        assert_eq!(normalize_refresh_hz(119), 120);
        assert_eq!(normalize_refresh_hz(143), 144);
        assert_eq!(normalize_refresh_hz(164), 165);
        assert_eq!(normalize_refresh_hz(239), 240);
        assert_eq!(normalize_refresh_hz(359), 360);
        assert_eq!(normalize_refresh_hz(75), 75);
    }

    #[test]
    fn test_query_current_monitors_refresh_hz() {
        let ctx = WinCtx::new();
        for o in ctx.get_outputs() {
            let hz = query_display_refresh_hz(&o.DeviceName);
            assert!(
                matches!(hz, Some(r) if (24..=1000).contains(&r)),
                "unexpected monitor refresh rate: {hz:?}"
            );
        }
        let capturables = crate::capturable::get_capturables();
        if !ctx.get_outputs().is_empty() {
            assert!(!capturables.is_empty());
            for c in &capturables {
                assert!(
                    c.name().contains("Hz"),
                    "expected capturable name to include refresh rate: {}",
                    c.name()
                );
            }
        }
    }
}
