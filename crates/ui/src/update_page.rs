//! The update window: the new version, its notes and the download.

use std::cell::RefCell;

use serde::Deserialize;
use serde_json::{Value, json};
use web_sys::{Event, KeyboardEvent};

use crate::api::{call, listen as listen_app, send};
use crate::dom::{self, set_text, show};
use crate::i18n::{lookup, set_translations, t, t_with, translate_page};
use crate::main_page::is_dark;
use crate::state::Settings;
use crate::updates::{UpdateInfo, disable};

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Download {
    /// `idle`, `downloading`, `verifying`, `ready`, `installing` or `error`
    phase: String,
    received: u64,
    total: u64,
    bytes_per_second: u64,
    error: Option<String>,
    /// Whether this copy of the app can install the update itself
    supported: bool,
}

thread_local! {
    static INFO: RefCell<Option<UpdateInfo>> = const { RefCell::new(None) };
    static DOWNLOAD: RefCell<Option<Download>> = const { RefCell::new(None) };
}

fn megabytes(bytes: u64) -> String {
    let size = bytes as f64 / (1024.0 * 1024.0);
    match bytes {
        0 => "0 MB".into(),
        _ if size >= 100.0 => format!("{size:.0} MB"),
        _ => format!("{size:.1} MB"),
    }
}

// ---------- Release notes ----------

/// Removes what is between two marks, or only the marks (`keep`).
fn unwrap(text: &str, start: &str, end: &str, keep: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find(start) {
        let inside = &rest[i + start.len()..];
        match inside.find(end) {
            Some(length) if length > 0 || !keep => {
                out.push_str(&rest[..i]);
                if keep {
                    out.push_str(&inside[..length]);
                }
                rest = &inside[length + end.len()..];
            }
            _ => {
                out.push_str(&rest[..i + start.len()]);
                rest = inside;
            }
        }
    }
    out + rest
}

/// `[text](address)` → `text`
fn without_links(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(i) = rest.find('[') {
        let inside = &rest[i + 1..];
        let link = inside.split_once("](").and_then(|(text, after)| {
            let (address, after) = after.split_once(')')?;
            (!text.is_empty() && !text.contains(']') && !address.is_empty())
                .then_some((text, after))
        });
        if let Some((text, after)) = link {
            out.push_str(&rest[..i]);
            out.push_str(text);
            rest = after;
        } else {
            out.push_str(&rest[..=i]);
            rest = inside;
        }
    }
    out + rest
}

/// GitHub adds ` by @author in https://…` to the titles of the changes.
fn without_authors(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(i) = rest.find(" by @") {
        let author = &rest[i + " by @".len()..];
        let in_name = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
        let address = author.trim_start_matches(in_name);
        let named = address.len() < author.len();
        if let Some(address) = address.strip_prefix(" in https://").filter(|_| named) {
            out.push_str(&rest[..i]);
            rest = address.trim_start_matches(|c: char| !c.is_whitespace());
        } else {
            out.push_str(&rest[..i + 1]);
            rest = &rest[i + 1..];
        }
    }
    out + rest
}

/// Release notes are in Markdown: shown as plain text, never as HTML.
fn plain_notes(markdown: &str) -> String {
    let mut text = markdown.replace("\r\n", "\n");
    // Comments, including nested or unfinished ones
    loop {
        let mut next = unwrap(&text, "<!--", "-->", false);
        if let Some(i) = next.find("<!--") {
            next.truncate(i);
        }
        if next == text {
            break;
        }
        text = next;
    }
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines() {
        let line = without_authors(line);
        let line = line.as_str();
        if line.starts_with("**Full Changelog**:") || line.starts_with("Full Changelog:") {
            continue;
        }
        let title = line.trim_start_matches('#');
        let level = line.len() - title.len();
        let line = if (1..=6).contains(&level) {
            title.trim_start()
        } else {
            line
        };
        let line = unwrap(&unwrap(line, "**", "**", true), "`", "`", true);
        let line = without_links(&line);
        let item = line.trim_start();
        let item = item.strip_prefix("- ").or_else(|| item.strip_prefix("* "));
        // No empty line before an item, nor two in a row
        let after_empty = lines.last().is_none_or(String::is_empty);
        if let Some(item) = item {
            if after_empty {
                lines.pop();
            }
            lines.push(format!("• {}", item.trim_start()));
        } else if !(line.trim().is_empty() && after_empty) {
            lines.push(line.trim_end().to_owned());
        }
    }
    lines.join("\n").trim().to_owned()
}

// ---------- Window ----------

fn render() {
    let (Some(info), Some(download)) = (
        INFO.with_borrow(Clone::clone),
        DOWNLOAD.with_borrow(Clone::clone),
    ) else {
        return;
    };
    let available = info.is_available();
    let versions = [("current", info.current.as_str()), ("latest", &info.latest)];
    if available {
        set_text(
            "update-title",
            &t_with("updates.windowHeading", &[("version", &info.latest)]),
        );
        set_text("update-versions", &t_with("updates.versions", &versions));
    } else {
        set_text(
            "update-title",
            &t_with("updates.upToDate", &[("version", &info.current)]),
        );
        set_text("update-versions", "");
    }
    let notes = plain_notes(&info.notes);
    set_text("update-notes", &notes);
    show("notes-block", available && !notes.is_empty());

    let phase = download.phase.as_str();
    let busy = matches!(phase, "downloading" | "verifying" | "installing");
    let (ready, failed) = (phase == "ready", phase == "error");
    render_progress(&download, busy || ready);

    let (message, kind) = if failed {
        let code = download.error.as_deref().unwrap_or("downloadFailed");
        let message = lookup(&format!("updates.errors.{code}"));
        (
            message.unwrap_or_else(|| t("updates.errors.downloadFailed")),
            " error",
        )
    } else if available && !download.supported {
        (t("updates.manualOnly"), "")
    } else if ready {
        (t("updates.readyHint"), " success")
    } else {
        (String::new(), "")
    };
    set_text("update-message", &message);
    dom::html("update-message").set_class_name(&format!("update-message{kind}"));
    show("update-message", !message.is_empty());

    let can_start = phase == "idle" || failed;
    show("skip-btn", available && !busy && !ready);
    show("later-btn", !busy);
    set_text(
        "later-btn",
        &if available {
            t("updates.later")
        } else {
            t("updates.close")
        },
    );
    show("cancel-btn", phase == "downloading");
    show("page-btn", available && (!download.supported || failed));
    show("download-btn", available && download.supported && can_start);
    let start = if failed {
        t("updates.retry")
    } else {
        t("updates.downloadInstall")
    };
    set_text("download-btn", &start);
    show("install-btn", ready || phase == "installing");
    disable("install-btn", phase == "installing");
}

fn render_progress(download: &Download, visible: bool) {
    let Download {
        received,
        total,
        bytes_per_second: speed,
        ..
    } = *download;
    let phase = download.phase.as_str();
    let percent = match total {
        0 => 0,
        _ => ((received as f64 / total as f64 * 100.0).round() as u64).min(100),
    };
    let (label, detail) = match phase {
        "downloading" => {
            let label = t_with("updates.downloading", &[("percent", &percent.to_string())]);
            let mut detail = format!("{} / {}", megabytes(received), megabytes(total));
            if speed > 0 {
                detail += &format!(" · {}/s", megabytes(speed));
            }
            (label, detail)
        }
        "verifying" => (t("updates.verifying"), String::new()),
        "ready" => (t("updates.ready"), megabytes(total)),
        "installing" => (t("updates.installing"), String::new()),
        _ => Default::default(),
    };
    set_text("progress-label", &label);
    set_text("progress-detail", &detail);

    let bar = dom::html("progress-bar");
    let unknown = phase == "downloading" && total == 0;
    let waiting = matches!(phase, "verifying" | "installing") || unknown;
    dom::toggle_class(&bar, "indeterminate", waiting);
    let _ = bar.set_attribute("aria-valuenow", &percent.to_string());
    let width = if phase == "ready" { 100 } else { percent };
    let style = dom::html("progress-fill").style();
    let _ = style.set_property("width", &format!("{width}%"));
    show("progress-block", visible);
}

fn receive_download(download: Download) {
    DOWNLOAD.set(Some(download));
    render();
}

fn listen() {
    dom::on_async("download-btn", "click", || async {
        if let Ok(download) = call("updates:download", json!([])).await {
            receive_download(download);
        }
    });
    for (button, channel) in [
        ("cancel-btn", "updates:cancel"),
        ("install-btn", "updates:install"),
        ("later-btn", "updates:close-window"),
        ("skip-btn", "updates:skip"),
        ("page-btn", "updates:open"),
    ] {
        dom::on(&dom::html(button), "click", move |_: Event| {
            send(channel, json!([]))
        });
    }
    dom::on(&dom::document(), "keydown", |event: KeyboardEvent| {
        let installing =
            DOWNLOAD.with_borrow(|d| d.as_ref().is_some_and(|d| d.phase == "installing"));
        if event.key() == "Escape" && !installing {
            send("updates:close-window", json!([]));
        }
    });
    listen_app("update-status", |info: UpdateInfo| {
        if info.status != "checking" {
            INFO.set(Some(info));
            render();
        }
    });
    listen_app("update-download", receive_download);
}

pub async fn start() {
    #[derive(Deserialize)]
    struct Initial {
        settings: Settings,
        translations: Value,
    }
    if let Ok(initial) = call::<Initial>("app:get-state", json!([])).await {
        set_translations(initial.translations);
        let dark = is_dark(&initial.settings.theme);
        dom::toggle_class(&dom::body(), "dark-theme", dark);
        translate_page(&initial.settings.language);
        dom::document().set_title(&t("updates.windowTitle"));
    }
    listen();
    INFO.set(call("updates:status", json!([])).await.ok());
    DOWNLOAD.set(call("updates:download-state", json!([])).await.ok());
    render();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        let mb = 1024 * 1024;
        assert_eq!(megabytes(0), "0 MB");
        assert_eq!(megabytes(mb * 5 / 2), "2.5 MB");
        assert_eq!(megabytes(mb * 150), "150 MB");
    }

    #[test]
    fn notes() {
        let markdown = "<!-- a <!-- b --> c -->\r\n## What's **new**\r\n\r\n- Fix `x` by @me in https://github.com/a/b/pull/1\n\
            * See [the guide](https://example.com)\n\n\n\nEnd [1]\n**Full Changelog**: https://github.com/a\n<!-- open";
        let expected = "c -->\nWhat's new\n• Fix x\n• See the guide\n\nEnd [1]";
        assert_eq!(plain_notes(markdown), expected);
        assert_eq!(plain_notes("a ** b ** `` [] ()"), "a  b  `` [] ()");
    }
}
