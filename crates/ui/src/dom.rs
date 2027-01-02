//! Shortcuts for the page.

use std::cell::Cell;
use std::cmp::Ordering;
use std::rc::Rc;

use js_sys::Reflect;
use wasm_bindgen::convert::FromWasmAbi;
use wasm_bindgen::prelude::*;
use web_sys::{Document, Event, EventTarget, HtmlElement, HtmlInputElement, Window};

pub fn window() -> Window {
    web_sys::window().expect("window")
}

pub fn document() -> Document {
    window().document().expect("document")
}

pub fn body() -> HtmlElement {
    document().body().expect("body")
}

pub fn exists(id: &str) -> bool {
    document().get_element_by_id(id).is_some()
}

/// The element of the page with this id.
pub fn find<T: JsCast>(id: &str) -> T {
    let element = document().get_element_by_id(id);
    let element = element.and_then(|e| e.dyn_into().ok());
    element.unwrap_or_else(|| panic!("no element #{id}"))
}

pub fn html(id: &str) -> HtmlElement {
    find(id)
}

pub fn input(id: &str) -> HtmlInputElement {
    find(id)
}

/// The elements of a CSS selector.
pub fn all(selector: &str) -> Vec<HtmlElement> {
    let list = document().query_selector_all(selector).expect(selector);
    (0..list.length())
        .filter_map(|i| list.get(i)?.dyn_into().ok())
        .collect()
}

pub fn set_text(id: &str, text: &str) {
    html(id).set_text_content(Some(text));
}

pub fn show(id: &str, visible: bool) {
    html(id).set_hidden(!visible);
}

/// Value of a text field, a text area or a list.
pub fn value(id: &str) -> String {
    let value = Reflect::get(&html(id), &"value".into()).unwrap_or_default();
    value.as_string().unwrap_or_default()
}

pub fn set_value(id: &str, value: &str) {
    let _ = Reflect::set(&html(id), &"value".into(), &value.into());
}

pub fn is_checked(id: &str) -> bool {
    input(id).checked()
}

pub fn set_checked(id: &str, checked: bool) {
    input(id).set_checked(checked);
}

pub fn has_class(element: &HtmlElement, class: &str) -> bool {
    element.class_list().contains(class)
}

pub fn toggle_class(element: &HtmlElement, class: &str, on: bool) {
    let _ = element.class_list().toggle_with_force(class, on);
}

pub fn attribute(element: &HtmlElement, name: &str) -> String {
    element.get_attribute(name).unwrap_or_default()
}

pub fn create<T: JsCast>(tag: &str, class: &str, text: &str) -> T {
    let element: HtmlElement = document()
        .create_element(tag)
        .and_then(|e| e.dyn_into().map_err(Into::into))
        .expect(tag);
    if !class.is_empty() {
        element.set_class_name(class);
    }
    if !text.is_empty() {
        element.set_text_content(Some(text));
    }
    element.dyn_into().expect(tag)
}

pub fn append(parent: &HtmlElement, child: &HtmlElement) {
    let _ = parent.append_child(child);
}

/// Texts inserted in HTML must go through this function.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// Order of two texts in the language of the system.
pub fn compare(a: &str, b: &str) -> Ordering {
    let (none, options) = (js_sys::Array::new(), js_sys::Object::new());
    let a = js_sys::JsString::from(a);
    a.locale_compare(b, &none, &options).cmp(&0)
}

/// Calls a function at each event, as long as the page is open.
pub fn on<E: FromWasmAbi + 'static>(
    target: &EventTarget,
    event: &str,
    action: impl FnMut(E) + 'static,
) {
    let callback = Closure::<dyn FnMut(E)>::new(action).into_js_value();
    let _ = target.add_event_listener_with_callback(event, callback.unchecked_ref());
}

/// Starts a task at each event of an element.
pub fn on_async<F: Future<Output = ()> + 'static>(
    id: &str,
    event: &str,
    action: impl Fn() -> F + 'static,
) {
    on(&html(id), event, move |_: Event| {
        wasm_bindgen_futures::spawn_local(action());
    });
}

/// Receives the events of the page before everything else, until it is dropped.
pub struct Capture<E: 'static> {
    event: &'static str,
    callback: Option<Closure<dyn FnMut(E)>>,
}

impl<E: FromWasmAbi + 'static> Capture<E> {
    pub fn new(event: &'static str, action: impl FnMut(E) + 'static) -> Self {
        let callback = Closure::<dyn FnMut(E)>::new(action);
        let function = callback.as_ref().unchecked_ref();
        let _ = document().add_event_listener_with_callback_and_bool(event, function, true);
        Capture {
            event,
            callback: Some(callback),
        }
    }
}

impl<E: 'static> Drop for Capture<E> {
    fn drop(&mut self) {
        let Some(callback) = self.callback.take() else {
            return;
        };
        let function = callback.as_ref().unchecked_ref();
        let _ = document().remove_event_listener_with_callback_and_bool(self.event, function, true);
        // It may be the function being called: freed once it has returned
        wasm_bindgen_futures::spawn_local(async move { drop(callback) });
    }
}

pub fn after(milliseconds: i32, action: impl FnOnce() + 'static) {
    let callback = Closure::once_into_js(action);
    let _ = window().set_timeout_with_callback_and_timeout_and_arguments_0(
        callback.unchecked_ref(),
        milliseconds,
    );
}

/// Runs an action once its calls have stopped for a moment.
#[derive(Clone)]
pub struct Debounce {
    delay: i32,
    last: Rc<Cell<u64>>,
}

impl Debounce {
    pub fn new(delay: i32) -> Self {
        Debounce {
            delay,
            last: Rc::default(),
        }
    }

    pub fn run(&self, action: impl FnOnce() + 'static) {
        let turn = self.last.get() + 1;
        self.last.set(turn);
        let last = Rc::clone(&self.last);
        after(self.delay, move || {
            if last.get() == turn {
                action();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_is_escaped() {
        assert_eq!(
            escape(r#"<img src=x onerror="a('b')">&"#),
            "&lt;img src=x onerror=&quot;a(&#39;b&#39;)&quot;&gt;&amp;"
        );
    }
}
