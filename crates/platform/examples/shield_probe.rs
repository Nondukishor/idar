//! Manual, time-limited Windows visual check with disposable test windows only.
#[cfg(not(windows))]
fn main() {
    eprintln!("Windows interactive session required.");
}

#[cfg(windows)]
fn main() -> Result<(), &'static str> {
    use fs_platform::shield::{Shield, WindowsShield, running_apps};
    use std::{
        io::{self, IsTerminal},
        time::{Duration, Instant},
    };
    let input = io::stdin();
    if std::env::var_os("CI").is_some()
        || !input.is_terminal()
        || !io::stdout().is_terminal()
        || std::env::args_os().nth(1).as_deref() != Some(std::ffi::OsStr::new("--preview"))
    {
        return Err("Run interactively with --preview outside CI.");
    }
    let apps = running_apps().map_err(|_| "Enumeration failed.")?;
    for (i, app) in apps.iter().enumerate() {
        println!("{}  {app:?}", i + 1);
    }
    println!("Choose a disposable app number. All its supported windows may be obscured.");
    let mut line = String::new();
    input.read_line(&mut line).map_err(|_| "Cancelled.")?;
    let app = line
        .trim()
        .parse::<usize>()
        .ok()
        .and_then(|i| i.checked_sub(1))
        .and_then(|i| apps.get(i))
        .ok_or("Cancelled.")?;
    println!(
        "Type COVER to preview black panels over {app:?} for 15 seconds. Overlapping windows may also be obscured."
    );
    line.clear();
    input.read_line(&mut line).map_err(|_| "Cancelled.")?;
    if line.trim() != "COVER" {
        return Err("Cancelled.");
    }
    let mut shield = WindowsShield::new(vec![app.clone()]).map_err(|_| "Invalid selection.")?;
    shield.cover().map_err(|_| "Cannot start preview.")?;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(15) {
        if shield.failed() {
            return Err("Coverage unavailable. Preview stopped.");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    shield.uncover();
    println!("Preview ended. Check the visual result manually.");
    Ok(())
}
