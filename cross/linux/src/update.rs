// SPDX-License-Identifier: GPL-3.0-or-later
//! Updates on Linux: once a day (if "Проверять обновления" is on) Raskladka asks GitHub
//! which release is the latest (it opens the "latest release" address and looks where it
//! leads): that question is the only thing it ever sends, never text or keys. A newer
//! release only shows in the menu with a link to its page: installing stays with the user.

use crate::app::{log, shared};
use raskladka_core::update::{self, Release, VERSION};
use std::process::Command;

/// Where `LATEST_PAGE` leads, asked with curl or, if there is none, wget.
fn latest_url() -> Result<String, String> {
    let agent = format!("Raskladka/{VERSION}");
    match Command::new("curl")
        .args(["--fail", "--silent", "--show-error", "--location", "--head", "--proto", "=https", "--proto-redir", "=https"])
        .args(["--max-time", "60", "--max-redirs", "5", "--output", "/dev/null", "--write-out", "%{url_effective}"])
        .args(["-A", &agent, update::LATEST_PAGE])
        .output()
    {
        Ok(out) if out.status.success() => return Ok(String::from_utf8_lossy(&out.stdout).to_string()),
        Ok(out) => return Err(String::from_utf8_lossy(&out.stderr).trim().to_string()),
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("curl: {e}")),
        Err(_) => {} // no curl: try wget
    }
    let out = Command::new("wget")
        .args(["--spider", "--server-response", "--max-redirect=5", "--timeout=60", "--tries=1"])
        .args(["-U", &agent, update::LATEST_PAGE])
        .output()
        .map_err(|e| format!("нет ни curl, ни wget ({e})"))?;
    if !out.status.success() {
        return Err(format!("wget: код {}", out.status.code().unwrap_or(-1)));
    }
    // wget reports each redirect as "Location: <address>"; the last one is where it led.
    let log = String::from_utf8_lossy(&out.stderr);
    let last = log
        .lines()
        .filter_map(|l| l.trim().strip_prefix("Location: "))
        .filter_map(|l| l.split_whitespace().next())
        .last()
        .unwrap_or(update::LATEST_PAGE);
    Ok(last.to_string())
}

/// Asks GitHub: the latest release if it is newer than this build.
pub fn check() -> Result<Option<Release>, String> {
    let Some(r) = update::release_from_url(&latest_url()?) else {
        return Ok(None); // no release yet
    };
    Ok(update::is_newer(&r.version, VERSION).then_some(r))
}

/// Checks now (in the calling thread). After a check from the menu, the menu also says
/// "no newer version" or that the check failed.
pub fn run_check(manual: bool) {
    let s = shared();
    let note = match check() {
        Ok(r) => {
            log(&format!("update check: {}", r.as_ref().map_or("up to date", |r| r.version.as_str())));
            let none = r.is_none();
            *s.update.lock().unwrap() = r;
            none.then(|| format!("У вас последняя версия: {VERSION}"))
        }
        Err(e) => {
            log(&format!("update check failed: {e}"));
            Some("Не удалось проверить обновления".to_string())
        }
    };
    *s.update_note.lock().unwrap() = if manual { note } else { None };
    crate::tray::refresh();
}

/// Background checks: a minute after start, then once a day, while the setting is on.
pub fn spawn_checker() {
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(60));
        loop {
            if shared().engine().settings.updates {
                run_check(false);
            }
            std::thread::sleep(std::time::Duration::from_secs(update::CHECK_EVERY));
        }
    });
}

/// Opens the page of the newer release (or the releases) in the browser.
pub fn open_page() {
    let url = shared().update.lock().unwrap().as_ref().map_or(update::LATEST_PAGE.to_string(), |r| r.page.clone());
    let _ = Command::new("xdg-open").arg(url).spawn();
}
