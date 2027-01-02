//! Opens programs in the job of a preview, so that an installed app may start the mock agent there:
//!
//! ```text
//! holds_a_preview <data folder>
//! ```
//!
//! It prints `held`. Each line that it reads then is a program to start inside, and it prints `started`. All that is inside ends
//! when its input closes, or when it ends in any other way. The trial of an update on GitHub's Windows uses it
//! (`scripts/port-moves/working-agent.mjs`). The fence is the one of every preview, and nothing leaves it.

#[cfg(not(windows))]
fn main() {
    println!("only Windows has jobs");
}

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::io::{BufRead, Write};
    use std::os::windows::io::AsHandle;
    use std::path::Path;
    use std::process::{Command, Stdio};

    use kangentic_run_guard::{PreviewJobHolder, RunGuard};

    /// The word of the copy of this program that goes inside. It starts nothing before it hears that it is there.
    const INSIDE: &str = "--inside";

    let words: Vec<String> = std::env::args().skip(1).collect();
    match words.as_slice() {
        [inside, program] if inside == INSIDE => {
            let mut told = String::new();
            std::io::stdin().read_line(&mut told)?;
            if told.trim() != INSIDE {
                return Err("nobody said that it is inside".into());
            }
            let nothing = Stdio::null;
            let mut started = Command::new(program);
            started.stdin(nothing()).stdout(nothing()).stderr(nothing());
            // It lives on until the job ends it.
            started.spawn()?;
            Ok(())
        }
        [data] => {
            let job = PreviewJobHolder::new(&RunGuard::new(Path::new(data))?)?;
            println!("held");
            for program in std::io::stdin().lock().lines() {
                let mut inside = Command::new(std::env::current_exe()?)
                    .args([INSIDE, &program?])
                    .stdin(Stdio::piped())
                    .spawn()?;
                if let Err(refused) = job.take_in(inside.as_handle()) {
                    inside.kill()?;
                    return Err(refused.into());
                }
                if let Some(mut input) = inside.stdin.take() {
                    writeln!(input, "{INSIDE}")?;
                }
                if !inside.wait()?.success() {
                    return Err("the program did not start".into());
                }
                println!("started");
            }
            Ok(())
        }
        _ => Err("use: <data folder>".into()),
    }
}
