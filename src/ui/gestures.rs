use std::cell::RefCell;
use std::rc::Rc;

use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use web_sys::{Element, Event, PointerEvent};

use crate::platform::wake_lock;
use crate::ui::app::App;
use crate::ui::{dom, stage};

#[derive(Clone, Copy, PartialEq, Eq)]
enum GestureMode {
    Undecided,
    Horizontal,
    Vertical,
    Peek,
}

struct ActiveGesture {
    start_x: f64,
    start_y: f64,
    start_wpm: u32,
    mode: GestureMode,
    was_playing: bool,
    base_idx: usize,
    long_press_timer: Option<i32>,
}

/// Attaches touch/pointer gestures to `#stage`:
/// - tap = play/pause
/// - horizontal swipe = previous/next sentence
/// - vertical drag = adjust WPM
/// - hold = peek back overlay, then drag sideways to scrub word-by-word
pub fn attach(app: Rc<App>) {
    let stage_el = dom::el("stage");
    let gesture: Rc<RefCell<Option<ActiveGesture>>> = Rc::new(RefCell::new(None));

    // Disable native context menu on long press.
    let on_ctx = Closure::wrap(Box::new(|e: Event| {
        e.prevent_default();
    }) as Box<dyn FnMut(Event)>);
    let _ = stage_el.add_event_listener_with_callback("contextmenu", on_ctx.as_ref().unchecked_ref());
    on_ctx.forget();

    // Pointer down
    {
        let app = app.clone();
        let gesture = gesture.clone();
        let stage_ref = stage_el.clone();
        let on_down = Closure::wrap(Box::new(move |e: PointerEvent| {
            if let Some(target) = e.target().and_then(|t| t.dyn_into::<Element>().ok()) {
                if target.closest("#empty").ok().flatten().is_some() {
                    return;
                }
            }

            let has_words = app.state.borrow().word_count() > 0;
            let start_wpm = app.state.borrow().prefs.wpm;

            let timer = if has_words {
                let app_peek = app.clone();
                let gesture_peek = gesture.clone();
                let cb = Closure::once(move || {
                    let mut g_ref = gesture_peek.borrow_mut();
                    let Some(g) = g_ref.as_mut() else {
                        return;
                    };
                    if g.mode != GestureMode::Undecided {
                        return;
                    }
                    let (was_playing, base_idx) = {
                        let s = app_peek.state.borrow();
                        if s.word_count() == 0 {
                            return;
                        }
                        (s.playing, s.idx)
                    };
                    g.mode = GestureMode::Peek;
                    g.was_playing = was_playing;
                    g.base_idx = base_idx;
                    drop(g_ref);

                    app_peek.pause();
                    stage::set_peek_visible(true);
                    stage::render_peek(&app_peek.state.borrow(), base_idx);
                    wake_lock::vibrate(12);
                });
                let id = dom::window()
                    .set_timeout_with_callback_and_timeout_and_arguments_0(
                        cb.as_ref().unchecked_ref(),
                        380,
                    )
                    .ok();
                cb.forget();
                id
            } else {
                None
            };

            *gesture.borrow_mut() = Some(ActiveGesture {
                start_x: e.client_x() as f64,
                start_y: e.client_y() as f64,
                start_wpm,
                mode: GestureMode::Undecided,
                was_playing: false,
                base_idx: 0,
                long_press_timer: timer,
            });
            let _ = stage_ref.set_pointer_capture(e.pointer_id());
        }) as Box<dyn FnMut(PointerEvent)>);
        let _ =
            stage_el.add_event_listener_with_callback("pointerdown", on_down.as_ref().unchecked_ref());
        on_down.forget();
    }

    // Pointer move
    {
        let app = app.clone();
        let gesture = gesture.clone();
        let on_move = Closure::wrap(Box::new(move |e: PointerEvent| {
            let mut g_ref = gesture.borrow_mut();
            let Some(g) = g_ref.as_mut() else {
                return;
            };

            let dx = e.client_x() as f64 - g.start_x;
            let dy = e.client_y() as f64 - g.start_y;

            if g.mode == GestureMode::Peek {
                let k = dx / 9.0;
                let offset = (k.signum() * (k.abs() + k.abs().powf(1.5) / 20.0)).round() as isize;
                let base_idx = g.base_idx;
                let changed = {
                    let mut state = app.state.borrow_mut();
                    let max_idx = state.word_count().saturating_sub(1) as isize;
                    let target = (base_idx as isize + offset).clamp(0, max_idx) as usize;
                    if target != state.idx {
                        state.idx = target;
                        true
                    } else {
                        false
                    }
                };
                if changed {
                    let state = app.state.borrow();
                    stage::render_word(&state);
                    stage::render_peek(&state, base_idx);
                }
                return;
            }

            if dx.abs() > 14.0 || dy.abs() > 14.0 {
                if let Some(id) = g.long_press_timer.take() {
                    dom::window().clear_timeout_with_handle(id);
                }
            }

            if g.mode == GestureMode::Undecided {
                if dy.abs() > 14.0 && dy.abs() > dx.abs() {
                    g.mode = GestureMode::Vertical;
                } else if dx.abs() > 14.0 {
                    g.mode = GestureMode::Horizontal;
                }
            }

            if g.mode == GestureMode::Vertical {
                let delta = (-dy / 14.0).round() as i64 * 25;
                let next_wpm = g.start_wpm as i64 + delta;
                drop(g_ref);
                app.set_wpm(next_wpm);
            }
        }) as Box<dyn FnMut(PointerEvent)>);
        let _ =
            stage_el.add_event_listener_with_callback("pointermove", on_move.as_ref().unchecked_ref());
        on_move.forget();
    }

    // Pointer up
    {
        let app = app.clone();
        let gesture = gesture.clone();
        let on_up = Closure::wrap(Box::new(move |e: PointerEvent| {
            let active = gesture.borrow_mut().take();
            let Some(g) = active else {
                return;
            };
            if let Some(id) = g.long_press_timer {
                dom::window().clear_timeout_with_handle(id);
            }

            if g.mode == GestureMode::Peek {
                stage::set_peek_visible(false);
                app.save_progress();
                app.state.borrow_mut().no_rew = true;
                if g.was_playing {
                    app.play();
                }
                return;
            }

            if app.state.borrow().word_count() == 0 {
                return;
            }

            let dx = e.client_x() as f64 - g.start_x;
            match g.mode {
                GestureMode::Undecided => app.toggle(),
                GestureMode::Horizontal if dx.abs() > 50.0 => {
                    if dx < 0.0 {
                        app.next_sentence();
                    } else {
                        app.prev_sentence();
                    }
                }
                _ => {}
            }
        }) as Box<dyn FnMut(PointerEvent)>);
        let _ = stage_el.add_event_listener_with_callback("pointerup", on_up.as_ref().unchecked_ref());
        on_up.forget();
    }

    // Pointer cancel
    {
        let app = app.clone();
        let gesture = gesture.clone();
        let on_cancel = Closure::wrap(Box::new(move |_e: PointerEvent| {
            let Some(g) = gesture.borrow_mut().take() else {
                return;
            };
            if let Some(id) = g.long_press_timer {
                dom::window().clear_timeout_with_handle(id);
            }
            if g.mode == GestureMode::Peek {
                stage::set_peek_visible(false);
                app.save_progress();
                if g.was_playing {
                    app.state.borrow_mut().no_rew = true;
                    app.play();
                }
            }
        }) as Box<dyn FnMut(PointerEvent)>);
        let _ = stage_el
            .add_event_listener_with_callback("pointercancel", on_cancel.as_ref().unchecked_ref());
        on_cancel.forget();
    }
}
