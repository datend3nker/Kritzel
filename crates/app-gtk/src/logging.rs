//! Writes Kritzel's log to a file, so problems can be reported after the
//! fact.
//!
//! Every message goes to the terminal as usual and, in addition, to
//! `$XDG_STATE_HOME/kritzel/kritzel.log` (usually
//! `~/.local/state/kritzel/kritzel.log`). On start, the log of the previous
//! session is kept as `kritzel.log.old`: after a crash, that is the one that
//! explains what happened. Both end up in the debug report, see `report.rs`.
//!
//! Debug messages of Kritzel itself, like every pen event, are only written
//! when detailed logging is switched on, otherwise the file would grow with
//! every stroke.

use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use adw::gtk::glib;

/// The log domain of all messages written by Kritzel.
pub const DOMAIN: &str = "kritzel";

static LOG_FILE: OnceLock<Mutex<File>> = OnceLock::new();
static DETAILED: AtomicBool = AtomicBool::new(false);

/// Directory holding the current and the previous log file.
pub fn log_dir() -> PathBuf {
    // `glib::user_state_dir` would need GLib 2.72 bindings; the rule from
    // the XDG Base Directory specification is short enough to apply here.
    let state_dir = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| glib::home_dir().join(".local/state"));
    state_dir.join("kritzel")
}

pub fn current_log_path() -> PathBuf {
    log_dir().join("kritzel.log")
}

pub fn previous_log_path() -> PathBuf {
    log_dir().join("kritzel.log.old")
}

/// Starts writing the log file and logs Rust panics into it. Call once, at
/// the start of `main`.
///
/// If the file cannot be created, Kritzel still runs and logs to the
/// terminal only.
pub fn init() {
    DETAILED.store(
        std::env::var("G_MESSAGES_DEBUG").is_ok_and(|domains| {
            domains == "all" || domains.split([' ', ',']).any(|d| d == DOMAIN)
        }),
        Ordering::Relaxed,
    );

    match open_log_file() {
        Ok(file) => {
            let _ = LOG_FILE.set(Mutex::new(file));
        }
        Err(error) => eprintln!("Kritzel: could not create log file: {error}"),
    }

    glib::log_set_writer_func(write_message);
    log_panics();
}

/// Switches detailed logging (Kritzel's debug messages) on or off.
pub fn set_detailed(enabled: bool) {
    DETAILED.store(enabled, Ordering::Relaxed);
    glib::g_info!(
        DOMAIN,
        "Detailed logging {}",
        if enabled { "on" } else { "off" }
    );
}

pub fn is_detailed() -> bool {
    DETAILED.load(Ordering::Relaxed)
}

fn open_log_file() -> std::io::Result<File> {
    fs::create_dir_all(log_dir())?;
    // Missing on first start, so a failed rename is fine.
    let _ = fs::rename(current_log_path(), previous_log_path());
    File::create(current_log_path())
}

fn write_message(level: glib::LogLevel, fields: &[glib::LogField<'_>]) -> glib::LogWriterOutput {
    let field = |key: &str| {
        fields
            .iter()
            .find(|field| field.key() == key)
            .and_then(|field| field.value_str())
    };
    let domain = field("GLIB_DOMAIN").unwrap_or("");
    let message = field("MESSAGE").unwrap_or("");

    // GTK and GLib send many info and debug messages (Vulkan setup, for
    // example) that only interest their own developers. From them, only
    // messages, warnings and errors are kept.
    let keep = match level {
        glib::LogLevel::Debug => domain == DOMAIN && is_detailed(),
        glib::LogLevel::Info => domain == DOMAIN,
        _ => true,
    };
    if keep && let Some(file) = LOG_FILE.get() {
        let line = format!(
            "{} {} {domain}: {message}\n",
            timestamp(),
            level_name(level)
        );
        // A log line that cannot be written is not worth crashing for.
        let _ = file.lock().map(|mut file| file.write_all(line.as_bytes()));
    }

    // The default writer prints to the terminal and respects
    // `G_MESSAGES_DEBUG`, as without this function.
    glib::log_writer_default(level, fields)
}

fn timestamp() -> String {
    glib::DateTime::now_local()
        .and_then(|now| now.format("%F %T.%f"))
        .map(|text| text.to_string())
        .unwrap_or_default()
}

fn level_name(level: glib::LogLevel) -> &'static str {
    match level {
        glib::LogLevel::Error => "ERROR",
        glib::LogLevel::Critical => "CRITICAL",
        glib::LogLevel::Warning => "WARNING",
        glib::LogLevel::Message => "MESSAGE",
        glib::LogLevel::Info => "INFO",
        glib::LogLevel::Debug => "DEBUG",
    }
}

/// Writes panics to the log file before the default handler prints them.
/// Without this, a crash would leave no trace in the log.
fn log_panics() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let backtrace = std::backtrace::Backtrace::force_capture();
        if let Some(file) = LOG_FILE.get()
            && let Ok(mut file) = file.lock()
        {
            let _ = writeln!(file, "{} PANIC {DOMAIN}: {info}\n{backtrace}", timestamp());
        }
        default_hook(info);
    }));
}
