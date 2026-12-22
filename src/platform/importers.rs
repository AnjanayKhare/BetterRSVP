use js_sys::Function;
use wasm_bindgen::prelude::*;
use web_sys::File;

use crate::core::models::ImportedDocument;

#[wasm_bindgen(module = "/web/importers.js")]
extern "C" {
    #[wasm_bindgen(js_name = importDocument, catch)]
    async fn js_import_document(file: &File, on_status: &Function) -> Result<JsValue, JsValue>;
}

/// Imports a PDF, EPUB, or TXT `File` via the thin JS interop module (`pdf.js` / `JSZip`).
pub async fn import_file(file: &File, on_status: &Function) -> Result<ImportedDocument, JsValue> {
    let value = js_import_document(file, on_status).await?;
    let doc: ImportedDocument = serde_wasm_bindgen::from_value(value)?;
    Ok(doc)
}
