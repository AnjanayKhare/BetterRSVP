use std::rc::Rc;

use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use web_sys::{Element, Event, KeyboardEvent};

use crate::ui::app::App;
use crate::ui::{dom, entity_card, sheet};

/// Registers global keyboard shortcuts and `visibilitychange` auto-pause.
pub fn attach(app: Rc<App>) {
    let doc = dom::document();

    // Keyboard shortcuts
    {
        let app = app.clone();
        let on_key = Closure::wrap(Box::new(move |e: KeyboardEvent| {
            if let Some(target) = e.target().and_then(|t| t.dyn_into::<Element>().ok()) {
                let tag = target.tag_name();
                if tag == "SELECT" || tag == "INPUT" || target.get_attribute("type").as_deref() == Some("number") {
                    return;
                }
            }

            let code = e.code();
            let key = e.key();
            match code.as_str() {
                "Space" => {
                    e.prevent_default();
                    app.toggle();
                }
                "ArrowLeft" => app.prev_sentence(),
                "ArrowRight" => app.next_sentence(),
                "ArrowUp" => {
                    e.prevent_default();
                    let wpm = app.state.borrow().prefs.wpm as i64 + 25;
                    app.set_wpm(wpm);
                }
                "ArrowDown" => {
                    e.prevent_default();
                    let wpm = app.state.borrow().prefs.wpm as i64 - 25;
                    app.set_wpm(wpm);
                }
                _ => {
                    let is_playing = app.state.borrow().playing;
                    if key == "," && !is_playing {
                        let idx = app.state.borrow().idx as isize;
                        app.jump(idx - 1);
                    } else if key == "." && !is_playing {
                        let idx = app.state.borrow().idx as isize;
                        app.jump(idx + 1);
                    } else if key == "e" || key == "E" {
                        e.prevent_default();
                        entity_card::open_for_current(&app);
                    } else if key == "Escape" {
                        entity_card::close_card();
                        sheet::close_sheet();
                    }
                }
            }
        }) as Box<dyn FnMut(KeyboardEvent)>);
        let _ = doc.add_event_listener_with_callback("keydown", on_key.as_ref().unchecked_ref());
        on_key.forget();
    }

    // Pause automatically when the tab/app goes into the background.
    {
        let app = app.clone();
        let on_vis = Closure::wrap(Box::new(move |_e: Event| {
            if dom::document().hidden() && app.state.borrow().playing {
                app.pause();
            }
        }) as Box<dyn FnMut(Event)>);
        let _ = doc
            .add_event_listener_with_callback("visibilitychange", on_vis.as_ref().unchecked_ref());
        on_vis.forget();
    }

    // Tapping outside the stage while in immersive mode pauses playback.
    {
        let app = app.clone();
        let on_click = Closure::wrap(Box::new(move |e: Event| {
            let is_imm = dom::body().class_list().contains("imm");
            if !is_imm {
                return;
            }
            if let Some(target) = e.target().and_then(|t| t.dyn_into::<Element>().ok()) {
                if target.closest("#stage").ok().flatten().is_none() {
                    app.pause();
                }
            }
        }) as Box<dyn FnMut(Event)>);
        let _ = doc.add_event_listener_with_callback("click", on_click.as_ref().unchecked_ref());
        on_click.forget();
    }
}
