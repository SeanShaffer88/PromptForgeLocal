//! Clipboard access with a bounded wait.
//!
//! On Linux/Wayland a clipboard call can block for a long time when the
//! compositor or a selection owner misbehaves. All clipboard work here
//! runs on a worker thread with a timeout, so the UI thread never waits
//! indefinitely. Windows uses the direct call — its clipboard API does
//! not exhibit the Wayland hang, and behaviour there is unchanged.

use std::sync::mpsc;
use std::time::Duration;

// Used by the non-Windows path (and by tests on every platform); the
// Windows path calls arboard directly, so allow dead_code there.
#[cfg_attr(windows, allow(dead_code))]
pub const CLIPBOARD_TIMEOUT: Duration = Duration::from_secs(3);

/// Run `f` on a worker thread and wait at most `timeout` for its result.
/// Returns a clear error string on timeout or if the worker panics.
#[cfg_attr(windows, allow(dead_code))]
pub fn run_with_timeout<T, F>(timeout: Duration, f: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(timeout).map_err(|e| match e {
        mpsc::RecvTimeoutError::Timeout => {
            format!("timed out after {}s", timeout.as_secs().max(1))
        }
        mpsc::RecvTimeoutError::Disconnected => "clipboard worker stopped".to_string(),
    })
}

/// Copy text to the system clipboard, bounded by [`CLIPBOARD_TIMEOUT`]
/// on non-Windows platforms.
pub fn set_text(text: String) -> Result<(), String> {
    #[cfg(windows)]
    {
        let mut clip =
            arboard::Clipboard::new().map_err(|e| format!("Clipboard unavailable: {e}"))?;
        clip.set_text(text)
            .map_err(|e| format!("Clipboard failed: {e}"))
    }
    #[cfg(not(windows))]
    {
        match run_with_timeout(CLIPBOARD_TIMEOUT, move || {
            let mut clip =
                arboard::Clipboard::new().map_err(|e| format!("Clipboard unavailable: {e}"))?;
            clip.set_text(text)
                .map_err(|e| format!("Clipboard failed: {e}"))
        }) {
            Ok(result) => result,
            Err(why) => Err(format!(
                "Clipboard {why} — copy skipped, use Write INJECT_CONTEXT.md instead"
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeout_wrapper_returns_fast_results() {
        let out = run_with_timeout(Duration::from_millis(500), || 42);
        assert_eq!(out, Ok(42));
    }

    #[test]
    fn timeout_wrapper_bounds_slow_work() {
        let out = run_with_timeout(Duration::from_millis(50), || {
            std::thread::sleep(Duration::from_millis(600));
            42
        });
        assert!(out.is_err(), "slow work must time out, got {out:?}");
    }
}
