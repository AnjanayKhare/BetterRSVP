//! Non-intrusive Look-Behind entity card displaying character aliases, last-seen
//! page gap, previous & first appearance snippets, editable 1-line note, and 1-tap
//! alias merging.

use std::rc::Rc;

use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use web_sys::Event;

use crate::core::memory::FlashbackCard;
use crate::platform::storage;
use crate::ui::app::App;
use crate::ui::{dom, stage};

/// Opens the Look-Behind card for the entity at or shortly before the current word.
pub fn open_for_current(app: &Rc<App>) {
    let card = {
        let mut state = app.state.borrow_mut();
        let card = state.flashback_for_current(18);
        if let Some(ref c) = card {
            state.prefs.calibration.record_entity_lookup(c.recall_prob);
            storage::save_prefs(&state.prefs);
        }
        card
    };

    match card {
        Some(c) => {
            app.pause();
            render_card(app, &c);
            dom::toggle_class(&dom::el("entityCard"), "on", true);
        }
        None => {
            stage::toast("No character nearby");
        }
    }
}

/// Opens the Look-Behind card for a specific entity ID (e.g., from whisper chip or Cast tab).
pub fn open_for_entity(app: &Rc<App>, entity_id: usize) {
    let card = {
        let mut state = app.state.borrow_mut();
        let card = state.flashback_for_entity(entity_id);
        if let Some(ref c) = card {
            state.prefs.calibration.record_entity_lookup(c.recall_prob);
            storage::save_prefs(&state.prefs);
        }
        card
    };

    if let Some(c) = card {
        app.pause();
        render_card(app, &c);
        dom::toggle_class(&dom::el("entityCard"), "on", true);
    }
}

pub fn close_card() {
    dom::toggle_class(&dom::el("entityCard"), "on", false);
}

fn render_card(app: &Rc<App>, card: &FlashbackCard) {
    let root = dom::el("entityCard");
    root.set_text_content(None);

    // Header row
    let header = dom::create("div");
    header.set_class_name("ec-head");

    let title = dom::create("b");
    title.set_text_content(Some(&card.canonical));

    let close_btn = dom::create("button");
    close_btn.set_class_name("ec-close");
    close_btn.set_text_content(Some("✕"));
    let _ = close_btn.set_attribute("aria-label", "Close");
    let on_close = Closure::wrap(Box::new(|_: Event| close_card()) as Box<dyn FnMut(Event)>);
    close_btn.set_onclick(Some(on_close.as_ref().unchecked_ref()));
    on_close.forget();

    let _ = header.append_child(&title);
    let _ = header.append_child(&close_btn);
    let _ = root.append_child(&header);

    // Meta line: last seen gap + total mentions + recall %
    let meta = dom::create("p");
    meta.set_class_name("ec-meta");
    let meta_text = match card.last_seen_page {
        Some(pg) if card.pages_ago > 0 => format!(
            "Last seen p. {pg} ({} pp. ago) · {} mentions",
            card.pages_ago, card.total_mentions
        ),
        Some(pg) => format!("Last seen p. {pg} · {} mentions", card.total_mentions),
        None => format!("First appearance · {} mentions in book", card.total_mentions),
    };
    meta.set_text_content(Some(&meta_text));
    let _ = root.append_child(&meta);

    // Alias pills
    if !card.aliases.is_empty() {
        let alias_row = dom::create("div");
        alias_row.set_class_name("ec-aliases");
        for alias in &card.aliases {
            let pill = dom::create("span");
            pill.set_class_name("ec-pill");
            pill.set_text_content(Some(alias));
            let _ = alias_row.append_child(&pill);
        }
        let _ = root.append_child(&alias_row);
    }

    // Previous appearance snippet
    if let (Some(prev_text), Some(prev_idx), Some(prev_pg)) = (
        card.prev_snippet.as_ref(),
        card.last_seen_idx,
        card.last_seen_page,
    ) {
        let block = build_snippet_block(
            app,
            &format!("Previous appearance (p. {prev_pg})"),
            prev_text,
            prev_idx,
        );
        let _ = root.append_child(&block);
    }

    // First introduction snippet
    let first_block = build_snippet_block(
        app,
        &format!("First introduced (p. {})", card.first_page),
        &card.first_snippet,
        card.first_idx,
    );
    let _ = root.append_child(&first_block);

    // Editable 1-line memory note
    let note_row = dom::create("div");
    note_row.set_class_name("ec-note-row");

    let note_input: web_sys::HtmlInputElement = dom::create("input").unchecked_into();
    note_input.set_type("text");
    note_input.set_placeholder("Add a 1-line note (e.g. student, pawned watch)…");
    note_input.set_value(&card.note);

    let save_btn = dom::create("button");
    save_btn.set_class_name("pri");
    save_btn.set_text_content(Some("Save"));

    let canonical_for_note = card.canonical.clone();
    let app_for_note = app.clone();
    let input_ref = note_input.clone();
    let on_save = Closure::wrap(Box::new(move |_: Event| {
        let text = input_ref.value().trim().to_string();
        let book_id = {
            let mut state = app_for_note.state.borrow_mut();
            if text.is_empty() {
                state.overrides.notes.remove(&canonical_for_note);
            } else {
                state
                    .overrides
                    .notes
                    .insert(canonical_for_note.clone(), text);
            }
            state.reapply_entity_overrides();
            state.book.as_ref().map(|b| b.id.clone())
        };
        if let Some(id) = book_id {
            storage::save_entity_overrides(&id, &app_for_note.state.borrow().overrides);
        }
        stage::toast("Note saved");
    }) as Box<dyn FnMut(Event)>);
    save_btn.set_onclick(Some(on_save.as_ref().unchecked_ref()));
    on_save.forget();

    let _ = note_row.append_child(&note_input);
    let _ = note_row.append_child(&save_btn);
    let _ = root.append_child(&note_row);

    // 1-tap alias merge dropdown
    let other_entities: Vec<(usize, String)> = {
        let state = app.state.borrow();
        state
            .entities
            .entities
            .iter()
            .filter(|e| e.id != card.entity_id)
            .take(40)
            .map(|e| (e.id, e.canonical.clone()))
            .collect()
    };

    if !other_entities.is_empty() {
        let merge_row = dom::create("div");
        merge_row.set_class_name("ec-merge-row");

        let select_el: web_sys::HtmlSelectElement = dom::create("select").unchecked_into();
        let default_opt: web_sys::HtmlElement = dom::create("option");
        default_opt.set_text_content(Some("Merge another name into this…"));
        let _ = default_opt.set_attribute("value", "");
        let _ = select_el.append_child(&default_opt);

        for (_id, name) in &other_entities {
            let opt = dom::create("option");
            opt.set_text_content(Some(name));
            let _ = opt.set_attribute("value", name);
            let _ = select_el.append_child(&opt);
        }

        let merge_btn = dom::create("button");
        merge_btn.set_text_content(Some("Merge"));

        let canonical_for_merge = card.canonical.clone();
        let app_for_merge = app.clone();
        let select_ref = select_el.clone();
        let on_merge = Closure::wrap(Box::new(move |_: Event| {
            let alias = select_ref.value();
            if alias.is_empty() {
                return;
            }
            let (book_id, updated_id) = {
                let mut state = app_for_merge.state.borrow_mut();
                state
                    .overrides
                    .merges
                    .push((alias.clone(), canonical_for_merge.clone()));
                state.reapply_entity_overrides();
                let new_id = state
                    .entities
                    .entities
                    .iter()
                    .find(|e| e.canonical == canonical_for_merge)
                    .map(|e| e.id);
                (state.book.as_ref().map(|b| b.id.clone()), new_id)
            };
            if let Some(id) = book_id {
                storage::save_entity_overrides(&id, &app_for_merge.state.borrow().overrides);
            }
            stage::toast(&format!("Merged {alias}"));
            if let Some(id) = updated_id {
                open_for_entity(&app_for_merge, id);
            }
        }) as Box<dyn FnMut(Event)>);
        merge_btn.set_onclick(Some(on_merge.as_ref().unchecked_ref()));
        on_merge.forget();

        let _ = merge_row.append_child(&select_el);
        let _ = merge_row.append_child(&merge_btn);
        let _ = root.append_child(&merge_row);
    }
}

fn build_snippet_block(app: &Rc<App>, label: &str, text: &str, jump_idx: usize) -> web_sys::HtmlElement {
    let wrap = dom::create("div");
    wrap.set_class_name("ec-snip");

    let lbl = dom::create("small");
    lbl.set_text_content(Some(label));

    let body = dom::create("p");
    body.set_text_content(Some(text));

    let app_clone = app.clone();
    let on_click = Closure::wrap(Box::new(move |_: Event| {
        close_card();
        app_clone.jump(jump_idx as isize);
    }) as Box<dyn FnMut(Event)>);
    wrap.set_onclick(Some(on_click.as_ref().unchecked_ref()));
    on_click.forget();

    let _ = wrap.append_child(&lbl);
    let _ = wrap.append_child(&body);
    wrap
}
