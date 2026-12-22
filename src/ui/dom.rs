use wasm_bindgen::JsCast;
use web_sys::{
    Document, Element, HtmlButtonElement, HtmlElement, HtmlInputElement, HtmlSelectElement, Window,
};

pub fn window() -> Window {
    web_sys::window().expect("window should exist")
}

pub fn document() -> Document {
    window().document().expect("document should exist")
}

pub fn body() -> HtmlElement {
    document().body().expect("body should exist")
}

pub fn root() -> HtmlElement {
    document()
        .document_element()
        .expect("documentElement should exist")
        .unchecked_into()
}

pub fn el(id: &str) -> HtmlElement {
    document()
        .get_element_by_id(id)
        .unwrap_or_else(|| panic!("missing element #{id}"))
        .unchecked_into()
}

pub fn input(id: &str) -> HtmlInputElement {
    document()
        .get_element_by_id(id)
        .unwrap_or_else(|| panic!("missing input #{id}"))
        .unchecked_into()
}

pub fn select(id: &str) -> HtmlSelectElement {
    document()
        .get_element_by_id(id)
        .unwrap_or_else(|| panic!("missing select #{id}"))
        .unchecked_into()
}

pub fn button(id: &str) -> HtmlButtonElement {
    document()
        .get_element_by_id(id)
        .unwrap_or_else(|| panic!("missing button #{id}"))
        .unchecked_into()
}

pub fn create(tag: &str) -> HtmlElement {
    document()
        .create_element(tag)
        .unwrap_or_else(|_| panic!("cannot create <{tag}>"))
        .unchecked_into()
}

pub fn toggle_class(element: &Element, class: &str, on: bool) {
    let list = element.class_list();
    if on {
        let _ = list.add_1(class);
    } else {
        let _ = list.remove_1(class);
    }
}

pub fn set_css_var(name: &str, value: &str) {
    let _ = root().style().set_property(name, value);
}

pub fn now_ms() -> f64 {
    js_sys::Date::now()
}

pub fn perf_now_ms() -> f64 {
    window()
        .performance()
        .map_or_else(now_ms, |p| p.now())
}
