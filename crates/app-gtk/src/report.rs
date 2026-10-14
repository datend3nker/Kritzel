//! Collects the information developers need to understand a bug report:
//! versions, system, input devices and the recent log.
//!
//! The text is shown in the "Troubleshooting" section of the About dialog,
//! from where it can be copied or saved and attached to an issue. It never
//! contains note content; paths in the home directory are shortened to `~`
//! so the user name does not leak.

use std::fmt::Write;
use std::fs;
use std::path::Path;

use adw::gtk::{self, gdk, glib, prelude::*};

use crate::logging;

/// How many lines of each log file the report includes. The newest lines
/// matter most; older ones are in the file itself if needed.
const LOG_LINES: usize = 300;

/// Builds the debug report for the display `widget` is shown on.
pub fn debug_info(widget: &impl IsA<gtk::Widget>) -> String {
    let mut report = String::new();
    // Writing to a `String` cannot fail, so the results are ignored.
    let _ = write_versions(&mut report);
    let _ = write_system(&mut report, &widget.display());
    let _ = write_devices(&mut report, &widget.display());
    let _ = write_log(
        &mut report,
        "Log of this session",
        &logging::current_log_path(),
    );
    let _ = write_log(
        &mut report,
        "Log of the previous session",
        &logging::previous_log_path(),
    );
    hide_home_dir(&report)
}

fn write_versions(out: &mut String) -> std::fmt::Result {
    writeln!(out, "## Versions")?;
    writeln!(out, "Kritzel: {}", crate::VERSION)?;
    writeln!(
        out,
        "GTK: {}.{}.{}",
        gtk::major_version(),
        gtk::minor_version(),
        gtk::micro_version()
    )?;
    writeln!(
        out,
        "libadwaita: {}.{}.{}",
        adw::major_version(),
        adw::minor_version(),
        adw::micro_version()
    )?;
    writeln!(out)
}

fn write_system(out: &mut String, display: &gdk::Display) -> std::fmt::Result {
    writeln!(out, "## System")?;
    writeln!(out, "OS: {}", os_name().unwrap_or_else(|| "unknown".into()))?;
    let env = |name: &str| std::env::var(name).unwrap_or_else(|_| "unset".into());
    writeln!(out, "Desktop: {}", env("XDG_CURRENT_DESKTOP"))?;
    writeln!(out, "Display: {}", display.type_().name())?;
    writeln!(out, "Flatpak: {}", Path::new("/.flatpak-info").exists())?;
    writeln!(out, "Language: {}", env("LANG"))?;
    writeln!(out, "GSK_RENDERER: {}", env("GSK_RENDERER"))?;
    writeln!(out, "Detailed logging: {}", logging::is_detailed())?;
    writeln!(out)
}

/// Lists pens, tablets and touchscreens GTK knows. Under Wayland these are
/// only generic devices; the pens themselves are listed once they have
/// touched the window, see `pen::log_new_tool`.
fn write_devices(out: &mut String, display: &gdk::Display) -> std::fmt::Result {
    writeln!(out, "## Input devices")?;
    let Some(seat) = display.default_seat() else {
        return writeln!(out, "No seat\n");
    };
    for device in seat.devices(gdk::SeatCapabilities::ALL) {
        writeln!(
            out,
            "- {} ({:?}, {} touches)",
            device.name(),
            device.source(),
            device.num_touches()
        )?;
    }
    writeln!(out)
}

fn write_log(out: &mut String, title: &str, path: &Path) -> std::fmt::Result {
    writeln!(out, "## {title}")?;
    match fs::read_to_string(path) {
        Ok(log) => {
            let lines: Vec<&str> = log.lines().collect();
            let start = lines.len().saturating_sub(LOG_LINES);
            if start > 0 {
                writeln!(out, "({start} older lines left out)")?;
            }
            for line in &lines[start..] {
                writeln!(out, "{line}")?;
            }
        }
        Err(error) => writeln!(out, "Not available: {error}")?,
    }
    writeln!(out)
}

/// The distribution name from `/etc/os-release`, e.g. "Ubuntu 26.04 LTS".
fn os_name() -> Option<String> {
    let os_release = fs::read_to_string("/etc/os-release").ok()?;
    os_release.lines().find_map(|line| {
        line.strip_prefix("PRETTY_NAME=")
            .map(|name| name.trim_matches('"').to_owned())
    })
}

fn hide_home_dir(report: &str) -> String {
    let home = glib::home_dir();
    let home = home.to_string_lossy();
    // A home directory of "/" would turn every slash into "~".
    if home.len() > 1 {
        report.replace(home.as_ref(), "~")
    } else {
        report.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_keeps_only_the_newest_lines() {
        let path = std::env::temp_dir().join(format!("kritzel-test-{}.log", std::process::id()));
        let log: String = (1..=LOG_LINES + 5).map(|i| format!("line {i}\n")).collect();
        fs::write(&path, log).unwrap();

        let mut out = String::new();
        write_log(&mut out, "Log", &path).unwrap();
        fs::remove_file(&path).unwrap();

        assert!(out.contains("(5 older lines left out)"));
        assert!(!out.contains("line 5\n"));
        assert!(out.contains("line 6\n"));
        assert!(out.contains(&format!("line {}\n", LOG_LINES + 5)));
    }

    #[test]
    fn missing_log_is_reported_not_fatal() {
        let mut out = String::new();
        write_log(&mut out, "Log", Path::new("/nonexistent/kritzel.log")).unwrap();
        assert!(out.contains("Not available"));
    }

    #[test]
    fn home_directory_is_hidden() {
        let home = glib::home_dir();
        let report = format!("Log file: {}/.local/state/kritzel.log", home.display());
        assert_eq!(
            hide_home_dir(&report),
            "Log file: ~/.local/state/kritzel.log"
        );
    }
}
