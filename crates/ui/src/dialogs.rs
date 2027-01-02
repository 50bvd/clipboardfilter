//! Messages and questions above the page.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use futures_channel::oneshot;
use wasm_bindgen::JsCast;
use web_sys::{Event, HtmlElement, HtmlInputElement, KeyboardEvent, MouseEvent};

use crate::dom::{self, Capture, append, create};
use crate::i18n::t;
use crate::state;

const FOLDER_ICONS: [&str; 20] = [
    "📁", "💼", "🎯", "📊", "🔧", "💡", "🎨", "🚀", "⭐", "🔥", "💻", "💰", "👤", "🏥", "👔", "⚙️",
    "💬", "📝", "🎮", "📱",
];

/// Closes a dialog with its answer (`None`: cancelled). Only the first answer
/// counts.
struct Answer<T>(Rc<RefCell<Option<oneshot::Sender<Option<T>>>>>);

impl<T> Clone for Answer<T> {
    fn clone(&self) -> Self {
        Answer(Rc::clone(&self.0))
    }
}

impl<T> Answer<T> {
    fn give(&self, answer: Option<T>) {
        if let Some(sender) = self.0.borrow_mut().take() {
            let _ = sender.send(answer);
        }
    }
}

struct Dialog<T> {
    overlay: HtmlElement,
    content: HtmlElement,
    buttons: HtmlElement,
    answer: Answer<T>,
    receiver: oneshot::Receiver<Option<T>>,
}

impl<T: 'static> Dialog<T> {
    fn new(class: &str, text: &str) -> Self {
        let (sender, receiver) = oneshot::channel();
        let content: HtmlElement = create("div", "dialog-box", "");
        let _ = content.set_attribute("role", "dialog");
        let _ = content.set_attribute("aria-modal", "true");
        append(&content, &create("div", class, text));
        Dialog {
            overlay: create("div", "dialog-overlay", ""),
            content,
            buttons: create("div", "dialog-buttons", ""),
            answer: Answer(Rc::new(RefCell::new(Some(sender)))),
            receiver,
        }
    }

    fn message(text: &str) -> Self {
        Self::new("dialog-message", text)
    }

    fn title(text: &str) -> Self {
        Self::new("dialog-title", text)
    }

    /// A button that closes the dialog.
    fn button(
        &self,
        parent: &HtmlElement,
        class: &str,
        text: &str,
        value: impl Fn() -> Option<T> + 'static,
    ) -> HtmlElement {
        let button: HtmlElement = create("button", class, text);
        let answer = self.answer.clone();
        dom::on(&button, "click", move |_: Event| answer.give(value()));
        append(parent, &button);
        button
    }

    fn cancel_button(&self) -> HtmlElement {
        let text = t("filterForm.cancel");
        self.button(&self.buttons, "btn btn-secondary", &text, || None)
    }

    /// A text field, selected when the dialog opens. Enter validates it.
    fn text_field(
        &self,
        text: &str,
        max_length: i32,
        value: impl Fn(&str) -> Option<T> + Clone + 'static,
    ) -> HtmlInputElement {
        let input: HtmlInputElement = create("input", "form-input", "");
        input.set_type("text");
        input.set_value(text);
        input.set_max_length(max_length);
        append(&self.content, &input);
        self.cancel_button();

        let read = {
            let input = input.clone();
            move || value(input.value().trim())
        };
        let answer = self.answer.clone();
        let on_enter = read.clone();
        dom::on(&input, "keydown", move |event: KeyboardEvent| {
            if event.key() == "Enter" {
                // Or the key would also press the button focused afterwards
                event.prevent_default();
                answer.give(on_enter());
            }
        });
        self.button(&self.buttons, "btn btn-primary", "OK", read);
        input
    }

    /// Shows the dialog until it is answered.
    async fn show(self, focused: &HtmlElement) -> Option<T> {
        let previous = dom::document().active_element();
        append(&self.content, &self.buttons);
        append(&self.overlay, &self.content);

        let answer = self.answer.clone();
        let overlay = self.overlay.clone();
        dom::on(&self.overlay, "mousedown", move |event: MouseEvent| {
            if event.target().as_ref() == Some(overlay.as_ref()) {
                answer.give(None);
            }
        });
        let answer = self.answer.clone();
        let keys = Capture::new("keydown", move |event: KeyboardEvent| {
            if event.key() == "Escape" {
                event.stop_propagation();
                answer.give(None);
            }
        });
        append(&dom::body(), &self.overlay);
        let _ = focused.focus();
        if let Some(input) = focused.dyn_ref::<HtmlInputElement>() {
            input.select();
        }

        let result = self.receiver.await;
        drop(keys);
        self.overlay.remove();
        if let Some(previous) = previous.and_then(|e| e.dyn_into::<HtmlElement>().ok()) {
            let _ = previous.focus();
        }
        result.ok().flatten()
    }
}

pub async fn alert(message: &str) {
    let dialog = Dialog::message(message);
    let ok = dialog.button(&dialog.buttons, "btn btn-primary", "OK", || Some(()));
    dialog.show(&ok).await;
}

async fn ask(message: &str, class: &str) -> bool {
    let dialog = Dialog::message(message);
    let cancel = dialog.cancel_button();
    dialog.button(&dialog.buttons, class, "OK", || Some(()));
    dialog.show(&cancel).await.is_some()
}

pub async fn confirm(message: &str) -> bool {
    ask(message, "btn btn-primary").await
}

/// For what cannot be undone.
pub async fn confirm_danger(message: &str) -> bool {
    ask(message, "btn btn-danger").await
}

pub async fn prompt(message: &str, text: &str) -> Option<String> {
    let dialog = Dialog::message(message);
    let input = dialog.text_field(text, 200, |value| Some(value.to_owned()));
    dialog.show(&input).await
}

/// Asks the name and the icon of a folder.
pub async fn folder(title: &str, name: &str, icon: &str) -> Option<(String, String)> {
    let dialog = Dialog::title(title);
    let chosen = Rc::new(RefCell::new(icon.to_owned()));
    let picker: HtmlElement = create("div", "emoji-picker", "");
    for icon in FOLDER_ICONS {
        let button: HtmlElement = create("button", "emoji-btn", icon);
        let _ = button.set_attribute("type", "button");
        dom::toggle_class(&button, "selected", *chosen.borrow() == icon);
        let chosen = Rc::clone(&chosen);
        let clicked = button.clone();
        dom::on(&button, "click", move |_: Event| {
            *chosen.borrow_mut() = icon.to_owned();
            for other in dom::all(".emoji-btn") {
                dom::toggle_class(&other, "selected", other == clicked);
            }
        });
        append(&picker, &button);
    }
    append(&dialog.content, &picker);
    let input = dialog.text_field(name, 80, move |name| {
        (!name.is_empty()).then(|| (name.to_owned(), chosen.borrow().clone()))
    });
    input.set_placeholder(&t("folders.createPrompt"));
    dialog.show(&input).await
}

/// Asks for some filters among `(id, name, category)`; returns their ids.
pub async fn choose_filters(
    title: &str,
    filters: Vec<(String, String, String)>,
) -> Option<HashSet<String>> {
    let dialog = Dialog::title(title);
    dom::toggle_class(&dialog.content, "dialog-wide", true);
    let search: HtmlInputElement = create("input", "form-input", "");
    search.set_type("search");
    search.set_placeholder(&t("config.searchPlaceholder"));
    append(&dialog.content, &search);

    let chosen: Rc<RefCell<HashSet<String>>> = Rc::default();
    let cancel = dialog.cancel_button();
    let result = Rc::clone(&chosen);
    let next = dialog.button(
        &dialog.buttons,
        "btn btn-primary",
        &t("library.next"),
        move || Some(result.borrow().clone()),
    );
    // Nothing to do without any filter
    let allow = move |allowed: bool| {
        let _ = next.toggle_attribute_with_force("disabled", !allowed);
    };
    allow(false);
    let allow = Rc::new(allow);

    let list: HtmlElement = create("div", "dialog-list dialog-filters", "");
    let mut rows = Vec::new();
    for (id, name, category) in filters {
        let row: HtmlElement = create("label", "library-filter", "");
        let check: HtmlInputElement = create("input", "", "");
        check.set_type("checkbox");
        append(&row, &check);
        append(&row, &create("span", "library-filter-name", &name));
        append(&row, &create("span", "library-example", &category));
        append(&list, &row);
        rows.push((format!("{name} {category}").to_lowercase(), row));
        let (chosen, allow, source) = (Rc::clone(&chosen), Rc::clone(&allow), check.clone());
        dom::on(&check, "change", move |_: Event| {
            let mut chosen = chosen.borrow_mut();
            if source.checked() {
                chosen.insert(id.clone());
            } else {
                chosen.remove(&id);
            }
            allow(!chosen.is_empty());
        });
    }
    append(&dialog.content, &list);
    let field = search.clone();
    dom::on(&search, "input", move |_: Event| {
        let text = field.value().trim().to_lowercase();
        for (name, row) in &rows {
            row.set_hidden(!name.contains(&text));
        }
    });
    drop(cancel);
    dialog.show(&search).await
}

/// Asks for one of the folders; returns its id.
pub async fn choose_folder() -> Option<String> {
    let dialog = Dialog::title(&t("folders.copyTo"));
    let list: HtmlElement = create("div", "dialog-list", "");
    let mut first = None;
    for folder in state::read(|s| s.folders.clone()) {
        let text = format!("{} {}", folder.icon(), folder.name);
        let id = folder.id;
        let button = dialog.button(&list, "dialog-list-item", &text, move || Some(id.clone()));
        first.get_or_insert(button);
    }
    append(&dialog.content, &list);
    let cancel = dialog.cancel_button();
    dialog.show(first.as_ref().unwrap_or(&cancel)).await
}
