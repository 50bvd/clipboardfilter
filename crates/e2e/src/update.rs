//! In-app updates on Linux, with a fake GitHub: the app finds a newer version,
//! downloads it, refuses a wrong file, installs the right one (AppImage: the
//! file is replaced) and restarts. Everything is done in the update window.
//! The app must be built with `--features test-server`.

use std::fs;
use std::io::{BufRead as _, BufReader, Write as _};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;

use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use crate::common::{Checked, ensure, same, sleep, step, until, wait_for};
use crate::driver::Driver;
use crate::linux::Session;

const NAME: &str = "ClipboardFilter2_9.0.0_amd64.AppImage";
const RELEASES: &str = "https://github.com/50bvd/clipboardfilter/releases";

fn sha256(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// What the fake GitHub gives.
struct Release {
    file: Vec<u8>,
    checksum: Mutex<String>,
}

impl Release {
    fn answer(&self, path: &str) -> Option<Vec<u8>> {
        if path.starts_with("/repos/") {
            let asset = |name: &str, size: usize| {
                let url = format!("{RELEASES}/download/v9.0.0/{name}");
                json!({ "name": name, "size": size, "browser_download_url": url })
            };
            let assets = [asset(NAME, self.file.len()), asset("SHA256SUMS.txt", 100)];
            let release = json!({
                "tag_name": "v9.0.0", "html_url": format!("{RELEASES}/tag/v9.0.0"),
                "body": "### Added\n\n- Some **news** <b>", "assets": assets
            });
            Some(json!([release]).to_string().into_bytes())
        } else if path.ends_with("SHA256SUMS.txt") {
            let checksum = self.checksum.lock().unwrap();
            Some(format!("{checksum}  {NAME}\n").into_bytes())
        } else {
            path.ends_with(NAME).then(|| self.file.clone())
        }
    }

    fn serve(&self, mut stream: TcpStream) -> Checked {
        let mut lines = BufReader::new(stream.try_clone()?).lines();
        let request = lines.next().ok_or("no request")??;
        for line in lines {
            if line?.is_empty() {
                break;
            }
        }
        let path = request.split(' ').nth(1).unwrap_or_default();
        let (status, body) = match self.answer(path) {
            Some(body) => ("200 OK", body),
            None => ("404 Not Found", Vec::new()),
        };
        let length = body.len();
        let head =
            format!("HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n");
        stream.write_all(head.as_bytes())?;
        stream.write_all(&body)?;
        Ok(())
    }
}

struct Test {
    session: Session,
    /// The "AppImage" being used
    app: PathBuf,
    original: Vec<u8>,
    release: Arc<Release>,
}

impl Test {
    fn running(&self) -> Vec<u32> {
        let app = self.app.to_str().unwrap();
        let processes = self.session.processes().into_iter();
        let apps = processes
            .filter(|(_, c)| c[0] == app && c.get(1).is_none_or(|a| a != "--filter-worker"));
        apps.map(|(pid, _)| pid).collect()
    }

    fn open_update_window(&self) -> Checked<Driver> {
        let mut driver = Driver::start(&self.session, &self.app, &["--show"])?;
        driver.wait_for(".filter-card")?;
        driver.click("[data-tab=settings]")?;
        driver.click("#check-updates-btn")?;
        driver.wait_for("#update-status.available")?;
        let main = driver.windows()?;
        driver.click("#download-update-btn")?;
        let window = until("update window", || {
            let windows = driver.windows()?;
            Ok(windows.into_iter().find(|w| !main.contains(w)))
        })?;
        driver.use_window(&window)?;
        until("version", || {
            Ok(driver
                .text("#update-title")?
                .contains("9.0.0")
                .then_some(()))
        })?;
        driver.wait_for_property("#update-notes", "textContent", "Added\n• Some news <b>")?;
        driver.wait_for_property("#download-btn", "hidden", "false")?;
        driver.wait_for_property("#install-btn", "hidden", "true")?;
        Ok(driver)
    }

    fn progress(&self, driver: &Driver) -> Checked<Value> {
        driver.invoke(
            "ipc",
            &json!({ "channel": "updates:download-state", "args": [] }),
        )
    }

    fn steps(&self) -> Checked {
        let mut driver = None;
        step("finds the new version", || {
            driver = Some(self.open_update_window()?);
            Ok(())
        })?;
        let driver = driver.as_ref().unwrap();

        step("refuses a file with a wrong checksum", || {
            driver.click("#download-btn")?;
            driver.wait_for("#update-message.error")?;
            same(&self.progress(driver)?["error"], &json!("checksumMismatch"))?;
            driver.wait_for_property("#install-btn", "hidden", "true")?;
            let install = json!({ "channel": "updates:install", "args": [] });
            same(driver.invoke("ipc", &install)?, json!(false))?;
            ensure(fs::read(&self.app)? == self.original, "the app was changed")
        })?;

        step("downloads and checks the file", || {
            *self.release.checksum.lock().unwrap() = sha256(&self.release.file);
            driver.click("#download-btn")?;
            driver.wait_for("#update-message.success")?;
            driver.wait_for("#progress-bar[aria-valuenow='100']")?;
            same(
                &self.progress(driver)?["received"],
                &json!(self.release.file.len()),
            )
        })?;

        step("replaces the file and restarts", || {
            let before = self.running();
            same(before.len(), 1)?;
            // The app may end before it answers
            let _ = driver.click_once("#install-btn");
            wait_for("new process", || {
                let running = self.running();
                Ok(!running.is_empty() && !running.contains(&before[0]))
            })?;
            ensure(
                fs::read(&self.app)? == self.release.file,
                "the file is not the new one",
            )?;
            sleep(3000);
            same(self.running().len(), 1)?;
            let mut left = fs::read_dir(std::env::temp_dir())?.flatten();
            let left = left.find(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("clipboardfilter2-update-")
            });
            ensure(left.is_none(), "the downloaded file is not deleted")
        })
    }
}

pub fn run(program: &Path) -> bool {
    let mut session = Session::new();
    // Two versions of an "AppImage": the same program, with something at the end
    let original = fs::read(program).expect("the app");
    let app = session.home.join("ClipboardFilter2.AppImage");
    fs::write(&app, &original).expect("copy of the app");
    fs::set_permissions(&app, fs::Permissions::from_mode(0o755)).expect("permissions");
    let release = Arc::new(Release {
        file: [&original[..], b"new version"].concat(),
        checksum: Mutex::new(sha256(b"something else")),
    });

    let server = TcpListener::bind("127.0.0.1:0").expect("server");
    let address = server.local_addr().unwrap();
    let github = Arc::clone(&release);
    thread::spawn(move || {
        for stream in server.incoming().flatten() {
            let github = Arc::clone(&github);
            thread::spawn(move || github.serve(stream).map_err(|e| eprintln!("[GitHub] {e}")));
        }
    });
    session.set("CF2_TEST_SERVER", &format!("http://{address}"));
    session.set("APPIMAGE", app.to_str().unwrap());
    session.set("TAURI_WEBVIEW_AUTOMATION", "true");
    let test = Test {
        session,
        app,
        original,
        release,
    };
    test.steps().is_ok()
}
