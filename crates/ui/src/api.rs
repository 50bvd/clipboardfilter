//! Calls to the app, and its events.

use js_sys::JSON;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use wasm_bindgen::prelude::*;

use crate::dialogs;
use crate::i18n::error_message;

#[wasm_bindgen(js_namespace = ["window", "__TAURI_INTERNALS__"])]
extern "C" {
    #[wasm_bindgen(catch)]
    async fn invoke(command: &str, arguments: &JsValue) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(js_name = transformCallback)]
    fn transform_callback(callback: &JsValue) -> JsValue;
}

fn to_js(value: &Value) -> JsValue {
    JSON::parse(&value.to_string()).unwrap_or_default()
}

fn from_js<T: DeserializeOwned>(value: &JsValue) -> Option<T> {
    let text = JSON::stringify(value).ok()?.as_string()?;
    serde_json::from_str(&text).ok()
}

/// Calls a command of `ipc.rs`. An error is a code, see [`error_message`].
pub async fn call<T: DeserializeOwned>(channel: &str, args: Value) -> Result<T, String> {
    let request = to_js(&json!({ "channel": channel, "args": args }));
    match invoke("ipc", &request).await {
        Ok(result) => from_js(&result).ok_or_else(|| "unknown".to_owned()),
        Err(code) => Err(code.as_string().unwrap_or_else(|| "unknown".to_owned())),
    }
}

/// Like [`call`], and shows the error if there is one.
pub async fn call_or_alert<T: DeserializeOwned>(channel: &str, args: Value) -> Option<T> {
    match call(channel, args).await {
        Ok(result) => Some(result),
        Err(code) => {
            dialogs::alert(&error_message(&code)).await;
            None
        }
    }
}

/// Calls a command without waiting for its result.
pub fn send(channel: &'static str, args: Value) {
    wasm_bindgen_futures::spawn_local(async move {
        if let Err(code) = call::<Value>(channel, args).await {
            web_sys::console::error_2(&channel.into(), &code.into());
        }
    });
}

/// Listens to an event of the app, as long as the window is open.
pub fn listen<T: DeserializeOwned + 'static>(event: &str, mut action: impl FnMut(T) + 'static) {
    let callback = Closure::<dyn FnMut(JsValue)>::new(move |message: JsValue| {
        let payload = js_sys::Reflect::get(&message, &"payload".into());
        if let Some(payload) = payload.ok().and_then(|p| from_js(&p)) {
            action(payload);
        }
    });
    let arguments = to_js(&json!({ "event": event, "target": { "kind": "Any" } }));
    let handler = transform_callback(&callback.into_js_value());
    let _ = js_sys::Reflect::set(&arguments, &"handler".into(), &handler);
    wasm_bindgen_futures::spawn_local(async move {
        if let Err(error) = invoke("plugin:event|listen", &arguments).await {
            web_sys::console::error_1(&error);
        }
    });
}
