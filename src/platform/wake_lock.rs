use wasm_bindgen::prelude::*;

#[wasm_bindgen(module = "/web/importers.js")]
extern "C" {
    #[wasm_bindgen(js_name = setWakeLock)]
    pub fn set_wake_lock(on: bool);

    #[wasm_bindgen(js_name = vibrate)]
    pub fn vibrate(ms: u32);
}
