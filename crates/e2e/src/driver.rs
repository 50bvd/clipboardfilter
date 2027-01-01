//! Drives the interface of the app with WebKitWebDriver (WebDriver protocol).

use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;
use std::{env, fs};

use serde_json::{Value, json};

use crate::common::{Checked, until};
use crate::linux::Session;

/// Key of the elements in the answers.
const ELEMENT: &str = "element-6066-11e4-a52e-4f735466cecf";
/// A free one, for tests that run at the same time.
static PORT: LazyLock<u16> = LazyLock::new(|| {
    let server = TcpListener::bind(("127.0.0.1", 0)).expect("port");
    server.local_addr().expect("port").port()
});

/// Keys that are not characters, for [`Driver::type_in`].
pub const BACKSPACE: &str = "\u{E003}";
pub const ENTER: &str = "\u{E007}";
pub const SHIFT: &str = "\u{E008}";
pub const CONTROL: &str = "\u{E009}";
pub const ALT: &str = "\u{E00A}";
pub const ESCAPE: &str = "\u{E00C}";

/// Some distributions have no WebKitWebDriver, or one that never answers
/// (`E2E_NO_DRIVER`).
pub fn is_available() -> bool {
    let disabled = env::var("E2E_NO_DRIVER").is_ok_and(|v| !v.is_empty());
    let path = env::var_os("PATH").unwrap_or_default();
    !disabled && env::split_paths(&path).any(|d| d.join("WebKitWebDriver").exists())
}

/// A minimal request: some versions of the driver refuse the headers of the
/// usual libraries.
fn request(method: &str, path: &str, body: Option<&Value>) -> Checked<Value> {
    let mut stream = TcpStream::connect(("127.0.0.1", *PORT))?;
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    let body = body.map(Value::to_string).unwrap_or_default();
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n", *PORT);
    if !body.is_empty() {
        head += &format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            body.len()
        );
    }
    stream.write_all(format!("{head}Connection: close\r\n\r\n{body}").as_bytes())?;

    let mut answer = Vec::new();
    let mut part = [0; 65536];
    let (head, body) = loop {
        let length = stream.read(&mut part)?;
        answer.extend_from_slice(&part[..length]);
        // The connection is not always closed at the end
        if let Some(i) = answer.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&answer[..i]).to_lowercase();
            let size = head.lines().find_map(|l| l.strip_prefix("content-length:"));
            let size = size.and_then(|s| s.trim().parse::<usize>().ok());
            if length == 0 || size.is_some_and(|size| answer.len() >= i + 4 + size) {
                break (head, &answer[i + 4..]);
            }
        } else if length == 0 {
            return Err(format!("{path}: no answer").into());
        }
    };
    let value =
        serde_json::from_slice::<Value>(body).map_err(|e| format!("{path}: {e}"))?["value"].take();
    if !head.starts_with("http/1.1 200") {
        let error: String = value.to_string().chars().take(500).collect();
        return Err(format!("{path}: {error}").into());
    }
    Ok(value)
}

pub struct Driver {
    session: String,
}

impl Driver {
    /// Starts the app, driven by this test.
    pub fn start(session: &Session, app: &Path, args: &[&str]) -> Checked<Self> {
        session.start("WebKitWebDriver", &[&format!("--port={}", *PORT)])?;
        until("WebKitWebDriver", || {
            request("GET", "/status", None).map(Some)
        })?;
        let options = json!({ "binary": app, "args": args });
        let capabilities = json!({ "alwaysMatch": { "webkitgtk:browserOptions": options } });
        let started = request(
            "POST",
            "/session",
            Some(&json!({ "capabilities": capabilities })),
        )?;
        let id = started["sessionId"].as_str().ok_or("no session")?;
        Ok(Driver {
            session: format!("/session/{id}"),
        })
    }

    fn get(&self, path: &str) -> Checked<Value> {
        request("GET", &(self.session.clone() + path), None)
    }

    fn post(&self, path: &str, body: &Value) -> Checked<Value> {
        request("POST", &(self.session.clone() + path), Some(body))
    }

    /// Path of the first element of a CSS selector.
    fn element(&self, selector: &str) -> Checked<String> {
        let query = json!({ "using": "css selector", "value": selector });
        let found = self.post("/element", &query);
        let found = found.map_err(|e| format!("{selector}: {e}"))?;
        let id = found[ELEMENT].as_str().ok_or("no element")?;
        Ok(format!("/element/{id}"))
    }

    pub fn count(&self, selector: &str) -> Checked<usize> {
        let query = json!({ "using": "css selector", "value": selector });
        let found = self.post("/elements", &query)?;
        Ok(found.as_array().map_or(0, Vec::len))
    }

    pub fn wait_for(&self, selector: &str) -> Checked {
        until(selector, || self.element(selector).map(Some))?;
        Ok(())
    }

    pub fn wait_for_count(&self, selector: &str, count: usize) -> Checked {
        until(&format!("{count} {selector}"), || {
            let found = self.count(selector)?;
            if found == count {
                Ok(Some(()))
            } else {
                Err(found.to_string().into())
            }
        })
    }

    pub fn click(&self, selector: &str) -> Checked {
        // The list may be rebuilt between both requests
        until(&format!("click on {selector}"), || {
            self.click_once(selector).map(Some)
        })
    }

    /// Without waiting for an element that can be clicked.
    pub fn click_once(&self, selector: &str) -> Checked {
        let element = self.element(selector)?;
        let id = element.trim_start_matches("/element/");
        // Some versions of the driver do not scroll by themselves, and miss
        // what is still moving
        let script = "const [element, done] = arguments; \
            element.scrollIntoView({ block: 'center' }); \
            const moving = document.getAnimations() \
                .filter(a => a.effect.getTiming().iterations !== Infinity); \
            Promise.allSettled(moving.map(a => a.finished)).then(() => done())";
        let args = json!([{ ELEMENT: id }]);
        self.post("/execute/async", &json!({ "script": script, "args": args }))?;
        self.post(&(element + "/click"), &json!({}))?;
        Ok(())
    }

    pub fn windows(&self) -> Checked<Vec<String>> {
        Ok(serde_json::from_value(self.get("/window/handles")?)?)
    }

    pub fn use_window(&mut self, window: &str) -> Checked {
        self.post("/window", &json!({ "handle": window }))?;
        Ok(())
    }

    /// Types a text, or keys, in a field. For a file field: its path.
    pub fn type_in(&self, selector: &str, text: &str) -> Checked {
        until(&format!("typing in {selector}"), || {
            let path = self.element(selector)? + "/value";
            self.post(&path, &json!({ "text": text })).map(|_| Some(()))
        })
    }

    /// Replaces the text of a field, with the keyboard.
    pub fn fill(&self, selector: &str, text: &str) -> Checked {
        let length = self.property(selector, "value")?.chars().count();
        self.type_in(selector, &(BACKSPACE.repeat(length) + text))
    }

    /// Puts a text in a field at once, as a paste does: the driver cannot type
    /// every character.
    pub fn paste(&self, selector: &str, text: &str) -> Checked {
        let script = "const field = document.querySelector(arguments[0]); \
            field.value = arguments[1]; field.dispatchEvent(new Event('input', { bubbles: true }))";
        let body = json!({ "script": script, "args": [selector, text] });
        self.post("/execute/sync", &body)?;
        Ok(())
    }

    pub fn text(&self, selector: &str) -> Checked<String> {
        // Not /text, which is empty for a hidden element
        self.property(selector, "textContent")
    }

    /// A property: `value`, `checked`, `hidden`…
    pub fn property(&self, selector: &str, name: &str) -> Checked<String> {
        let path = format!("{}/property/{name}", self.element(selector)?);
        Ok(match self.get(&path)? {
            Value::String(text) => text,
            value => value.to_string(),
        })
    }

    pub fn wait_for_property(&self, selector: &str, name: &str, expected: &str) -> Checked {
        until(&format!("{selector} {name} = {expected:?}"), || {
            let value = self.property(selector, name)?;
            if value == expected {
                Ok(Some(()))
            } else {
                Err(value.into())
            }
        })
    }

    /// Runs a command of the app as its interface does. An error starts with
    /// `error`.
    pub fn invoke(&self, command: &str, arguments: &Value) -> Checked<Value> {
        let script = "const [command, args, done] = arguments; \
            window.__TAURI_INTERNALS__.invoke(command, args).then(done, e => done('error ' + e))";
        let body = json!({ "script": script, "args": [command, arguments] });
        self.post("/execute/async", &body)
    }

    /// Value of an expression in the page.
    pub fn evaluate(&self, expression: &str) -> Checked<Value> {
        let script = format!("return {expression}");
        self.post("/execute/sync", &json!({ "script": script, "args": [] }))
    }

    /// What is on the screen, in the log of a failure.
    pub fn describe(&self) -> Checked<String> {
        let script = "(() => { \
            const name = e => e && (e.id || e.className || e.tagName); \
            const shown = s => [...document.querySelectorAll(s)].map(e => name(e) + ': ' + e.textContent.trim().slice(0, 80)); \
            const save = document.getElementById('filter-save')?.getBoundingClientRect(); \
            const under = save && document.elementFromPoint(save.x + save.width / 2, save.y + save.height / 2); \
            return JSON.stringify({ size: [innerWidth, innerHeight, devicePixelRatio], focus: name(document.activeElement), \
                active: shown('.active'), dialogs: shown('.dialog-overlay'), save, under: name(under), \
                fields: [...document.querySelectorAll('#filter-modal input')].map(e => e.value), browser: navigator.userAgent }); })()";
        Ok(self
            .evaluate(script)?
            .as_str()
            .unwrap_or_default()
            .to_owned())
    }

    pub fn screenshot(&self, directory: Option<&Path>, name: &str) -> Checked {
        if let Some(directory) = directory {
            let image = self.get("/screenshot")?;
            let image = decode_base64(image.as_str().unwrap_or_default());
            fs::write(directory.join(format!("{name}.png")), image)?;
        }
        Ok(())
    }
}

fn decode_base64(text: &str) -> Vec<u8> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let digit = |c| ALPHABET.iter().position(|a| *a == c);
    let digits: Vec<usize> = text.bytes().filter_map(digit).collect();
    let bytes = digits.chunks(4).flat_map(|chunk| {
        let bits = chunk.iter().fold(0, |bits, d| bits << 6 | d) << (6 * (4 - chunk.len()));
        let bytes = [(bits >> 16) as u8, (bits >> 8) as u8, bits as u8];
        bytes.into_iter().take(chunk.len() - 1)
    });
    bytes.collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64() {
        for (text, decoded) in [
            ("", ""),
            ("TQ==", "M"),
            ("TWE=", "Ma"),
            ("TWFuTWFu", "ManMan"),
        ] {
            assert_eq!(super::decode_base64(text), decoded.as_bytes());
        }
    }
}
