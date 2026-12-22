use std::cell::Cell;

use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement};

use crate::core::models::{Font, Prefs, Theme};
use crate::core::navigation::{format_eta, page_of, sentence_index, total_pages};
use crate::core::orp::split_word;
use crate::core::state::ReaderState;
use crate::ui::dom;

thread_local! {
    static TOAST_TIMER: Cell<Option<i32>> = const { Cell::new(None) };
    static WHISPER_TIMER: Cell<Option<i32>> = const { Cell::new(None) };
    static ACTIVE_WHISPER_ENTITY: Cell<Option<usize>> = const { Cell::new(None) };
    static MEASURE_CTX: std::cell::RefCell<Option<CanvasRenderingContext2d>> =
        const { std::cell::RefCell::new(None) };
}

fn measure_ctx() -> Option<CanvasRenderingContext2d> {
    MEASURE_CTX.with(|cell| {
        if let Some(ctx) = cell.borrow().as_ref() {
            return Some(ctx.clone());
        }
        let canvas: HtmlCanvasElement = dom::create("canvas").unchecked_into();
        let ctx: CanvasRenderingContext2d = canvas
            .get_context("2d")
            .ok()??
            .unchecked_into();
        *cell.borrow_mut() = Some(ctx.clone());
        Some(ctx)
    })
}

/// Applies user preferences to CSS variables, classes, theme, and settings controls.
pub fn apply_prefs(prefs: &Prefs) {
    let gh = (prefs.size as f64 * 1.9).round() as u32;
    dom::set_css_var("--fs", &format!("{}px", prefs.size));
    dom::set_css_var("--gh", &format!("{gh}px"));

    let word = dom::el("word");
    dom::toggle_class(&word, "sans", prefs.font == Font::Sans);
    dom::toggle_class(&word, "mono", prefs.font == Font::Mono);
    dom::toggle_class(&word, "plain", !prefs.orp);

    let root = dom::root();
    match prefs.theme {
        Theme::Auto => {
            let _ = root.remove_attribute("data-theme");
        }
        theme => {
            let _ = root.set_attribute("data-theme", theme.as_str());
        }
    }

    dom::el("wpmv").set_text_content(Some(&format!("{} wpm", prefs.wpm)));
    dom::input("size").set_value(&prefs.size.to_string());
    dom::select("font").set_value(prefs.font.as_str());
    dom::select("theme").set_value(prefs.theme.as_str());
    dom::select("pace").set_value(&prefs.pace.to_string());
    dom::input("orp").set_checked(prefs.orp);
    dom::input("punct").set_checked(prefs.punct);
    dom::input("ramp").set_checked(prefs.ramp);
    dom::input("imm").set_checked(prefs.imm);
    dom::input("whisper").set_checked(prefs.whisper);
}

/// Renders the current word, centers its pivot on the guide, and updates progress chrome.
/// Returns the font auto-fit scale factor (`<= 1.0`) so narrow-screen shrinking can
/// gently add visual parse time.
pub fn render_word(state: &ReaderState) -> f64 {
    let word = state.current_word();
    let slice = split_word(word);

    dom::el("l").set_text_content(Some(slice.left));
    dom::el("p").set_text_content(Some(slice.pivot));
    dom::el("r").set_text_content(Some(slice.right));

    let fit_scale = fit_word(slice.left, slice.pivot, slice.right, state.prefs.size);

    let pct = state.progress_percent();
    let _ = dom::el("thinf")
        .style()
        .set_property("width", &format!("{pct:.2}%"));

    dom::input("seek").set_value(&state.idx.to_string());

    if let Some(book) = &state.book {
        let pos_label = format!("p. {} / {}", page_of(book, state.idx), total_pages(book));
        dom::el("pos").set_text_content(Some(&pos_label));
        let remaining = book.words.len().saturating_sub(state.idx);
        dom::el("eta").set_text_content(Some(&format_eta(remaining, state.prefs.wpm)));
    } else {
        dom::el("pos").set_text_content(Some("0 / 0"));
        dom::el("eta").set_text_content(Some(""));
    }

    fit_scale
}

/// Shrinks long words to fit the stage width and shifts horizontally to align the pivot.
fn fit_word(left: &str, pivot: &str, right: &str, font_size: u32) -> f64 {
    let Some(ctx) = measure_ctx() else {
        return 1.0;
    };
    let word_el = dom::el("word");
    let font_family = dom::window()
        .get_computed_style(&word_el)
        .ok()
        .flatten()
        .and_then(|s| s.get_property_value("font-family").ok())
        .unwrap_or_else(|| "Georgia, serif".to_string());

    ctx.set_font(&format!("{font_size}px {font_family}"));
    let wl = ctx.measure_text(left).map_or(0.0, |m| m.width());
    let wr = ctx.measure_text(right).map_or(0.0, |m| m.width());

    ctx.set_font(&format!("700 {font_size}px {font_family}"));
    let wp = ctx.measure_text(pivot).map_or(0.0, |m| m.width());

    let half_stage = (dom::el("stage").client_width() as f64) / 2.0 - 16.0;
    let needed = wl.max(wr) + wp / 2.0;
    let scale = if needed > 0.0 && half_stage > 0.0 {
        (half_stage / needed).min(1.0)
    } else {
        1.0
    };

    let style = word_el.style();
    if scale < 1.0 {
        let _ = style.set_property("font-size", &format!("{:.1}px", font_size as f64 * scale));
    } else {
        let _ = style.remove_property("font-size");
    }
    let shift = -wp * scale / 2.0;
    let _ = style.set_property("transform", &format!("translateX({shift:.1}px)"));
    scale
}

pub fn set_status(text: &str) {
    dom::el("status").set_text_content(Some(text));
}

pub fn toast(message: &str) {
    let el = dom::el("toast");
    el.set_text_content(Some(message));
    dom::toggle_class(&el, "show", true);

    let win = dom::window();
    TOAST_TIMER.with(|slot| {
        if let Some(prev) = slot.replace(None) {
            win.clear_timeout_with_handle(prev);
        }
        let cb = Closure::once(move || {
            dom::toggle_class(&dom::el("toast"), "show", false);
        });
        if let Ok(id) = win.set_timeout_with_callback_and_timeout_and_arguments_0(
            cb.as_ref().unchecked_ref(),
            900,
        ) {
            slot.set(Some(id));
        }
        cb.forget();
    });
}

pub fn set_peek_visible(visible: bool) {
    dom::toggle_class(&dom::el("peek"), "on", visible);
}

/// Renders surrounding sentence context inside the `#peek` overlay while holding/scrubbing.
pub fn render_peek(state: &ReaderState, base_idx: usize) {
    let Some(book) = &state.book else {
        return;
    };
    let el = dom::el("peek");
    el.set_text_content(None);

    let idx = state.idx;
    let mut start = idx.saturating_sub(38);
    let si = sentence_index(book, start);
    if book.sentences.get(si).copied().unwrap_or(0) < start
        && si + 1 < book.sentences.len()
        && book.sentences[si + 1] <= idx
    {
        start = book.sentences[si + 1];
    }

    let prefix = if start > 0 { "… " } else { "" };
    let before = format!("{prefix}{} ", book.words[start..idx].join(" "));
    let mark = dom::create("mark");
    mark.set_text_content(Some(book.words.get(idx).map(String::as_str).unwrap_or("")));

    let after_end = (idx + 9).min(book.words.len());
    let next_span = dom::create("span");
    next_span.set_class_name("nx");
    next_span.set_text_content(Some(&format!(" {}", book.words[idx + 1..after_end].join(" "))));

    let doc = dom::document();
    let _ = el.append_child(&doc.create_text_node(&before));
    let _ = el.append_child(&mark);
    let _ = el.append_child(&next_span);

    if idx != base_idx {
        let delta = idx as isize - base_idx as isize;
        let sign = if delta < 0 { "−" } else { "+" };
        toast(&format!("{sign}{} words", delta.abs()));
    }
}

pub fn set_play_label(playing: bool) {
    dom::el("play").set_text_content(Some(if playing { "Pause" } else { "Play" }));
}

pub fn set_immersive(on: bool) {
    dom::toggle_class(&dom::body(), "imm", on);
}

pub fn set_shelf_mode(on: bool) {
    dom::toggle_class(&dom::el("stage"), "lib", on);
    dom::toggle_class(&dom::el("empty"), "hide", !on);
    for id in ["guide", "word", "ctrl"] {
        dom::toggle_class(&dom::el(id), "hide", on);
    }
    if on {
        hide_whisper();
    }
}

/// Shows a subtle, non-intrusive whisper chip when a dormant character returns.
pub fn show_whisper(entity_id: usize, message: &str) {
    ACTIVE_WHISPER_ENTITY.with(|slot| slot.set(Some(entity_id)));
    let el = dom::el("whisper");
    el.set_text_content(Some(message));
    dom::toggle_class(&el, "show", true);

    let win = dom::window();
    WHISPER_TIMER.with(|slot| {
        if let Some(prev) = slot.replace(None) {
            win.clear_timeout_with_handle(prev);
        }
        let cb = Closure::once(move || {
            dom::toggle_class(&dom::el("whisper"), "show", false);
        });
        if let Ok(id) = win.set_timeout_with_callback_and_timeout_and_arguments_0(
            cb.as_ref().unchecked_ref(),
            2200,
        ) {
            slot.set(Some(id));
        }
        cb.forget();
    });
}

pub fn hide_whisper() {
    dom::toggle_class(&dom::el("whisper"), "show", false);
    ACTIVE_WHISPER_ENTITY.with(|slot| slot.set(None));
}

pub fn active_whisper_entity() -> Option<usize> {
    ACTIVE_WHISPER_ENTITY.with(Cell::get)
}
