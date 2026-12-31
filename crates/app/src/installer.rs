//! Downloads and installs an update.
//!
//! The file matching how the app was installed is checked against the
//! SHA256SUMS.txt of the same release, then:
//! - Windows: the installer runs and restarts the app;
//! - AppImage: the file is replaced in place;
//! - .deb, .rpm: installed by the package manager through pkexec;
//! - macOS: the application is replaced by the one of the .dmg.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::app::lock;
use crate::updates::{self, Asset, UpdateInfo};

const CHECKSUMS: &str = "SHA256SUMS.txt";
const MAX_SIZE: u64 = 1024 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)] // Each system only builds its own
pub enum Kind {
    Nsis,
    Dmg,
    AppImage,
    Deb,
    Rpm,
}

/// Name of the file of a release (given by the release workflow).
fn file_name(kind: Kind, version: &str) -> String {
    let suffix = match kind {
        Kind::Nsis => "x64-setup.exe",
        Kind::Dmg => "universal.dmg",
        Kind::AppImage => "amd64.AppImage",
        Kind::Deb => "amd64.deb",
        Kind::Rpm => "x86_64.rpm",
    };
    format!("ClipboardFilter2_{version}_{suffix}")
}

/// Error codes translated by the interface (`updates.errors.*`).
type Code = &'static str;

/// How the new version starts once installed.
#[derive(Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum Restart {
    ByInstaller,
    Program(PathBuf),
    /// A macOS application
    Bundle(PathBuf),
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    /// `idle`, `downloading`, `verifying`, `ready`, `installing` or `error`
    pub phase: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub received: u64,
    pub total: u64,
    pub bytes_per_second: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Code>,
    /// Whether this copy of the app can install the update itself
    pub supported: bool,
}

/// A directory deleted with this value.
struct Temporary(PathBuf);

impl Temporary {
    fn new() -> io::Result<Self> {
        let name = format!("clipboardfilter2-update-{}", uuid::Uuid::new_v4());
        let path = std::env::temp_dir().join(name);
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&path)?;
        Ok(Temporary(path))
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Ready {
    kind: Kind,
    file: PathBuf,
    directory: Temporary,
}

type OnProgress = Box<dyn Fn(&Progress) + Send + Sync>;

pub struct Installer {
    kind: Option<Kind>,
    progress: Mutex<Progress>,
    ready: Mutex<Option<Ready>>,
    cancelled: AtomicBool,
    on_progress: OnProgress,
}

impl Installer {
    pub fn new(on_progress: OnProgress) -> Self {
        Installer {
            kind: system::kind(),
            progress: Mutex::new(Progress {
                phase: "idle",
                ..Progress::default()
            }),
            ready: Mutex::default(),
            cancelled: AtomicBool::default(),
            on_progress,
        }
    }

    pub fn progress(&self) -> Progress {
        lock(&self.progress).clone()
    }

    fn set(&self, change: impl FnOnce(&mut Progress)) {
        let progress = {
            let mut progress = lock(&self.progress);
            change(&mut progress);
            progress.clone()
        };
        (self.on_progress)(&progress);
    }

    /// The installer and the checksums of a version, for this copy of the app.
    fn files<'a>(&self, info: &'a UpdateInfo) -> Option<(Kind, &'a Asset, &'a Asset)> {
        let kind = self.kind?;
        let name = file_name(kind, info.latest.as_ref()?);
        let find = |name: &str| info.assets.iter().find(|a| a.name == name);
        Some((kind, find(&name)?, find(CHECKSUMS)?))
    }

    /// Call when another version is found.
    pub fn found(&self, info: &UpdateInfo) {
        let supported = self.files(info).is_some();
        self.set(|p| {
            let busy = ["downloading", "verifying", "installing"].contains(&p.phase);
            if p.version != info.latest && !busy {
                *p = Progress {
                    phase: "idle",
                    ..Progress::default()
                };
            }
            p.supported = supported;
        });
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn download(&self, info: &UpdateInfo) {
        let mut starts = false;
        self.set(|p| {
            let done = p.phase == "ready" && p.version == info.latest;
            starts = !done && !["downloading", "verifying", "installing"].contains(&p.phase);
            if starts {
                *p = Progress {
                    phase: "downloading",
                    version: info.latest.clone(),
                    supported: p.supported,
                    ..Progress::default()
                };
            }
        });
        if !starts {
            return;
        }
        *lock(&self.ready) = None;
        self.cancelled.store(false, Ordering::Relaxed);
        match self.try_download(info) {
            Ok(ready) => {
                *lock(&self.ready) = Some(ready);
                self.set(|p| p.phase = "ready");
            }
            Err(_) if self.cancelled.load(Ordering::Relaxed) => self.set(|p| {
                *p = Progress {
                    phase: "idle",
                    supported: p.supported,
                    ..Progress::default()
                };
            }),
            Err(code) => self.fail(code),
        }
    }

    fn fail(&self, code: Code) {
        self.set(|p| {
            p.phase = "error";
            p.error = Some(code);
        });
    }

    fn try_download(&self, info: &UpdateInfo) -> Result<Ready, Code> {
        let failed = |error: io::Error| {
            eprintln!("[Update] Download: {error}");
            "downloadFailed"
        };
        let (kind, asset, checksums) = self.files(info).ok_or("unsupported")?;
        let mut sums = String::new();
        updates::open(&checksums.url)
            .and_then(|r| r.take(1024 * 1024).read_to_string(&mut sums))
            .map_err(failed)?;
        let expected = parse_checksums(&sums)
            .remove(&asset.name)
            .ok_or("checksumMissing")?;

        let directory = Temporary::new().map_err(failed)?;
        let file = directory.0.join(&asset.name);
        let actual = self.save(asset, &file).map_err(failed)?;
        self.set(|p| p.phase = "verifying");
        if actual != expected {
            return Err("checksumMismatch");
        }
        Ok(Ready {
            kind,
            file,
            directory,
        })
    }

    /// Writes the file and returns its SHA-256.
    fn save(&self, asset: &Asset, path: &Path) -> io::Result<String> {
        if asset.size > MAX_SIZE {
            return Err(io::Error::other("the file is too large"));
        }
        let mut source = updates::open(&asset.url)?;
        let mut file = File::create_new(path)?;
        let mut hash = Sha256::new();
        let mut buffer = vec![0; 64 * 1024];
        let started = Instant::now();
        let mut reported = started;
        let mut received = 0;
        loop {
            if self.cancelled.load(Ordering::Relaxed) {
                return Err(io::Error::other("cancelled"));
            }
            let read = source.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            received += read as u64;
            if received > asset.size {
                return Err(io::Error::other("the file is larger than announced"));
            }
            hash.update(&buffer[..read]);
            file.write_all(&buffer[..read])?;
            if reported.elapsed() > Duration::from_millis(150) {
                reported = Instant::now();
                let speed = received as f64 / started.elapsed().as_secs_f64();
                self.set(|p| {
                    (p.received, p.total) = (received, asset.size);
                    p.bytes_per_second = speed as u64;
                });
            }
        }
        file.sync_all()?;
        if received != asset.size {
            return Err(io::Error::other("the download is incomplete"));
        }
        self.set(|p| (p.received, p.total, p.bytes_per_second) = (received, received, 0));
        Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
    }

    /// Installs the downloaded update. The app must then restart as told.
    pub fn install(&self) -> Option<Restart> {
        let ready = lock(&self.ready).take()?;
        self.set(|p| p.phase = "installing");
        match system::install(ready.kind, &ready.file) {
            Ok(restart) => {
                if restart == Restart::ByInstaller {
                    // The installer still runs from there
                    std::mem::forget(ready.directory);
                }
                Some(restart)
            }
            Err(code) => {
                self.fail(code);
                None
            }
        }
    }
}

/// Parses the output of `sha256sum`: file name to hash.
fn parse_checksums(text: &str) -> HashMap<String, String> {
    text.lines()
        .filter_map(|line| line.trim().split_once(char::is_whitespace))
        .filter(|(hash, _)| hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(|(hash, name)| {
            let name = name.trim().trim_start_matches('*');
            (name.to_owned(), hash.to_ascii_lowercase())
        })
        .collect()
}

#[cfg(target_os = "linux")]
mod system {
    use std::fs;
    use std::io;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use super::{Code, Kind, Restart};
    use crate::platform::{LAUNCH_COMMAND, app_image, find_command, run};

    pub fn kind() -> Option<Kind> {
        if app_image().is_some() {
            return Some(Kind::AppImage);
        }
        let owns = |name, option| {
            let args = [option, LAUNCH_COMMAND.as_str()];
            run(name, &args, None, Duration::from_secs(5)).is_some_and(|o| o.ok)
        };
        if owns("dpkg", "-S") {
            Some(Kind::Deb)
        } else if owns("rpm", "-qf") {
            Some(Kind::Rpm)
        } else {
            None
        }
    }

    pub fn install(kind: Kind, file: &Path) -> Result<Restart, Code> {
        let program = PathBuf::from(LAUNCH_COMMAND.as_str());
        if kind == Kind::AppImage {
            replace(file, &program).map_err(|error| {
                eprintln!("[Update] {error}");
                match error.kind() {
                    io::ErrorKind::PermissionDenied => "noPermission",
                    _ => "installFailed",
                }
            })?;
        } else {
            install_package(kind, file)?;
        }
        Ok(Restart::Program(program))
    }

    /// Copies next to the target first: the replacement is atomic.
    fn replace(file: &Path, target: &Path) -> io::Result<()> {
        let staging = target.with_extension("update");
        let result = fs::copy(file, &staging)
            .and_then(|_| fs::set_permissions(&staging, fs::Permissions::from_mode(0o755)))
            .and_then(|()| fs::rename(&staging, target));
        if result.is_err() {
            let _ = fs::remove_file(&staging);
        }
        result
    }

    /// The package manager runs as root, after the system asked the password.
    fn install_package(kind: Kind, file: &Path) -> Result<(), Code> {
        const DEB: &[(&str, &[&str])] = &[("apt-get", &["install", "-y"]), ("dpkg", &["-i"])];
        const RPM: &[(&str, &[&str])] = &[
            ("dnf", &["install", "-y"]),
            (
                "zypper",
                &["--non-interactive", "install", "--allow-unsigned-rpm"],
            ),
            ("rpm", &["-U"]),
        ];
        let managers = if kind == Kind::Deb { DEB } else { RPM };
        let manager = managers
            .iter()
            .find_map(|(name, options)| Some((find_command(name)?, options)));
        let (Some((program, options)), Some(_)) = (manager, find_command("pkexec")) else {
            return Err("noPkexec");
        };
        let (program, file) = (program.to_string_lossy(), file.to_string_lossy());
        let mut args = vec![program.as_ref()];
        args.extend(*options);
        args.push(file.as_ref());
        let output = run("pkexec", &args, None, Duration::from_secs(15 * 60));
        let output = output.ok_or("installFailed")?;
        match output.code {
            Some(0) => Ok(()),
            // Refused or closed the password prompt
            Some(126 | 127) => Err("installCancelled"),
            _ => {
                eprintln!("[Update] {}", output.stderr);
                Err("installFailed")
            }
        }
    }
}

#[cfg(windows)]
mod system {
    use std::path::Path;
    use std::process::Command;

    use super::{Code, Kind, Restart};
    use crate::platform::LAUNCH_COMMAND;

    /// Only the installed app has an uninstaller next to it.
    pub fn kind() -> Option<Kind> {
        let uninstaller = Path::new(LAUNCH_COMMAND.as_str()).with_file_name("uninstall.exe");
        uninstaller.is_file().then_some(Kind::Nsis)
    }

    pub fn install(_: Kind, file: &Path) -> Result<Restart, Code> {
        // Only shows its progress, updates in place, then restarts the app
        let started = Command::new(file).args(["/P", "/R", "/UPDATE"]).spawn();
        started.map_err(|error| {
            eprintln!("[Update] {error}");
            "installFailed"
        })?;
        Ok(Restart::ByInstaller)
    }
}

#[cfg(target_os = "macos")]
mod system {
    use std::fs;
    use std::io;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use super::{Code, Kind, Restart, Temporary};
    use crate::platform::LAUNCH_COMMAND;

    /// `ClipboardFilter 2.app`, when the app runs from there.
    fn bundle() -> Option<PathBuf> {
        let bundle = Path::new(LAUNCH_COMMAND.as_str()).ancestors().nth(3)?;
        let is_bundle = bundle.extension().is_some_and(|e| e == "app");
        // Not from the .dmg, nor from the read-only copy macOS may run
        let is_installed = !bundle.starts_with("/Volumes")
            && !bundle
                .components()
                .any(|c| c.as_os_str() == "AppTranslocation");
        (is_bundle && is_installed).then(|| bundle.to_owned())
    }

    pub fn kind() -> Option<Kind> {
        bundle().map(|_| Kind::Dmg)
    }

    pub fn install(_: Kind, file: &Path) -> Result<Restart, Code> {
        let bundle = bundle().ok_or("unsupported")?;
        replace(file, &bundle).map_err(|error| {
            eprintln!("[Update] {error}");
            match error.kind() {
                io::ErrorKind::PermissionDenied => "noPermission",
                _ => "installFailed",
            }
        })?;
        Ok(Restart::Bundle(bundle))
    }

    fn run(program: &str, args: &[&Path]) -> io::Result<()> {
        let output = Command::new(program).args(args).output()?;
        if output.status.success() {
            return Ok(());
        }
        let error = String::from_utf8_lossy(&output.stderr).into_owned();
        if error.contains("ermission denied") {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Err(io::Error::other(error))
    }

    fn replace(file: &Path, bundle: &Path) -> io::Result<()> {
        let mount = Temporary::new()?;
        let staging = bundle.with_extension("app.update");
        let _ = fs::remove_dir_all(&staging);
        let options = ["attach", "-nobrowse", "-readonly", "-noautoopen"].map(Path::new);
        let mut attach = options.to_vec();
        attach.extend([Path::new("-mountpoint"), &mount.0, file]);
        run("/usr/bin/hdiutil", &attach)?;
        let copied = fs::read_dir(&mount.0).and_then(|entries| {
            let app = entries
                .filter_map(|e| Some(e.ok()?.path()))
                .find(|p| p.extension().is_some_and(|e| e == "app"))
                .ok_or_else(|| io::Error::other("no application in the image"))?;
            run("/usr/bin/ditto", &[&app, &staging])
        });
        let detach = [Path::new("detach"), &mount.0, Path::new("-force")];
        let _ = run("/usr/bin/hdiutil", &detach);
        // The application of a running app can be renamed
        let old = bundle.with_extension("app.old");
        let swapped = copied.and_then(|()| {
            let _ = fs::remove_dir_all(&old);
            fs::rename(bundle, &old)?;
            fs::rename(&staging, bundle).inspect_err(|_| {
                let _ = fs::rename(&old, bundle);
            })
        });
        let _ = fs::remove_dir_all(&staging);
        swapped?;
        let _ = fs::remove_dir_all(&old);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksums() {
        let hash = "AB".repeat(32);
        let text = format!("{hash}  a.deb\n{hash} *b c.exe\r\nabc  short\nnonsense\n");
        let sums = parse_checksums(&text);
        assert_eq!(sums.len(), 2);
        assert_eq!(sums["a.deb"], hash.to_lowercase());
        assert_eq!(sums["b c.exe"], hash.to_lowercase());
    }

    #[test]
    fn names() {
        let name = file_name(Kind::Nsis, "2.0.0-beta.1");
        assert_eq!(name, "ClipboardFilter2_2.0.0-beta.1_x64-setup.exe");
    }
}
