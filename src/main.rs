// No console window behind the pet.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() {
    use clawdpet::shell::parse_args;
    use clawdpet::win::{system, window};

    let options = parse_args(
        std::env::args_os()
            .skip(1)
            .map(|arg| arg.to_string_lossy().into_owned()),
    );
    // One pet per user: a second start does nothing.
    if system::already_running() {
        return;
    }
    window::run(options);
}

#[cfg(not(windows))]
fn main() {
    eprintln!("clawdpet runs on Windows only.");
}
