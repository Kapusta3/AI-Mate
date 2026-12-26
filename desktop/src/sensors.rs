use libloading::Library;
use serde_json::{json, Value};
use std::sync::{Mutex, OnceLock};

type Device = *mut std::ffi::c_void;
type Query = unsafe extern "C" fn(Device, *mut u32) -> i32;

// Load NVIDIA's driver once. Never start nvidia-smi on the UI refresh path.
fn driver() -> Option<&'static Library> {
    static LIB: OnceLock<Option<Library>> = OnceLock::new();
    LIB.get_or_init(|| unsafe {
        let lib = Library::new(r"C:\Windows\System32\nvml.dll").ok()?;
        let init = lib
            .get::<unsafe extern "C" fn() -> i32>(b"nvmlInit_v2")
            .ok()?;
        (init() == 0).then_some(lib)
    })
    .as_ref()
}
fn gpu(v: &mut Value) -> Option<()> {
    let lib = driver()?;
    // NVML returns an opaque handle. Utilization is a pair of unsigned ints,
    // memory v1 has three unsigned long long counters (total, free, used).
    unsafe {
        let get = lib
            .get::<unsafe extern "C" fn(u32, *mut Device) -> i32>(b"nvmlDeviceGetHandleByIndex_v2")
            .ok()?;
        let mut dev = std::ptr::null_mut();
        if get(0, &mut dev) != 0 {
            return None;
        }
        let mut rates = [0u32; 2];
        if let Ok(f) = lib.get::<Query>(b"nvmlDeviceGetUtilizationRates") {
            if f(dev, rates.as_mut_ptr()) == 0 {
                v["gpu"] = json!(rates[0])
            }
        }
        let mut n = 0;
        if let Ok(f) = lib
            .get::<unsafe extern "C" fn(Device, u32, *mut u32) -> i32>(b"nvmlDeviceGetTemperature")
        {
            if f(dev, 0, &mut n) == 0 {
                v["temp"] = json!(n)
            }
        }
        if let Ok(f) = lib.get::<Query>(b"nvmlDeviceGetFanSpeed") {
            if f(dev, &mut n) == 0 {
                v["fan"] = json!(n)
            }
        }
        let mut mem = [0u64; 3];
        if let Ok(f) =
            lib.get::<unsafe extern "C" fn(Device, *mut u64) -> i32>(b"nvmlDeviceGetMemoryInfo")
        {
            if f(dev, mem.as_mut_ptr()) == 0 {
                v["vram"] = json!(mem[2] >> 20)
            }
        }
    }
    Some(())
}
pub fn sample() -> Value {
    static CPU: Mutex<Option<(u64, u64)>> = Mutex::new(None);
    let mut v = super::feeds::metrics(&mut CPU.lock().unwrap());
    gpu(&mut v);
    v
}
#[test]
fn live_sample() {
    let v = sample();
    println!("{v}");
    assert!(v["ram"].as_u64().unwrap() <= 100);
}
