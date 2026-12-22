use std::cell::{Cell, RefCell};
use std::rc::Rc;

use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::{Element, Event, KeyboardEvent};

use crate::core::models::{Font, Prefs, Theme};
use crate::core::navigation::{next_sentence, page_of, prev_paragraph, prev_sentence};
use crate::core::state::ReaderState;
use crate::core::text::{build_sentences, fix_paragraphs, migrate_v1_book, parse_parts};
use crate::platform::{importers, storage, wake_lock};
use crate::ui::{dom, entity_card, gestures, keyboard, sheet, shelf, stage};

/// Central application controller owning reader state, timers, and UI bindings.
pub struct App {
    pub state: RefCell<ReaderState>,
    step_timer: Cell<Option<i32>>,
    imm_timer: Cell<Option<i32>>,
}

impl App {
    pub fn new() -> Rc<Self> {
        let prefs = storage::load_prefs();
        Rc::new(Self {
            state: RefCell::new(ReaderState::new(prefs)),
            step_timer: Cell::new(None),
            imm_timer: Cell::new(None),
        })
    }

    pub fn boot(self: &Rc<Self>) {
        self.bind_controls();
        gestures::attach(self.clone());
        keyboard::attach(self.clone());
        self.enter_library();
        self.apply_prefs();
    }

    pub fn apply_prefs(&self) {
        let mut state = self.state.borrow_mut();
        stage::apply_prefs(&state.prefs);
        storage::save_prefs(&state.prefs);
        if state.word_count() > 0 {
            state.rebuild_pace_if_needed();
            state.last_fit_scale = stage::render_word(&state);
        }
    }

    pub fn set_wpm(&self, raw_wpm: i64) {
        let clamped = Prefs::clamp_wpm(raw_wpm);
        {
            let mut state = self.state.borrow_mut();
            if state.prefs.wpm == clamped {
                return;
            }
            state.prefs.wpm = clamped;
        }
        self.apply_prefs();
        stage::toast(&format!("{clamped} wpm"));
    }

    pub fn enter_library(self: &Rc<Self>) {
        self.pause();
        self.state.borrow_mut().in_library = true;
        stage::set_shelf_mode(true);
        shelf::render_shelf(self.clone());
    }

    pub fn play(self: &Rc<Self>) {
        let now = dom::now_ms();
        let started = self.state.borrow_mut().begin_play(now);
        if !started {
            return;
        }

        stage::set_play_label(true);
        stage::set_status("");
        wake_lock::set_wake_lock(true);
        {
            let mut state = self.state.borrow_mut();
            state.last_fit_scale = stage::render_word(&state);
        }

        self.schedule_next_step();
        self.schedule_immersive();
    }

    pub fn pause(&self) {
        self.clear_step_timer();
        self.clear_imm_timer();
        self.state.borrow_mut().pause(dom::now_ms());
        stage::set_play_label(false);
        stage::set_immersive(false);
        wake_lock::set_wake_lock(false);
        self.save_progress();
    }

    pub fn toggle(self: &Rc<Self>) {
        if self.state.borrow().in_library {
            return;
        }
        let playing = self.state.borrow().playing;
        if playing {
            self.pause();
        } else {
            self.play();
        }
    }

    pub fn jump(self: &Rc<Self>, target: isize) {
        if self.state.borrow().word_count() == 0 {
            return;
        }
        let was_playing = self.state.borrow().playing;
        self.pause();
        {
            let mut state = self.state.borrow_mut();
            state.clamp_jump(target);
            stage::render_word(&state);
        }
        self.save_progress();
        if was_playing {
            self.play();
        }
    }

    pub fn prev_sentence(self: &Rc<Self>) {
        self.note_back();
        let target = {
            let state = self.state.borrow();
            let Some(book) = &state.book else {
                return;
            };
            prev_sentence(book, state.idx)
        };
        self.jump(target as isize);
        stage::toast("◀ sentence");
    }

    pub fn next_sentence(self: &Rc<Self>) {
        let target = {
            let state = self.state.borrow();
            let Some(book) = &state.book else {
                return;
            };
            next_sentence(book, state.idx)
        };
        self.jump(target as isize);
        stage::toast("sentence ▶");
    }

    pub fn prev_paragraph(self: &Rc<Self>) {
        self.note_back();
        let target = {
            let state = self.state.borrow();
            let Some(book) = &state.book else {
                return;
            };
            prev_paragraph(book, state.idx)
        };
        self.jump(target as isize);
    }

    pub fn note_back(&self) {
        if let Some(new_wpm) = self.state.borrow_mut().note_back(dom::now_ms()) {
            let cb = Closure::once(move || {
                stage::toast(&format!("Easing pace to {new_wpm} wpm"));
            });
            let _ = dom::window().set_timeout_with_callback_and_timeout_and_arguments_0(
                cb.as_ref().unchecked_ref(),
                700,
            );
            cb.forget();
        }
    }

    pub fn save_progress(&self) {
        let state = self.state.borrow();
        if let Some(book) = &state.book {
            storage::save_progress(&book.id, state.idx, dom::now_ms());
        }
    }

    pub fn open_saved_book(self: &Rc<Self>, id: String) {
        let app = self.clone();
        stage::set_status("Opening…");
        spawn_local(async move {
            let Ok((meta, raw_text)) = storage::db_get_book(&id).await else {
                stage::set_status("Could not open that book.");
                return;
            };

            let saved_pos = storage::load_position(&id);
            let overrides = storage::load_entity_overrides(&id);
            let (book, pos) = if meta.v == 0 {
                let (migrated, remapped_pos) = migrate_v1_book(meta, &raw_text, saved_pos);
                storage::save_progress(&migrated.id, remapped_pos, dom::now_ms());
                let _ = storage::db_put(&migrated.to_meta(), &migrated.serialized_text()).await;
                (migrated, remapped_pos)
            } else {
                let words: Vec<String> = raw_text.split(' ').map(String::from).collect();
                let sentences = build_sentences(&words);
                let mut paragraphs = meta.paras;
                fix_paragraphs(&words, &sentences, &mut paragraphs);
                let book = crate::core::models::Book {
                    id: meta.id,
                    name: meta.name,
                    words,
                    sentences,
                    sections: meta.secs,
                    paragraphs,
                    headings: meta.heads,
                    pdf_pages: meta.pdf_pages,
                    added: meta.added,
                };
                (book, saved_pos)
            };

            let title = book.display_title().to_string();
            let last_idx = book.words.len().saturating_sub(1);
            let resume_page = page_of(&book, pos.min(last_idx));
            {
                let mut state = app.state.borrow_mut();
                state.load_book_with_overrides(book, pos, overrides);
                state.in_library = false;
                state.last_fit_scale = stage::render_word(&state);
            }

            dom::el("title").set_text_content(Some(&title));
            dom::input("seek").set_max(&last_idx.to_string());
            stage::set_shelf_mode(false);
            stage::set_status("Tap to play · swipe ← → for sentences · drag ↑ ↓ for speed");
            stage::toast(&format!("Resuming at p. {resume_page}"));
        });
    }

    fn import_selected_file(self: &Rc<Self>) {
        let file_input = dom::input("file");
        let Some(files) = file_input.files() else {
            return;
        };
        let Some(file) = files.get(0) else {
            return;
        };
        file_input.set_value("");

        self.pause();
        stage::set_status("Loading…");

        let app = self.clone();
        spawn_local(async move {
            let status_cb = Closure::wrap(Box::new(|msg: wasm_bindgen::JsValue| {
                if let Some(text) = msg.as_string() {
                    stage::set_status(&text);
                }
            }) as Box<dyn FnMut(wasm_bindgen::JsValue)>);

            let doc = match importers::import_file(&file, status_cb.as_ref().unchecked_ref()).await
            {
                Ok(doc) => doc,
                Err(_) => {
                    stage::set_status("Could not read that file.");
                    return;
                }
            };

            let name = file.name();
            let id = format!("{name}:{}", file.size());
            let book = parse_parts(id.clone(), name, &doc.parts, doc.pdf_pages, dom::now_ms());

            if book.is_empty() {
                stage::set_status("No readable text found.");
                return;
            }

            let saved_pos = storage::load_position(&id);
            let overrides = storage::load_entity_overrides(&id);
            let title = book.display_title().to_string();
            let last_idx = book.words.len().saturating_sub(1);
            let meta = book.to_meta();
            let serialized = book.serialized_text();

            {
                let mut state = app.state.borrow_mut();
                state.load_book_with_overrides(book, saved_pos, overrides);
                state.in_library = false;
                state.last_fit_scale = stage::render_word(&state);
            }

            let _ = storage::db_put(&meta, &serialized).await;

            dom::el("title").set_text_content(Some(&title));
            dom::input("seek").set_max(&last_idx.to_string());
            stage::set_shelf_mode(false);
            stage::set_status(
                "Tap to play · swipe ← → for sentences · drag ↑ ↓ for speed · tap the page number to jump",
            );
        });
    }

    fn schedule_next_step(self: &Rc<Self>) {
        let now = dom::perf_now_ms();
        let wait_ms = {
            let mut state = self.state.borrow_mut();
            if state.next_at_ms == 0.0 || state.next_at_ms < now - 250.0 {
                state.next_at_ms = now;
            }
            let delay = state.next_delay_ms();
            state.next_at_ms += delay;
            (state.next_at_ms - now).max(0.0).round() as i32
        };

        let app = self.clone();
        let cb = Closure::once(move || {
            let (keep_going, should_save, whisper) = {
                let mut state = app.state.borrow_mut();
                if !state.playing {
                    return;
                }
                if !state.step_forward() {
                    (false, false, None)
                } else {
                    state.last_fit_scale = stage::render_word(&state);
                    let w = state.dormant_whisper_at_current();
                    (true, state.idx % 25 == 0, w)
                }
            };

            if !keep_going {
                app.pause();
                stage::toast("The end");
                return;
            }
            if let Some((entity_id, label)) = whisper {
                stage::show_whisper(entity_id, &label);
            }
            if should_save {
                app.save_progress();
            }
            app.schedule_next_step();
        });

        self.clear_step_timer();
        if let Ok(id) = dom::window().set_timeout_with_callback_and_timeout_and_arguments_0(
            cb.as_ref().unchecked_ref(),
            wait_ms,
        ) {
            self.step_timer.set(Some(id));
        }
        cb.forget();
    }

    fn schedule_immersive(self: &Rc<Self>) {
        self.clear_imm_timer();
        if !self.state.borrow().prefs.imm {
            return;
        }
        let app = self.clone();
        let cb = Closure::once(move || {
            if app.state.borrow().playing {
                stage::set_immersive(true);
            }
        });
        if let Ok(id) = dom::window().set_timeout_with_callback_and_timeout_and_arguments_0(
            cb.as_ref().unchecked_ref(),
            1800,
        ) {
            self.imm_timer.set(Some(id));
        }
        cb.forget();
    }

    fn clear_step_timer(&self) {
        if let Some(id) = self.step_timer.replace(None) {
            dom::window().clear_timeout_with_handle(id);
        }
    }

    fn clear_imm_timer(&self) {
        if let Some(id) = self.imm_timer.replace(None) {
            dom::window().clear_timeout_with_handle(id);
        }
    }

    fn bind_controls(self: &Rc<Self>) {
        // Header buttons & file picker
        bind_click("open", || dom::input("file").click());
        {
            let app = self.clone();
            let on_file = Closure::wrap(Box::new(move |_: Event| {
                app.import_selected_file();
            }) as Box<dyn FnMut(Event)>);
            dom::input("file").set_onchange(Some(on_file.as_ref().unchecked_ref()));
            on_file.forget();
        }
        {
            let app = self.clone();
            bind_click("lib", move || app.enter_library());
        }
        {
            let app = self.clone();
            bind_click("menu", move || {
                let default_tab = if app.state.borrow().word_count() > 0 {
                    "Text"
                } else {
                    "Set"
                };
                sheet::open_sheet(&app, default_tab);
            });
        }
        bind_click("x", sheet::close_sheet);
        bind_click("back", sheet::close_sheet);
        {
            let app = self.clone();
            bind_click("whisper", move || {
                if let Some(id) = stage::active_whisper_entity() {
                    entity_card::open_for_entity(&app, id);
                } else {
                    entity_card::open_for_current(&app);
                }
            });
        }
        {
            let app = self.clone();
            bind_click("pos", move || sheet::open_sheet(&app, "Jump"));
        }

        // Playback controls
        {
            let app = self.clone();
            bind_click("play", move || app.toggle());
        }
        {
            let app = self.clone();
            bind_click("ps", move || app.prev_sentence());
        }
        {
            let app = self.clone();
            bind_click("ns", move || app.next_sentence());
        }
        {
            let app = self.clone();
            bind_click("b10", move || {
                app.note_back();
                let idx = app.state.borrow().idx as isize;
                app.jump(idx - 10);
            });
        }
        {
            let app = self.clone();
            bind_click("f10", move || {
                let idx = app.state.borrow().idx as isize;
                app.jump(idx + 10);
            });
        }
        {
            let app = self.clone();
            bind_click("sl", move || {
                let wpm = app.state.borrow().prefs.wpm as i64 - 25;
                app.set_wpm(wpm);
            });
        }
        {
            let app = self.clone();
            bind_click("sf", move || {
                let wpm = app.state.borrow().prefs.wpm as i64 + 25;
                app.set_wpm(wpm);
            });
        }
        {
            let app = self.clone();
            let on_seek = Closure::wrap(Box::new(move |_: Event| {
                let value = dom::input("seek").value().parse::<isize>().unwrap_or(0);
                app.jump(value);
            }) as Box<dyn FnMut(Event)>);
            dom::input("seek").set_oninput(Some(on_seek.as_ref().unchecked_ref()));
            on_seek.forget();
        }

        // Rewind chips
        if let Ok(chips) = dom::document().query_selector_all(".chips [data-r]") {
            for i in 0..chips.length() {
                if let Some(node) = chips.item(i) {
                    let el: web_sys::HtmlElement = node.unchecked_into();
                    let rule = el.get_attribute("data-r").unwrap_or_default();
                    let app = self.clone();
                    let on_click = Closure::wrap(Box::new(move |_: Event| {
                        if rule == "p" {
                            app.prev_paragraph();
                        } else if let Ok(n) = rule.parse::<isize>() {
                            app.note_back();
                            let idx = app.state.borrow().idx as isize;
                            app.jump(idx - n);
                        }
                    }) as Box<dyn FnMut(Event)>);
                    el.set_onclick(Some(on_click.as_ref().unchecked_ref()));
                    on_click.forget();
                }
            }
        }

        // Sheet tabs
        if let Ok(tabs) = dom::document().query_selector_all(".tabs [data-t]") {
            for i in 0..tabs.length() {
                if let Some(node) = tabs.item(i) {
                    let el: web_sys::HtmlElement = node.unchecked_into();
                    let tab_name = el.get_attribute("data-t").unwrap_or_default();
                    let app = self.clone();
                    let on_click = Closure::wrap(Box::new(move |_: Event| {
                        sheet::show_tab(&app, &tab_name);
                    }) as Box<dyn FnMut(Event)>);
                    el.set_onclick(Some(on_click.as_ref().unchecked_ref()));
                    on_click.forget();
                }
            }
        }

        // Tap-to-jump inside paginated text view
        {
            let app = self.clone();
            let on_text_click = Closure::wrap(Box::new(move |e: Event| {
                let Some(target) = e.target().and_then(|t| t.dyn_into::<Element>().ok()) else {
                    return;
                };
                let Some(word_el) = target.closest(".w").ok().flatten() else {
                    return;
                };
                if let Some(idx_str) = word_el.get_attribute("data-i") {
                    if let Ok(idx) = idx_str.parse::<isize>() {
                        sheet::close_sheet();
                        app.jump(idx);
                    }
                }
            }) as Box<dyn FnMut(Event)>);
            dom::el("tText").set_onclick(Some(on_text_click.as_ref().unchecked_ref()));
            on_text_click.forget();
        }

        // Jump tab controls
        {
            let app = self.clone();
            bind_click("jgo", move || {
                let page = dom::input("jp").value().parse::<f64>().unwrap_or(1.0);
                sheet::go_to_page(&app, page);
            });
        }
        {
            let app = self.clone();
            let on_enter = Closure::wrap(Box::new(move |e: KeyboardEvent| {
                if e.key() == "Enter" {
                    e.prevent_default();
                    let page = dom::input("jp").value().parse::<f64>().unwrap_or(1.0);
                    sheet::go_to_page(&app, page);
                }
            }) as Box<dyn FnMut(KeyboardEvent)>);
            dom::input("jp").set_onkeydown(Some(on_enter.as_ref().unchecked_ref()));
            on_enter.forget();
        }
        {
            let app = self.clone();
            bind_click("jm", move || {
                let cur = {
                    let s = app.state.borrow();
                    s.book.as_ref().map_or(1, |b| page_of(b, s.idx))
                };
                sheet::go_to_page(&app, cur as f64 - 10.0);
            });
        }
        {
            let app = self.clone();
            bind_click("jpl", move || {
                let cur = {
                    let s = app.state.borrow();
                    s.book.as_ref().map_or(1, |b| page_of(b, s.idx))
                };
                sheet::go_to_page(&app, cur as f64 + 10.0);
            });
        }
        {
            let app = self.clone();
            let on_pct = Closure::wrap(Box::new(move |_: Event| {
                let pct = dom::input("jpct").value().parse::<f64>().unwrap_or(0.0);
                let target = {
                    let state = app.state.borrow();
                    let count = state.word_count();
                    if count == 0 {
                        return;
                    }
                    ((pct / 100.0) * (count - 1) as f64).round() as isize
                };
                sheet::close_sheet();
                app.jump(target);
                stage::toast(&format!("{}%", pct.round() as u32));
            }) as Box<dyn FnMut(Event)>);
            dom::input("jpct").set_onchange(Some(on_pct.as_ref().unchecked_ref()));
            on_pct.forget();
        }

        // Settings controls
        self.bind_settings();
    }

    fn bind_settings(self: &Rc<Self>) {
        {
            let app = self.clone();
            let on_size = Closure::wrap(Box::new(move |_: Event| {
                let size = dom::input("size").value().parse::<u32>().unwrap_or(46);
                app.state.borrow_mut().prefs.size = size;
                app.apply_prefs();
            }) as Box<dyn FnMut(Event)>);
            dom::input("size").set_oninput(Some(on_size.as_ref().unchecked_ref()));
            on_size.forget();
        }
        {
            let app = self.clone();
            let on_font = Closure::wrap(Box::new(move |_: Event| {
                let font = Font::from_str_lossy(&dom::select("font").value());
                app.state.borrow_mut().prefs.font = font;
                app.apply_prefs();
            }) as Box<dyn FnMut(Event)>);
            dom::select("font").set_onchange(Some(on_font.as_ref().unchecked_ref()));
            on_font.forget();
        }
        {
            let app = self.clone();
            let on_theme = Closure::wrap(Box::new(move |_: Event| {
                let theme = Theme::from_str_lossy(&dom::select("theme").value());
                app.state.borrow_mut().prefs.theme = theme;
                app.apply_prefs();
            }) as Box<dyn FnMut(Event)>);
            dom::select("theme").set_onchange(Some(on_theme.as_ref().unchecked_ref()));
            on_theme.forget();
        }
        {
            let app = self.clone();
            let on_pace = Closure::wrap(Box::new(move |_: Event| {
                let pace = dom::select("pace").value().parse::<f64>().unwrap_or(1.0);
                app.state.borrow_mut().prefs.pace = pace;
                app.apply_prefs();
            }) as Box<dyn FnMut(Event)>);
            dom::select("pace").set_onchange(Some(on_pace.as_ref().unchecked_ref()));
            on_pace.forget();
        }

        for id in ["orp", "punct", "ramp", "imm", "whisper"] {
            let app = self.clone();
            let key = id;
            let on_toggle = Closure::wrap(Box::new(move |_: Event| {
                let checked = dom::input(key).checked();
                {
                    let mut state = app.state.borrow_mut();
                    match key {
                        "orp" => state.prefs.orp = checked,
                        "punct" => state.prefs.punct = checked,
                        "ramp" => state.prefs.ramp = checked,
                        "imm" => state.prefs.imm = checked,
                        "whisper" => state.prefs.whisper = checked,
                        _ => {}
                    }
                }
                app.apply_prefs();
            }) as Box<dyn FnMut(Event)>);
            dom::input(id).set_onchange(Some(on_toggle.as_ref().unchecked_ref()));
            on_toggle.forget();
        }
        {
            let app = self.clone();
            bind_click("resetCal", move || {
                app.state.borrow_mut().prefs.calibration.reset();
                app.apply_prefs();
                stage::toast("Calibration reset");
            });
        }
    }
}

fn bind_click<F>(id: &str, mut handler: F)
where
    F: FnMut() + 'static,
{
    let cb = Closure::wrap(Box::new(move |_: Event| {
        handler();
    }) as Box<dyn FnMut(Event)>);
    dom::el(id).set_onclick(Some(cb.as_ref().unchecked_ref()));
    cb.forget();
}
