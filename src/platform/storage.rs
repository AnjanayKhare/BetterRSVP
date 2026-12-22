use wasm_bindgen::prelude::*;

use crate::core::entities::EntityOverrides;
use crate::core::models::{BookMeta, Prefs};

const PREFS_KEY: &str = "rsvp:prefs";

#[wasm_bindgen(module = "/web/idb.js")]
extern "C" {
    #[wasm_bindgen(js_name = dbPut, catch)]
    async fn js_db_put(meta: JsValue, text: &str) -> Result<(), JsValue>;

    #[wasm_bindgen(js_name = dbMetas, catch)]
    async fn js_db_metas() -> Result<JsValue, JsValue>;

    #[wasm_bindgen(js_name = dbGet, catch)]
    async fn js_db_get(id: &str) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(js_name = dbDelete, catch)]
    async fn js_db_delete(id: &str) -> Result<(), JsValue>;
}

/// Reads a string from `localStorage`, returning `None` if unavailable.
pub fn local_get(key: &str) -> Option<String> {
    let window = web_sys::window()?;
    let storage = window.local_storage().ok()??;
    storage.get_item(key).ok()?
}

/// Writes a string to `localStorage`, ignoring quota/privacy errors.
pub fn local_set(key: &str, value: &str) {
    if let Some(window) = web_sys::window() {
        if let Ok(Some(storage)) = window.local_storage() {
            let _ = storage.set_item(key, value);
        }
    }
}

/// Removes a key from `localStorage`.
pub fn local_remove(key: &str) {
    if let Some(window) = web_sys::window() {
        if let Ok(Some(storage)) = window.local_storage() {
            let _ = storage.remove_item(key);
        }
    }
}

pub fn load_prefs() -> Prefs {
    local_get(PREFS_KEY)
        .and_then(|json| serde_json::from_str::<Prefs>(&json).ok())
        .unwrap_or_default()
}

pub fn save_prefs(prefs: &Prefs) {
    if let Ok(json) = serde_json::to_string(prefs) {
        local_set(PREFS_KEY, &json);
    }
}

pub fn load_position(book_id: &str) -> usize {
    local_get(&format!("rsvp:{book_id}"))
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0)
}

pub fn load_timestamp(book_id: &str) -> f64 {
    local_get(&format!("rsvpt:{book_id}"))
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(0.0)
}

pub fn save_progress(book_id: &str, idx: usize, now_ms: f64) {
    local_set(&format!("rsvp:{book_id}"), &idx.to_string());
    local_set(&format!("rsvpt:{book_id}"), &format!("{now_ms:.0}"));
}

pub fn delete_progress(book_id: &str) {
    local_remove(&format!("rsvp:{book_id}"));
    local_remove(&format!("rsvpt:{book_id}"));
    local_remove(&format!("rsvpe:{book_id}"));
}

pub fn load_entity_overrides(book_id: &str) -> EntityOverrides {
    local_get(&format!("rsvpe:{book_id}"))
        .and_then(|json| serde_json::from_str::<EntityOverrides>(&json).ok())
        .unwrap_or_default()
}

pub fn save_entity_overrides(book_id: &str, overrides: &EntityOverrides) {
    if let Ok(json) = serde_json::to_string(overrides) {
        local_set(&format!("rsvpe:{book_id}"), &json);
    }
}

pub async fn db_put(meta: &BookMeta, text: &str) -> Result<(), JsValue> {
    let js_meta = serde_wasm_bindgen::to_value(meta)?;
    js_db_put(js_meta, text).await
}

pub async fn db_list_metas() -> Vec<BookMeta> {
    match js_db_metas().await {
        Ok(value) => serde_wasm_bindgen::from_value(value).unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

/// Returns `(BookMeta, raw_text)` for a given book ID.
pub async fn db_get_book(id: &str) -> Result<(BookMeta, String), JsValue> {
    let value = js_db_get(id).await?;
    #[derive(serde::Deserialize)]
    struct Entry {
        meta: BookMeta,
        text: String,
    }
    let entry: Entry = serde_wasm_bindgen::from_value(value)?;
    Ok((entry.meta, entry.text))
}

pub async fn db_delete_book(id: &str) {
    let _ = js_db_delete(id).await;
    delete_progress(id);
}
