//! Per-vCenter debug log plus a shared console.

use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::Mutex;

pub struct Log {
    file: Option<Mutex<BufWriter<File>>>,
    tag: String,
    quiet: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Debug,
    Info,
    Warn,
    Error,
}

impl Level {
    fn label(self) -> &'static str {
        match self {
            Level::Debug => "DEBUG",
            Level::Info => "INFO ",
            Level::Warn => "WARN ",
            Level::Error => "ERROR",
        }
    }
}

pub fn now_stamp() -> String {
    crate::util::now_fixed().format("%Y-%m-%dT%H:%M:%S%:z").to_string()
}

impl Log {
    pub fn open(path: &Path, tag: &str, quiet: bool) -> std::io::Result<Log> {
        let f = OpenOptions::new().create(true).append(true).open(path)?;
        Ok(Log { file: Some(Mutex::new(BufWriter::new(f))), tag: tag.to_string(), quiet })
    }

    pub fn console_only(tag: &str, quiet: bool) -> Log {
        Log { file: None, tag: tag.to_string(), quiet }
    }

    pub fn write(&self, level: Level, msg: &str) {
        let line = format!("{} {} {}", now_stamp(), level.label(), msg);
        if let Some(f) = &self.file
            && let Ok(mut w) = f.lock() {
                let _ = writeln!(w, "{line}");
                if level >= Level::Info {
                    let _ = w.flush();
                }
            }
        if level >= Level::Info && crate::events::on() {
            crate::events::emit(serde_json::json!({"ev": "log", "vc": self.tag, "level": level.label().trim(), "msg": msg}));
        } else if !self.quiet && level >= Level::Info {
            let console = format!("[{}] {} {}", self.tag, level.label().trim(), msg);
            if level >= Level::Warn {
                eprintln!("{console}");
            } else {
                println!("{console}");
            }
        }
    }

    pub fn debug(&self, msg: impl AsRef<str>) {
        self.write(Level::Debug, msg.as_ref());
    }
    pub fn info(&self, msg: impl AsRef<str>) {
        self.write(Level::Info, msg.as_ref());
    }
    pub fn warn(&self, msg: impl AsRef<str>) {
        self.write(Level::Warn, msg.as_ref());
    }
    pub fn error(&self, msg: impl AsRef<str>) {
        self.write(Level::Error, msg.as_ref());
    }

    pub fn flush(&self) {
        if let Some(f) = &self.file
            && let Ok(mut w) = f.lock() {
                let _ = w.flush();
            }
    }
}

impl Drop for Log {
    fn drop(&mut self) {
        self.flush();
    }
}
