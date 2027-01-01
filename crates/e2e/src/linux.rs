//! What the Linux tests share: a home directory of their own, and commands.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

use crate::common::{Checked, sleep};

pub struct Session {
    pub home: PathBuf,
    /// Variables of the programs started by the test (`None`: removed)
    variables: BTreeMap<String, Option<String>>,
}

impl Session {
    pub fn new() -> Self {
        let home = std::env::temp_dir().join(format!("cf2-e2e-{}", std::process::id()));
        fs::create_dir_all(&home).expect("home directory");
        let mut session = Session {
            home: home.canonicalize().unwrap(),
            variables: BTreeMap::new(),
        };
        for (name, directory) in [
            ("XDG_CONFIG_HOME", "config"),
            ("XDG_DATA_HOME", "data"),
            ("XDG_CACHE_HOME", "cache"),
        ] {
            let directory = session.home.join(directory);
            session.set(name, directory.to_str().unwrap());
        }
        session
    }

    pub fn set(&mut self, name: &str, value: &str) {
        self.variables.insert(name.into(), Some(value.into()));
    }

    pub fn unset(&mut self, name: &str) {
        self.variables.insert(name.into(), None);
    }

    pub fn command(&self, program: impl AsRef<std::ffi::OsStr>, args: &[&str]) -> Command {
        let mut command = Command::new(program);
        command.args(args).stdin(Stdio::null());
        for (name, value) in &self.variables {
            match value {
                Some(value) => command.env(name, value),
                None => command.env_remove(name),
            };
        }
        command
    }

    /// Starts a program without waiting for its end.
    pub fn start(&self, program: impl AsRef<std::ffi::OsStr>, args: &[&str]) -> Checked {
        self.command(program, args).spawn()?;
        Ok(())
    }

    /// Runs a program and returns what it writes.
    pub fn run(&self, program: &str, args: &[&str]) -> Checked<String> {
        let output = self.command(program, args).output()?;
        if !output.status.success() {
            let error = String::from_utf8_lossy(&output.stderr);
            return Err(format!("{program} {args:?}: {error}").into());
        }
        Ok(String::from_utf8(output.stdout)?)
    }

    /// Copies with a program that stays in the background to give the text.
    pub fn copy_with(&self, program: &str, args: &[&str], text: &str) -> Checked {
        let mut copy = self
            .command(program, args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        copy.stdin.take().unwrap().write_all(text.as_bytes())?;
        copy.wait()?;
        Ok(())
    }

    pub fn config_file(&self) -> PathBuf {
        self.home.join("config/com.clipboardfilter.v2/config.json")
    }

    /// The configuration saved by the app.
    pub fn config(&self) -> Checked<Value> {
        Ok(serde_json::from_slice(&fs::read(self.config_file())?)?)
    }

    pub fn is_automatic(&self) -> Checked<bool> {
        Ok(self.config()?["settings"]["autoFilter"] == true)
    }

    /// The window that receives the paste, which writes its text in a file.
    pub fn open_paste_target(&self) -> Checked<PathBuf> {
        let file = self.home.join("pasted.txt");
        let args = [crate::paste_target::ARGUMENT, file.to_str().unwrap()];
        self.start(std::env::current_exe()?, &args)?;
        Ok(file)
    }

    /// The programs started by this test: number, and command line.
    pub fn processes(&self) -> Vec<(u32, Vec<String>)> {
        let home = self.home.to_str().unwrap().as_bytes();
        let read = |pid: u32| {
            let directory = Path::new("/proc").join(pid.to_string());
            // Not readable: ended, or not ours
            let environment = fs::read(directory.join("environ")).ok()?;
            if !environment.windows(home.len()).any(|w| w == home) {
                return None;
            }
            let command = fs::read(directory.join("cmdline")).ok()?;
            let command = String::from_utf8_lossy(&command);
            Some((pid, command.split('\0').map(str::to_owned).collect()))
        };
        let entries = fs::read_dir("/proc").expect("/proc").flatten();
        let pids = entries.filter_map(|e| e.file_name().to_str()?.parse().ok());
        pids.filter_map(read).collect()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        for (pid, _) in self.processes() {
            let _ = Command::new("kill").arg(pid.to_string()).status();
        }
        sleep(500);
        let _ = fs::remove_dir_all(&self.home);
    }
}
