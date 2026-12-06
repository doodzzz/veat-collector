//! Machine-readable progress (`--events`, one JSON object per line on stdout) and cooperative
//! cancellation (SIGTERM/SIGINT): open requests finish, every vCenter session is logged out.

use std::io::Write;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::watch;

static ON: AtomicBool = AtomicBool::new(false);

pub fn enable() {
    ON.store(true, Ordering::Relaxed);
}

pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

pub fn emit(v: serde_json::Value) {
    if !on() {
        return;
    }
    let mut out = std::io::stdout().lock();
    let _ = serde_json::to_writer(&mut out, &v);
    let _ = out.write_all(b"\n");
    let _ = out.flush();
}

/// A progress step of one vCenter.
pub fn phase(vc: &str, phase: &str) {
    emit(serde_json::json!({"ev": "phase", "vc": vc, "phase": phase}));
}

pub fn progress(vc: &str, phase: &str, done: usize, total: usize) {
    emit(serde_json::json!({"ev": "progress", "vc": vc, "phase": phase, "done": done, "total": total}));
}

fn channel() -> &'static (watch::Sender<bool>, watch::Receiver<bool>) {
    static C: OnceLock<(watch::Sender<bool>, watch::Receiver<bool>)> = OnceLock::new();
    C.get_or_init(|| watch::channel(false))
}

pub fn cancel() {
    let _ = channel().0.send(true);
}

pub fn cancelled() -> bool {
    *channel().1.borrow()
}

/// Resolves when a cancellation was requested.
pub async fn wait_cancel() {
    let mut rx = channel().1.clone();
    let _ = rx.wait_for(|v| *v).await;
}

/// Error marker for work stopped by a cancellation.
#[derive(Debug)]
pub struct Cancelled;

impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("collection cancelled")
    }
}

impl std::error::Error for Cancelled {}

/// Runs `f` unless a cancellation arrives first.
pub async fn or_cancel<T>(f: impl std::future::Future<Output = anyhow::Result<T>>) -> anyhow::Result<T> {
    if cancelled() {
        return Err(Cancelled.into());
    }
    // biased: work that has just finished wins over a cancellation that arrives at the same moment
    tokio::select! {
        biased;
        r = f => r,
        _ = wait_cancel() => Err(Cancelled.into()),
    }
}

pub fn is_cancel(e: &anyhow::Error) -> bool {
    e.chain().any(|c| c.downcast_ref::<Cancelled>().is_some())
}

static STOP_NOTE: OnceLock<&'static str> = OnceLock::new();

/// What the first stop signal prints (the default speaks of vCenter sessions).
pub fn set_stop_note(s: &'static str) {
    let _ = STOP_NOTE.set(s);
}

/// SIGTERM / SIGINT: first one cancels gracefully, a second one exits at once.
pub fn install_signal_handlers() {
    #[cfg(unix)]
    tokio::spawn(async {
        use tokio::signal::unix::{signal, SignalKind};
        let (Ok(mut term), Ok(mut int)) = (signal(SignalKind::terminate()), signal(SignalKind::interrupt())) else { return };
        loop {
            tokio::select! {
                _ = term.recv() => {}
                _ = int.recv() => {}
            }
            if cancelled() {
                eprintln!("second stop signal: exiting now (vCenter sessions still open will time out on their own)");
                std::process::exit(130);
            }
            eprintln!("{}", STOP_NOTE.get().copied().unwrap_or("stopping: finishing open requests and logging out of every vCenter (send the signal again to exit at once)"));
            emit(serde_json::json!({"ev": "cancelling"}));
            cancel();
        }
    });
}
