use std::rc::Rc;

use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::Event;

use crate::core::navigation::format_shelf_eta;
use crate::platform::storage;
use crate::ui::app::App;
use crate::ui::dom;

/// Fetches library metadata from IndexedDB and renders the shelf cards.
pub fn render_shelf(app: Rc<App>) {
    spawn_local(async move {
        let mut metas = storage::db_list_metas().await;
        metas.sort_by(|a, b| {
            let ta = storage::load_timestamp(&a.id);
            let tb = storage::load_timestamp(&b.id);
            let ka = if ta > 0.0 { ta } else { a.added };
            let kb = if tb > 0.0 { tb } else { b.added };
            kb.partial_cmp(&ka).unwrap_or(std::cmp::Ordering::Equal)
        });

        let container = dom::el("shelf");
        container.set_text_content(None);
        if metas.is_empty() {
            return;
        }

        let heading = dom::create("p");
        heading.set_class_name("hint");
        heading.set_text_content(Some("Your library"));
        let _ = container.append_child(&heading);

        let wpm = app.state.borrow().prefs.wpm;

        for meta in metas {
            let pos = storage::load_position(&meta.id);
            let denom = meta.n.saturating_sub(1).max(1) as f64;
            let pct = ((pos as f64 / denom) * 100.0).round() as u32;
            let eta = format_shelf_eta(meta.n.saturating_sub(pos), wpm);

            let card = dom::create("div");
            card.set_class_name("bk");

            let info = dom::create("div");
            let title = dom::create("b");
            title.set_text_content(Some(meta.display_title()));
            let sub = dom::create("small");
            sub.set_text_content(Some(&format!("{pct}% · {eta}")));

            let bar = dom::create("div");
            bar.set_class_name("bar");
            let fill = dom::create("i");
            let _ = fill.style().set_property("width", &format!("{pct}%"));
            let _ = bar.append_child(&fill);

            let _ = info.append_child(&title);
            let _ = info.append_child(&sub);
            let _ = info.append_child(&bar);

            let remove_btn = dom::create("button");
            remove_btn.set_text_content(Some("✕"));
            let _ = remove_btn.set_attribute("aria-label", "Remove");

            let id_for_remove = meta.id.clone();
            let app_for_remove = app.clone();
            let on_remove = Closure::wrap(Box::new(move |e: Event| {
                e.stop_propagation();
                let id = id_for_remove.clone();
                let app_inner = app_for_remove.clone();
                spawn_local(async move {
                    storage::db_delete_book(&id).await;
                    render_shelf(app_inner);
                });
            }) as Box<dyn FnMut(Event)>);
            remove_btn.set_onclick(Some(on_remove.as_ref().unchecked_ref()));
            on_remove.forget();

            let id_for_open = meta.id.clone();
            let app_for_open = app.clone();
            let on_open = Closure::wrap(Box::new(move |_e: Event| {
                app_for_open.open_saved_book(id_for_open.clone());
            }) as Box<dyn FnMut(Event)>);
            card.set_onclick(Some(on_open.as_ref().unchecked_ref()));
            on_open.forget();

            let _ = card.append_child(&info);
            let _ = card.append_child(&remove_btn);
            let _ = container.append_child(&card);
        }
    });
}
