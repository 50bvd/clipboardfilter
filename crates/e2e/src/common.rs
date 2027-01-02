//! Shared by the tests.

use std::fmt::Display;
use std::thread;
use std::time::{Duration, Instant};

/// Why a test failed.
pub type Failure = Box<dyn std::error::Error>;
pub type Checked<T = ()> = Result<T, Failure>;

pub fn sleep(milliseconds: u64) {
    thread::sleep(Duration::from_millis(milliseconds));
}

/// Waits for something, for a while.
pub fn until<T>(what: &str, mut check: impl FnMut() -> Checked<Option<T>>) -> Checked<T> {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        let last = match check() {
            Ok(Some(value)) => return Ok(value),
            Ok(None) => String::new(),
            Err(error) => error.to_string(),
        };
        if Instant::now() > end {
            let last: String = last.chars().take(500).collect();
            return Err(format!("timed out: {what} ({last})").into());
        }
        sleep(100);
    }
}

pub fn wait_for(what: &str, mut check: impl FnMut() -> Checked<bool>) -> Checked {
    until(what, || Ok(check()?.then_some(())))
}

pub fn ensure(condition: bool, otherwise: impl Display) -> Checked {
    if condition {
        Ok(())
    } else {
        Err(otherwise.to_string().into())
    }
}

#[cfg(target_os = "linux")]
pub fn same<T: PartialEq + std::fmt::Debug>(actual: T, expected: T) -> Checked {
    let message = format!("{actual:?} instead of {expected:?}");
    ensure(actual == expected, message)
}

/// Runs a step and tells its result.
pub fn step(name: &str, action: impl FnOnce() -> Checked) -> Checked {
    let result = action();
    match &result {
        Ok(()) => println!("ok   {name}"),
        Err(error) => println!("FAIL {name}\n     {error}"),
    }
    result
}
