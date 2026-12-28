//! `Rust Toolbox.exe`: installs a downloaded update, then starts the app,
//! `bin\electron.exe --profile <this folder>`. Installing happens here, before
//! the app runs, so none of its files are in use. The new version gets
//! [`START_TIMEOUT`] to open its window; if it quits first, the old files go
//! back and the old version starts. See `toolbox_native::updates`.
#![windows_subsystem = "windows"]
use std::{
    ffi::OsString,
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use toolbox_native::{
    instance,
    transfer::{follow, Transfer},
    updates,
};

/// This build's version: a staged update installs only if it is newer.
const VERSION: &str = env!("CARGO_PKG_VERSION");
const START_TIMEOUT: Duration = Duration::from_secs(90);
const INCOMPLETE: &str =
    "The release folder is incomplete. Keep Rust Toolbox.exe, bin, data, modules and the JSON settings together.";

fn show_error(message: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR};
    let text: Vec<u16> = message.encode_utf16().chain(Some(0)).collect();
    let title: Vec<u16> = "Rust Toolbox".encode_utf16().chain(Some(0)).collect();
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_ICONERROR) };
}

/// The update is still there. Whether to try again, now that the player closed what was open.
fn ask_retry(version: &str) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDRETRY, MB_ICONWARNING, MB_RETRYCANCEL, MB_SETFOREGROUND};
    let text = format!(
        "Version {version} can't be installed yet, because some of Toolbox's files are still in use.\n\nClose TERA. If there is another Toolbox icon next to the clock, right-click it and quit it too. Then press Retry.\n\nCancel opens the version you have now."
    );
    let text: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    let title: Vec<u16> = "Rust Toolbox".encode_utf16().chain(Some(0)).collect();
    let style = MB_RETRYCANCEL | MB_ICONWARNING | MB_SETFOREGROUND;
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), style) == IDRETRY }
}

/// Installs the update the player asked for. A file may stay in use for a moment after the app closed.
fn install_now(root: &Path) -> bool {
    loop {
        for _ in 0..20 {
            if let Some(result) = updates::apply_staged(root, VERSION) {
                return result.installed;
            }
            // Something else is wrong, or there is nothing to install.
            if updates::has_pending_install(root) || updates::staged_version(root).is_none() {
                return false;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        if !ask_retry(&updates::staged_version(root).unwrap_or_default()) {
            return false;
        }
    }
}

fn complete(root: &Path) -> bool {
    ["profile.json", "game-client.json", "data/data.json", "bin/electron.exe", "bin/tera-client-interface-64.dll"]
        .iter()
        .all(|path| root.join(path).is_file())
        && root.join("modules").is_dir()
}

fn start(root: &Path, args: &[OsString]) -> std::io::Result<Child> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    Command::new(root.join("bin").join("electron.exe"))
        .arg("--profile")
        .arg(root)
        .args(args)
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
}

/// Waits for process `pid` to end. False if it still runs after `timeout`.
fn wait_for_exit(pid: u32, timeout: Duration) -> bool {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, WAIT_OBJECT_0},
        System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE},
    };
    unsafe {
        let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if process.is_null() {
            return true; // Already gone.
        }
        let ended = WaitForSingleObject(process, timeout.as_millis() as u32) == WAIT_OBJECT_0;
        CloseHandle(process);
        ended
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let executable = std::env::current_exe()?;
    let root = executable.parent().ok_or("Cannot find Toolbox folder")?.to_path_buf();
    let mut args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if args == ["--check-layout"] {
        return if complete(&root) { Ok(()) } else { Err(INCOMPLETE.into()) };
    }
    if matches!(
        args.first().and_then(|arg| arg.to_str()),
        Some("--update-check" | "--update-download" | "--mod-download" | "--mod-check")
    ) {
        return run_update_helper(&root, &args);
    }
    // The app's "Restart now" starts this with --after <its process id>.
    let asked = args.first().and_then(|arg| arg.to_str()) == Some("--after");
    if asked {
        let pid: u32 = args
            .get(1)
            .and_then(|pid| pid.to_str()?.parse().ok())
            .ok_or("--after needs a process id")?;
        args.drain(..2);
        if !wait_for_exit(pid, Duration::from_secs(60)) {
            return Ok(()); // It didn't close; never run two copies.
        }
    }
    // It may be hidden in the tray. A second one would only keep the update from being installed.
    if instance::show_running(&root) {
        return Ok(());
    }
    // Only one launcher handles updates at a time; a second just starts the app.
    let lock = updates::lock_launcher(&root);
    let mut installed = false;
    if lock.is_some() {
        // An update from last time whose window never opened goes back first.
        if let Err(error) = updates::rollback(&root) {
            show_error(&format!("{error:#}"));
        }
        updates::tidy(&root);
        installed = if asked {
            install_now(&root)
        } else {
            updates::apply_staged(&root, VERSION).is_some_and(|result| result.installed)
        };
    }
    if !complete(&root) {
        if installed {
            let _ = updates::rollback(&root);
        }
        return Err(INCOMPLETE.into());
    }
    let mut app = start(&root, &args)?;
    if installed {
        let deadline = Instant::now() + START_TIMEOUT;
        while updates::has_pending_install(&root) && Instant::now() < deadline {
            if app.try_wait()?.is_some() {
                // It quit before its window opened: go back and start the old version.
                if updates::has_pending_install(&root) {
                    updates::rollback(&root)?;
                    start(&root, &args)?;
                }
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        // Still unconfirmed after the timeout: the next start rolls it back.
    }
    drop(lock);
    Ok(())
}

fn write_helper_line(value: &serde_json::Value) {
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    let _ = serde_json::to_writer(&mut out, value);
    let _ = out.write_all(b"\n");
    let _ = out.flush();
}

/// The app that reads this measures the speed itself.
fn write_progress(transfer: Transfer) {
    write_helper_line(&serde_json::json!({ "progress": [transfer.done, transfer.total] }));
}

/// Runs GitHub update checks and downloads outside `bin\electron.exe`, so game
/// route optimizers (NoPing, ExitLag) hooked to `electron.exe` do not stall them.
fn run_update_helper(root: &Path, args: &[OsString]) -> Result<(), Box<dyn std::error::Error>> {
    let mode = args.first().and_then(|arg| arg.to_str()).unwrap_or_default();
    let current = args
        .get(1)
        .and_then(|arg| arg.to_str())
        .unwrap_or(VERSION);
    let outcome = match mode {
        "--update-check" => updates::check(current)
            .and_then(|check| Ok(serde_json::json!({ "ok": check }))),
        "--update-download" => (|| -> anyhow::Result<serde_json::Value> {
            let mut input = String::new();
            std::io::Read::read_to_string(&mut std::io::stdin(), &mut input)?;
            let release: updates::Release = serde_json::from_str(&input)?;
            let version = follow(write_progress, |progress| updates::download_and_stage(root, current, &release, progress))?;
            Ok(serde_json::json!({ "ok": version }))
        })(),
        // Mods have their own list, so this never looks at app releases.
        "--mod-check" => updates::plugins::check(root, current).map(|()| serde_json::json!({ "ok": "" })),
        "--mod-download" => (|| -> anyhow::Result<serde_json::Value> {
            let names: Vec<String> = args.iter().skip(2).filter_map(|arg| arg.to_str()).map(str::to_owned).collect();
            follow(write_progress, |progress| toolbox_native::mod_store::download(root, current, &names, progress))?;
            Ok(serde_json::json!({ "ok": "" }))
        })(),
        _ => Err(anyhow::anyhow!("Unknown update helper mode")),
    };
    match outcome {
        Ok(payload) => {
            write_helper_line(&payload);
            Ok(())
        }
        Err(error) => {
            write_helper_line(&serde_json::json!({ "err": format!("{error:#}") }));
            std::process::exit(1);
        }
    }
}

fn main() {
    if let Err(error) = run() {
        show_error(&error.to_string());
        std::process::exit(1);
    }
}
