//! Runs as either the Linux test parent or its disposable A2a worker.

#[cfg(target_os = "linux")]
#[path = "../harness/restart.rs"]
mod restart;

#[cfg(target_os = "linux")]
fn main() {
    restart::child_entry();
    let tests = [
        (
            "held_exit_and_restart_match_a_clean_reference",
            restart::held_exit_and_restart_match_a_clean_reference as fn(),
        ),
        (
            "readiness_timeout_kills_and_reaps_only_the_child",
            restart::readiness_timeout_kills_and_reaps_only_the_child,
        ),
        (
            "eof_while_alive_still_requires_the_watchdog_and_reap",
            restart::eof_while_alive_still_requires_the_watchdog_and_reap,
        ),
        (
            "incomplete_trace_times_out_and_reaps_the_live_child",
            restart::incomplete_trace_times_out_and_reaps_the_live_child,
        ),
    ];
    if std::env::args().any(|arg| arg == "--list") {
        for (name, _) in tests {
            println!("{name}: test");
        }
        return;
    }
    println!("\nrunning {} tests", tests.len());
    for (name, check) in tests {
        check();
        println!("test {name} ... ok");
    }
    println!(
        "\ntest result: ok. {} passed; 0 failed; 0 ignored; 0 measured; 0 filtered out",
        tests.len()
    );
}

#[cfg(not(target_os = "linux"))]
fn main() {
    println!("The A3 process restart suite requires Linux /proc child state reporting.");
}
