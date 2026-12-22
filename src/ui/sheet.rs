use std::collections::HashSet;
use std::rc::Rc;

use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use web_sys::{Element, Event};

use crate::core::models::WORDS_PER_PAGE;
use crate::core::navigation::{page_of, page_start, total_pages};
use crate::ui::app::App;
use crate::ui::dom;
use crate::ui::stage;

pub fn open_sheet(app: &Rc<App>, tab_name: &str) {
    app.pause();
    dom::toggle_class(&dom::el("back"), "hide", false);
    dom::toggle_class(&dom::el("sheet"), "open", true);
    show_tab(app, tab_name);
}

pub fn close_sheet() {
    dom::toggle_class(&dom::el("back"), "hide", true);
    dom::toggle_class(&dom::el("sheet"), "open", false);
}

pub fn show_tab(app: &Rc<App>, tab_name: &str) {
    let tabs = dom::document()
        .query_selector_all(".tabs [data-t]")
        .expect("tab query failed");
    for i in 0..tabs.length() {
        if let Some(node) = tabs.item(i) {
            let el: Element = node.unchecked_into();
            let is_active = el.get_attribute("data-t").as_deref() == Some(tab_name);
            dom::toggle_class(&el, "on", is_active);
        }
    }

    for key in ["Text", "Secs", "Cast", "Jump", "Set"] {
        dom::toggle_class(&dom::el(&format!("t{key}")), "hide", key != tab_name);
    }

    match tab_name {
        "Text" => render_text(app, None),
        "Secs" => render_sections(app),
        "Cast" => render_cast(app),
        "Jump" => render_jump(app),
        _ => {}
    }
}

pub fn render_text(app: &Rc<App>, target_page: Option<usize>) {
    let container = dom::el("tText");
    container.set_text_content(None);

    let (tp, total, current_idx, current_page, start, end, slice_words, para_set, head_set) = {
        let mut state = app.state.borrow_mut();
        let Some(book) = &state.book else {
            container.set_inner_html(r#"<p class="hint">Open a file to see its text here.</p>"#);
            return;
        };
        let total = total_pages(book);
        let cur_pg = page_of(book, state.idx);
        let tp = target_page.unwrap_or(cur_pg).clamp(1, total);
        let start = page_start(book, tp);
        let end = if tp >= total {
            book.words.len()
        } else {
            page_start(book, tp + 1)
        };
        let slice_words = book.words[start..end].to_vec();
        let para_set: HashSet<usize> = book.paragraphs.iter().copied().collect();
        let head_set: HashSet<usize> = book.headings.iter().copied().collect();
        let current_idx = state.idx;
        state.text_page = tp;
        (tp, total, current_idx, cur_pg, start, end, slice_words, para_set, head_set)
    };

    let make_nav = || {
        let nav = dom::create("div");
        nav.set_class_name("tnav");

        let prev_btn = dom::create("button");
        prev_btn.set_text_content(Some("‹"));
        let app_prev = app.clone();
        let on_prev = Closure::wrap(Box::new(move |_: Event| {
            render_text(&app_prev, Some(tp.saturating_sub(1).max(1)));
            dom::el("pane").set_scroll_top(0);
        }) as Box<dyn FnMut(Event)>);
        prev_btn.set_onclick(Some(on_prev.as_ref().unchecked_ref()));
        on_prev.forget();

        let mid_btn = dom::create("button");
        let label = if tp == current_page {
            format!("Page {tp} / {total}")
        } else {
            format!("Page {tp} / {total} · back to my place")
        };
        mid_btn.set_text_content(Some(&label));
        let app_mid = app.clone();
        let on_mid = Closure::wrap(Box::new(move |_: Event| {
            render_text(&app_mid, Some(current_page));
        }) as Box<dyn FnMut(Event)>);
        mid_btn.set_onclick(Some(on_mid.as_ref().unchecked_ref()));
        on_mid.forget();

        let next_btn = dom::create("button");
        next_btn.set_text_content(Some("›"));
        let app_next = app.clone();
        let on_next = Closure::wrap(Box::new(move |_: Event| {
            render_text(&app_next, Some((tp + 1).min(total)));
            dom::el("pane").set_scroll_top(0);
        }) as Box<dyn FnMut(Event)>);
        next_btn.set_onclick(Some(on_next.as_ref().unchecked_ref()));
        on_next.forget();

        let _ = nav.append_child(&prev_btn);
        let _ = nav.append_child(&mid_btn);
        let _ = nav.append_child(&next_btn);
        nav
    };

    let page_el = dom::create("div");
    page_el.set_class_name("page");

    if start >= end {
        page_el.set_inner_html(r#"<p class="hint">No text on this page.</p>"#);
    } else {
        let doc = dom::document();
        let mut current_block: Option<Element> = None;

        for (offset, word) in slice_words.iter().enumerate() {
            let i = start + offset;
            let is_para = para_set.contains(&i);
            let is_head = head_set.contains(&i);

            if current_block.is_none() || is_para || is_head {
                let block = dom::create(if is_head { "h3" } else { "p" });
                if !is_para && i == start {
                    block.set_class_name("cont");
                }
                let _ = page_el.append_child(&block);
                current_block = Some(block.unchecked_into());
            }

            if let Some(block) = &current_block {
                let span = dom::create("span");
                span.set_class_name(if i == current_idx { "w cur" } else { "w" });
                let _ = span.set_attribute("data-i", &i.to_string());
                span.set_text_content(Some(word));
                let _ = block.append_child(&span);
                let _ = block.append_child(&doc.create_text_node(" "));
            }
        }
    }

    let _ = container.append_child(&make_nav());
    let _ = container.append_child(&page_el);
    let _ = container.append_child(&make_nav());

    if let Ok(Some(cur)) = container.query_selector(".cur") {
        let _ = cur.scroll_into_view();
    } else {
        dom::el("pane").set_scroll_top(0);
    }
}

pub fn render_sections(app: &Rc<App>) {
    let container = dom::el("tSecs");
    container.set_text_content(None);

    let (sections, word_count, current_idx) = {
        let state = app.state.borrow();
        let Some(book) = &state.book else {
            container.set_inner_html(
                r#"<p class="hint">Open a file to see its pages or chapters here.</p>"#,
            );
            return;
        };
        if book.sections.is_empty() {
            container.set_inner_html(
                r#"<p class="hint">Open a file to see its pages or chapters here.</p>"#,
            );
            return;
        }
        (book.sections.clone(), book.words.len().max(1), state.idx)
    };

    let mut active_sec = 0;
    for (k, sec) in sections.iter().enumerate() {
        if sec.i <= current_idx {
            active_sec = k;
        }
    }

    for (k, sec) in sections.iter().enumerate() {
        let btn = dom::create("button");
        btn.set_class_name(if k == active_sec { "sec cur" } else { "sec" });

        let label = dom::create("span");
        label.set_text_content(Some(&sec.label));
        let pct = dom::create("small");
        let p = ((sec.i as f64 / word_count as f64) * 100.0).round() as u32;
        pct.set_text_content(Some(&format!("{p}%")));

        let _ = btn.append_child(&label);
        let _ = btn.append_child(&pct);

        let target = sec.i;
        let app_clone = app.clone();
        let on_click = Closure::wrap(Box::new(move |_: Event| {
            close_sheet();
            app_clone.jump(target as isize);
        }) as Box<dyn FnMut(Event)>);
        btn.set_onclick(Some(on_click.as_ref().unchecked_ref()));
        on_click.forget();

        let _ = container.append_child(&btn);
    }

    if let Ok(Some(cur)) = container.query_selector(".cur") {
        let _ = cur.scroll_into_view();
    }
}

pub fn render_cast(app: &Rc<App>) {
    let container = dom::el("tCast");
    container.set_text_content(None);

    let items: Vec<(usize, String, String, usize, f64)> = {
        let state = app.state.borrow();
        if state.book.is_none() || state.entities.entities.is_empty() {
            container.set_inner_html(
                r#"<p class="hint">Open a book to see recurring characters and aliases here.</p>"#,
            );
            return;
        }
        state
            .entities
            .entities
            .iter()
            .take(60)
            .map(|e| {
                let recall = crate::core::memory::entity_recall_at(
                    e,
                    state.idx,
                    &state.prefs.calibration,
                );
                let aliases_preview = if e.aliases.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", e.aliases.join(", "))
                };
                (
                    e.id,
                    e.canonical.clone(),
                    aliases_preview,
                    e.mention_count(),
                    recall,
                )
            })
            .collect()
    };

    let hint = dom::create("p");
    hint.set_class_name("hint");
    hint.set_text_content(Some("Tap a character to view aliases, last seen page, and notes."));
    let _ = container.append_child(&hint);

    for (id, canonical, aliases_preview, mentions, recall) in items {
        let btn = dom::create("button");
        let is_dormant = recall < app.state.borrow().prefs.calibration.dormant_cutoff;
        btn.set_class_name(if is_dormant { "sec" } else { "sec cur" });

        let label = dom::create("span");
        label.set_text_content(Some(&format!("{canonical}{aliases_preview}")));
        let meta = dom::create("small");
        meta.set_text_content(Some(&format!("{mentions}×")));

        let _ = btn.append_child(&label);
        let _ = btn.append_child(&meta);

        let app_clone = app.clone();
        let on_click = Closure::wrap(Box::new(move |_: Event| {
            close_sheet();
            crate::ui::entity_card::open_for_entity(&app_clone, id);
        }) as Box<dyn FnMut(Event)>);
        btn.set_onclick(Some(on_click.as_ref().unchecked_ref()));
        on_click.forget();

        let _ = container.append_child(&btn);
    }
}

pub fn render_jump(app: &Rc<App>) {
    let state = app.state.borrow();
    let Some(book) = &state.book else {
        dom::el("jInfo").set_text_content(Some("Open a file to jump around."));
        dom::input("jp").set_value("");
        dom::input("jpct").set_value("0");
        dom::el("jnote").set_text_content(Some(""));
        return;
    };

    let total = total_pages(book);
    let page = page_of(book, state.idx);
    let denom = book.words.len().saturating_sub(1).max(1) as f64;
    let pct = ((state.idx as f64 / denom) * 100.0).round() as u32;

    dom::el("jInfo").set_text_content(Some(&format!(
        "You’re on page {page} of {total} ({pct}%)."
    )));
    let jp = dom::input("jp");
    jp.set_value(&page.to_string());
    jp.set_max(&total.to_string());
    dom::input("jpct").set_value(&pct.to_string());

    let note = if book.pdf_pages > 0 {
        "Page numbers match the PDF’s own pages.".to_string()
    } else {
        format!(
            "Page numbers are estimated for EPUB and text files (about {WORDS_PER_PAGE} words per page), so they may not match a printed edition. Use the percentage to line up with another device."
        )
    };
    dom::el("jnote").set_text_content(Some(&note));
}

pub fn go_to_page(app: &Rc<App>, raw_page: f64) {
    let target = {
        let state = app.state.borrow();
        let Some(book) = &state.book else {
            return;
        };
        let total = total_pages(book) as f64;
        let clamped = raw_page.round().max(1.0).min(total) as usize;
        (clamped, page_start(book, clamped))
    };
    close_sheet();
    app.jump(target.1 as isize);
    stage::toast(&format!("Page {}", target.0));
}
