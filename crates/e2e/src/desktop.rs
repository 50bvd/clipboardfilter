//! Windows and macOS: the app starts, and filters the real clipboard on
//! command and in automatic mode.

use std::io::{BufRead as _, BufReader, Write as _};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;

use crate::common::{Checked, ensure, sleep, step, wait_for};

fn output(command: &mut Command) -> Checked<String> {
    let output = command.stderr(Stdio::inherit()).output()?;
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn powershell(command: &str) -> Command {
    let mut powershell = Command::new("powershell");
    powershell.args(["-NoProfile", "-Command", command]);
    powershell
}

fn copy(text: &str) -> Checked {
    if cfg!(windows) {
        output(&mut powershell(&format!("Set-Clipboard -Value '{text}'")))?;
        return Ok(());
    }
    let mut copy = Command::new("pbcopy").stdin(Stdio::piped()).spawn()?;
    copy.stdin.take().unwrap().write_all(text.as_bytes())?;
    copy.wait()?;
    Ok(())
}

fn read() -> Checked<String> {
    if cfg!(windows) {
        output(&mut powershell("Get-Clipboard"))
    } else {
        output(&mut Command::new("pbpaste"))
    }
}

fn expect(expected: &str) -> Checked {
    wait_for(expected, || {
        let text = read()?;
        ensure(text == expected, format!("{text:?}")).map(|()| true)
    })
}

/// Picture of the screen, to look at the window.
fn take_screenshot(file: &Path) -> Checked {
    let file = file.display();
    if cfg!(windows) {
        let script = format!(
            "Add-Type -AssemblyName System.Windows.Forms, System.Drawing; \
             $size = [Windows.Forms.Screen]::PrimaryScreen.Bounds.Size; \
             $image = New-Object Drawing.Bitmap $size.Width, $size.Height; \
             [Drawing.Graphics]::FromImage($image).CopyFromScreen(0, 0, 0, 0, $size); \
             $image.Save('{file}')"
        );
        output(&mut powershell(&script))?;
    } else {
        output(Command::new("screencapture").args(["-x", &file.to_string()]))?;
    }
    Ok(())
}

fn steps(app: &Path, running: &mut Child, shots: Option<&Path>) -> Checked {
    // What the app writes, shown as well
    let (sender, lines) = mpsc::channel();
    let written = BufReader::new(running.stdout.take().unwrap());
    thread::spawn(move || {
        for line in written.lines().map_while(Result::ok) {
            println!("     {line}");
            let _ = sender.send(line);
        }
    });
    let start = |argument| Command::new(app).arg(argument).spawn();
    let mut check = |when: &str| match running.try_wait()? {
        Some(status) => Err(format!("the app ended {when} ({status})").into()),
        None => Checked::Ok(()),
    };
    step("keeps running", || {
        sleep(6000);
        check("when it started")
    })?;
    step("filters on command", || {
        copy("mail one@example.com")?;
        start("--filter-clipboard")?;
        expect("mail ***@***.***")
    })?;
    step("filters automatically", || {
        sleep(1000);
        start("--toggle-auto")?;
        sleep(2000);
        copy("auto two@example.com")?;
        expect("auto ***@***.***")
    })?;
    step("opens its window", || {
        start("--show")?;
        wait_for("interface", || {
            Ok(lines.try_iter().any(|l| l.contains("Interface ready")))
        })?;
        sleep(3000);
        if let Some(shots) = shots {
            take_screenshot(&shots.join("window.png"))?;
        }
        check("when its window opened")
    })
}

pub fn run(app: &Path, shots: Option<&Path>) -> bool {
    let mut running = Command::new(app)
        .arg("--hidden")
        .stdout(Stdio::piped())
        .spawn()
        .expect("the app starts");
    let passed = steps(app, &mut running, shots).is_ok();
    let _ = running.kill();
    passed
}
