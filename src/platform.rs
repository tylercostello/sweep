//! Browser glue (time, randomness, localStorage). Native builds get in-memory stand-ins
//! so the whole game can be unit-tested with `cargo test`.

#[cfg(target_arch = "wasm32")]
mod imp {
    use wasm_bindgen::JsValue;

    pub fn now_ms() -> f64 {
        js_sys::Date::now()
    }
    pub fn random_seed() -> u64 {
        let a = (js_sys::Math::random() * 4294967296.0) as u64;
        let b = (js_sys::Math::random() * 4294967296.0) as u64;
        (a << 32) ^ b ^ (now_ms() as u64)
    }
    pub fn fmt_date(ms: f64) -> String {
        let d = js_sys::Date::new(&JsValue::from_f64(ms));
        super::format_parts(d.get_month(), d.get_date(), d.get_hours(), d.get_minutes())
    }
    fn storage() -> Option<web_sys::Storage> {
        web_sys::window()?.local_storage().ok()?
    }
    pub fn store_get(k: &str) -> Option<String> {
        storage()?.get_item(k).ok()?
    }
    pub fn store_set(k: &str, v: &str) -> bool {
        storage().map(|s| s.set_item(k, v).is_ok()).unwrap_or(false)
    }
    pub fn store_remove(k: &str) {
        if let Some(s) = storage() {
            let _ = s.remove_item(k);
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod imp {
    use std::cell::RefCell;
    use std::collections::HashMap;
    thread_local! {
        static STORE: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
        static SEED: RefCell<u64> = const { RefCell::new(12345) };
    }
    pub fn now_ms() -> f64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as f64)
            .unwrap_or(0.0)
    }
    pub fn random_seed() -> u64 {
        SEED.with(|s| {
            let mut s = s.borrow_mut();
            *s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            *s
        })
    }
    pub fn fmt_date(ms: f64) -> String {
        let mins = (ms / 60000.0) as u64;
        super::format_parts(11, 18, ((mins / 60) % 24) as u32, (mins % 60) as u32)
    }
    pub fn store_get(k: &str) -> Option<String> {
        STORE.with(|s| s.borrow().get(k).cloned())
    }
    pub fn store_set(k: &str, v: &str) -> bool {
        STORE.with(|s| s.borrow_mut().insert(k.to_string(), v.to_string()));
        true
    }
    pub fn store_remove(k: &str) {
        STORE.with(|s| s.borrow_mut().remove(k));
    }
    /// Test helper: seed the native RNG.
    pub fn set_seed(v: u64) {
        SEED.with(|s| *s.borrow_mut() = v);
    }
}

pub use imp::*;

fn format_parts(month: u32, day: u32, hour: u32, min: u32) -> String {
    const MON: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let (h, ap) = match hour {
        0 => (12, "am"),
        1..=11 => (hour, "am"),
        12 => (12, "pm"),
        _ => (hour - 12, "pm"),
    };
    format!("{} {}, {}:{:02} {}", MON[(month % 12) as usize], day, h, min, ap)
}
