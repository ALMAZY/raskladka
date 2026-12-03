// SPDX-License-Identifier: GPL-3.0-or-later
//! Updates on Windows. Once a day (if "Проверять обновления" is on) Raskladka asks GitHub
//! which release is the latest (it opens the "latest release" address and looks where it
//! leads): that question is the only thing it ever sends, never text or keys. On
//! "Обновить до …" it downloads the new raskladka.exe, checks its minisign signature
//! against the key built in below, swaps itself and restarts. Without a key it only offers
//! the release page; a file that fails the check is never run.

use crate::app::{log, shared};
use raskladka_core::update::{self, Release, VERSION};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;

/// The Windows build in a release.
const ASSET: &str = "raskladka-windows-x86_64.exe";

/// Public key of the release signing key: the base64 line of minisign.pub. The release
/// build gets it from the repository variable RASKLADKA_UPDATE_KEY (see the workflow);
/// without it (a local build) updates are only offered as the release page.
pub const PUBLIC_KEY: &str = match option_env!("RASKLADKA_UPDATE_KEY") {
    Some(k) => k,
    None => "",
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const MAX_SIZE: usize = 64 << 20;

/// curl.exe from System32 (part of Windows 10 1803 and later), never one from PATH.
fn curl() -> PathBuf {
    std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:\\Windows"))
        .join("System32")
        .join("curl.exe")
}

/// HTTPS GET; redirects allowed (GitHub serves files from another host), https only.
fn fetch(url: &str, accept: &str) -> Result<Vec<u8>, String> {
    let out = Command::new(curl())
        .args(["--fail", "--silent", "--show-error", "--location", "--proto", "=https", "--proto-redir", "=https"])
        .args(["--max-time", "120", "--max-filesize", &MAX_SIZE.to_string()])
        .args(["-A", &format!("Raskladka/{VERSION}"), "-H", &format!("Accept: {accept}"), url])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(out.stdout)
}

/// Asks GitHub: the latest release if it is newer than this build. Only headers are
/// fetched: GitHub's redirect says which release is the latest.
pub fn check() -> Result<Option<Release>, String> {
    let out = Command::new(curl())
        .args(["--fail", "--silent", "--show-error", "--location", "--head", "--proto", "=https", "--proto-redir", "=https"])
        .args(["--max-time", "60", "--max-redirs", "5", "--output", "NUL", "--write-out", "%{url_effective}"])
        .args(["-A", &format!("Raskladka/{VERSION}"), update::LATEST_PAGE])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    let url = String::from_utf8_lossy(&out.stdout).to_string();
    let Some(r) = update::release_from_url(&url) else {
        return Ok(None); // no release yet
    };
    Ok(update::is_newer(&r.version, VERSION).then_some(r))
}

/// True if updates can be installed from here: the release signing key is built in.
pub fn can_install(_r: &Release) -> bool {
    !PUBLIC_KEY.trim().is_empty()
}

/// Downloads, checks the signature and swaps the program. On success the new copy is
/// already starting: the caller quits.
pub fn install(r: &Release) -> Result<(), String> {
    let sig = fetch(&r.download_url(&format!("{ASSET}.minisig")), "application/octet-stream")
        .map_err(|e| format!("в выпуске нет подписи ({e})"))?;
    let exe = fetch(&r.download_url(ASSET), "application/octet-stream")?;
    verify(PUBLIC_KEY, &exe, &String::from_utf8_lossy(&sig), &update::signed_comment(&r.tag, ASSET))?;
    swap(&exe)
}

/// Checks the minisign signature of `data` against `key`, and that the signature was made
/// for this file of this release (its trusted comment), so an older signed build cannot be
/// passed off as a new release.
fn verify(key: &str, data: &[u8], sig: &str, comment: &str) -> Result<(), String> {
    let pk = minisign_verify::PublicKey::from_base64(key.trim()).map_err(|_| "ключ проверки в программе неверный".to_string())?;
    let s = minisign_verify::Signature::decode(sig).map_err(|_| "файл подписи повреждён".to_string())?;
    pk.verify(data, &s, false).map_err(|_| "подпись не сходится, обновление не поставлено".to_string())?;
    if s.trusted_comment().trim() != comment {
        return Err(format!("подпись сделана для «{}», а не для этого выпуска, обновление не поставлено", s.trusted_comment().trim()));
    }
    Ok(())
}

/// Puts the new program in place of the running one and starts it. A running .exe can be
/// renamed on Windows, not overwritten: the old one becomes raskladka.exe.old.
fn swap(new: &[u8]) -> Result<(), String> {
    let cur = std::env::current_exe().map_err(|e| e.to_string())?;
    let fresh = cur.with_extension("exe.new");
    let old = cur.with_extension("exe.old");
    std::fs::write(&fresh, new).map_err(|e| format!("не удалось записать файл рядом с программой: {e}"))?;
    let _ = std::fs::remove_file(&old);
    if let Err(e) = std::fs::rename(&cur, &old) {
        let _ = std::fs::remove_file(&fresh);
        return Err(format!("не удалось заменить программу: {e}"));
    }
    if let Err(e) = std::fs::rename(&fresh, &cur) {
        let _ = std::fs::rename(&old, &cur);
        return Err(format!("не удалось заменить программу: {e}"));
    }
    Command::new(&cur)
        .arg("--updated")
        .arg(std::process::id().to_string())
        .spawn()
        .map_err(|e| format!("не удалось запустить новую версию: {e}"))?;
    Ok(())
}

/// At start: after an update, waits for the old copy to quit; removes its leftover file.
pub fn after_start() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(pid) = args.iter().position(|a| a == "--updated").and_then(|i| args.get(i + 1)?.parse::<u32>().ok()) {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject};
        const SYNCHRONIZE: u32 = 0x0010_0000;
        unsafe {
            let h = OpenProcess(SYNCHRONIZE, 0, pid);
            if !h.is_null() {
                WaitForSingleObject(h, 15_000);
                CloseHandle(h);
            }
        }
    }
    if let Ok(cur) = std::env::current_exe() {
        let _ = std::fs::remove_file(cur.with_extension("exe.old"));
        let _ = std::fs::remove_file(cur.with_extension("exe.new"));
    }
}

/// Checks now (in the calling thread) and remembers the result; `manual` also reports
/// "no newer version" and errors.
pub fn run_check(manual: bool) {
    let s = shared();
    match check() {
        Ok(r) => {
            log(&format!("update check: {}", r.as_ref().map_or("up to date", |r| r.version.as_str())));
            let first = r.is_some() && s.update.lock().unwrap().as_ref().map(|x| &x.version) != r.as_ref().map(|x| &x.version);
            *s.update.lock().unwrap() = r.clone();
            match r {
                Some(r) if first || manual => crate::ui::notify(
                    "Доступна новая версия Raskladka",
                    &format!("{} → {}. Меню значка → «{}».", VERSION, r.version, if can_install(&r) { "Обновить" } else { "Открыть страницу" }),
                ),
                None if manual => crate::ui::notify("Raskladka", &format!("У вас последняя версия: {VERSION}.")),
                _ => {}
            }
        }
        Err(e) => {
            log(&format!("update check failed: {e}"));
            if manual {
                crate::ui::notify("Не удалось проверить обновления", &e);
            }
        }
    }
    crate::ui::refresh();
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

/// "Обновить до …" in the menu: download and install in the background, then quit.
pub fn start_install() {
    let s = shared();
    let Some(r) = s.update.lock().unwrap().clone() else { return };
    if s.updating.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || {
        crate::ui::notify("Raskladka", &format!("Скачиваю версию {}…", r.version));
        match install(&r) {
            Ok(()) => crate::ui::quit(),
            Err(e) => {
                log(&format!("update failed: {e}"));
                crate::ui::notify("Не удалось обновить", &e);
                shared().updating.store(false, std::sync::atomic::Ordering::SeqCst);
            }
        }
    });
}

/// Opens the release page in the browser.
pub fn open_page() {
    let url = shared().update.lock().unwrap().as_ref().map_or(update::LATEST_PAGE.to_string(), |r| r.page.clone());
    crate::sys::open_url(&url);
}

#[cfg(test)]
mod tests {
    use super::verify;

    // A throwaway key pair made for this test; signatures as `minisign -S -t "<comment>"` makes them.
    const KEY: &str = "RWQJnR0ScZF1PbQ3faqRzHs0rYJB9ChJZiCkMYhSQqyLJzHOQHk2m5ZV";
    const DATA: &[u8] = b"pretend this is raskladka.exe";
    const COMMENT: &str = "raskladka v0.2.0 raskladka-windows-x86_64.exe";
    const SIG: &str = r"untrusted comment: signature from minisign secret key
RUQJnR0ScZF1PbPDw1nUN2ctccSThjJAyvdGdZuuQC0ML7kl3uNS+BqojBVIYykDOQshoKUUK5Hs2u54yYgTvJt93SZJgX9xqA0=
trusted comment: raskladka v0.2.0 raskladka-windows-x86_64.exe
qZxY8vJIeiLAfm29LSKPzVdD+Ta6D0Z6Hj4THwbJ9QfOE3bwu5YeJxkezcgcvlYu08IWx0eDbxWokIhMgK16Bw==
";
    const SIG_OLD_RELEASE: &str = r"untrusted comment: signature from minisign secret key
RUQJnR0ScZF1PQXxue/mS5jMk9fL8RyR41uR6j7UFS3FK74Ull04RjWgVO9o7u1EOpmi5DuAeU51xUJJpSidU76V3jW1RoQwug0=
trusted comment: raskladka v0.1.0 raskladka-windows-x86_64.exe
1VzR010ZSkd6j1lsoJYIXqDiqGvh/K5+O2RoSSeYxDeZo0RyC3mw8pHJCAluNbOF25RG0FhTsukMIrxUJUwPCg==
";
    const SIG_OTHER_KEY: &str = r"untrusted comment: signature from rsign secret key
RURh730NbgK0RHV80wOsNnPPYKxWlmHQW2i0o+Jif1vT0vlXminEgRQvM3tgg2WFgv4hU3XiJM00apwVDFEUXyi7hCzQSst8Iww=
trusted comment: raskladka v0.2.0 raskladka-windows-x86_64.exe
H4P+UBysp6dIOTthylGlxpgmnVZT67HPd4occfzMDTuuxmToX2q5lpR3kqNGjW9vtYKZW3piX0Z4QS1nwICiAw==
";

    #[test]
    fn signature_check() {
        assert_eq!(verify(KEY, DATA, SIG, COMMENT), Ok(()));
        let mut changed = DATA.to_vec();
        changed[0] ^= 1;
        assert!(verify(KEY, &changed, SIG, COMMENT).is_err(), "a changed file");
        assert!(verify(KEY, DATA, SIG_OTHER_KEY, COMMENT).is_err(), "signed by another key");
        assert!(verify(KEY, DATA, SIG_OLD_RELEASE, COMMENT).is_err(), "an older release passed off as new");
        assert!(verify(KEY, DATA, "not a signature", COMMENT).is_err(), "garbage");
        assert!(verify("", DATA, SIG, COMMENT).is_err(), "no key");
    }
}
