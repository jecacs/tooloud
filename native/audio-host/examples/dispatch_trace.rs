//! Runs the 600-frame numerical dispatch and prints the restart comparison.

#[cfg(target_os = "linux")]
#[path = "../harness/restart.rs"]
mod restart;

#[cfg(target_os = "linux")]
fn main() {
    restart::child_entry();
    restart::held_exit_and_restart_match_a_clean_reference();
}

#[cfg(not(target_os = "linux"))]
fn main() -> std::process::ExitCode {
    eprintln!("The A3 process restart example requires Linux /proc child state reporting.");
    std::process::ExitCode::FAILURE
}
