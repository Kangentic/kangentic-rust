//! Shows what the newer Windows console does otherwise than the built-in one: recorded sessions of the agents, the codes
//! they send and get, how a terminal ends, a new size in a flood, and how fast it is.
//!
//! It starts copies of itself and `cmd.exe` through the app's own code. It runs only in the job of a preview, so type it
//! in a terminal of one. The preview's log names the data folder:
//!
//!   cargo build -p kangentic-pty-host --example two-consoles
//!   two-consoles <data folder> <folder with conpty.dll> <checkout> <report.md>
//!
//! To compare how fast an agent starts, call it in turns with each console, because the load of the computer changes:
//!
//!   two-consoles start <data folder> <folder with conpty.dll, or "built-in"> <times.txt>
//!
//! What it found: of 7 recorded sessions of agents the newer console changed none, and the built-in one 6 to 7, mostly
//! in the spaces at line ends. The newer one starts `cmd.exe` some 25 ms later.
#![cfg_attr(
    windows,
    expect(
        clippy::unwrap_used,
        reason = "a proof stops at the first thing that is not so"
    )
)]

#[cfg(not(windows))]
fn main() {
    println!("only Windows has these consoles");
}

#[cfg(windows)]
fn main() {
    proof::main();
}

#[cfg(windows)]
mod proof {
    use std::fmt::Write as _;
    use std::fs;
    use std::io::{Read as _, Write as _};
    use std::path::{Path, PathBuf};
    use std::rc::Rc;
    use std::sync::OnceLock;
    use std::thread::sleep;
    use std::time::{Duration, Instant};

    use kangentic_agent_common::shared::child_env::process_environment;
    use kangentic_pty_host::core::terminal::{
        StartedTerminal, TerminalFeed, TerminalStart, TerminalStarter as _,
    };
    use kangentic_pty_host::protocol::RawArguments;
    use kangentic_pty_host::system_terminals::{SystemTerminals, use_newer_console};
    use kangentic_run_guard::{Fence, PreviewJob, RunGuard};
    use kangentic_terminal_view::model::{Options, Terminal};
    use serde_json::Value;
    use tokio::task::LocalSet;
    use tokio::time::timeout;
    use windows::Win32::Foundation::{HANDLE, TRUE};
    use windows::Win32::System::Console::{
        CONSOLE_MODE, CONSOLE_SCREEN_BUFFER_INFO, DISABLE_NEWLINE_AUTO_RETURN,
        ENABLE_PROCESSED_OUTPUT, ENABLE_VIRTUAL_TERMINAL_INPUT, ENABLE_VIRTUAL_TERMINAL_PROCESSING,
        ENABLE_WRAP_AT_EOL_OUTPUT, GetConsoleScreenBufferInfo, GetStdHandle, STD_INPUT_HANDLE,
        STD_OUTPUT_HANDLE, SetConsoleCtrlHandler, SetConsoleMode,
    };
    use windows::core::BOOL;

    const LIMIT: Duration = Duration::from_secs(30);
    /// So long after the last output nothing more comes.
    const SILENCE: Duration = Duration::from_millis(400);
    const FLOOD: Duration = Duration::from_millis(2500);
    const STARTS: usize = 15;
    const SPEED_BYTES: usize = 20_000_000;

    /// One of each agent. They were taken with the built-in console, so its habits are in them.
    const RECORDINGS: [&str; 7] = [
        "contoso-web-claude-terminal",
        "contoso-web-claude-middleware",
        "online-boutique-codex-redis-ttl",
        "contoso-web-copilot-rate-limit",
        "contoso-web-cursor-integration",
        "online-boutique-opencode-mtls",
        "spring-petclinic-gemini-owner-search",
    ];

    /// What agents print. The two that change the screen come last.
    const PRINTED: [(&str, &str); 24] = [
        ("the title", "\x1b]0;a title\x07"),
        (
            "a link",
            "\x1b]8;;https://example.com/\x1b\\link\x1b]8;;\x1b\\",
        ),
        ("text for the clipboard", "\x1b]52;c;aGk=\x07"),
        ("progress", "\x1b]9;4;1;50\x07"),
        ("which text color", "\x1b]10;?\x07"),
        ("which background", "\x1b]11;?\x07"),
        ("a mark of the prompt", "\x1b]133;A\x07"),
        ("a bar as cursor", "\x1b[5 q"),
        ("hold the picture", "\x1b[?2026h"),
        ("show the picture", "\x1b[?2026l"),
        ("is holding known", "\x1b[?2026$p"),
        ("the terminal's name", "\x1b[>0q"),
        ("what kind", "\x1b[c"),
        ("what kind, the second", "\x1b[>c"),
        ("Kitty's keys on", "\x1b[>1u"),
        ("Kitty's keys, which", "\x1b[?u"),
        ("other keys", "\x1b[>4;2m"),
        (
            "mouse and paste",
            "\x1b[?1000h\x1b[?1006h\x1b[?2004h\x1b[?1004h",
        ),
        (
            "mouse and paste off",
            "\x1b[?1004l\x1b[?2004l\x1b[?1006l\x1b[?1000l",
        ),
        ("where is the cursor", "\x1b[6n"),
        ("a wavy red line", "\x1b[4:3m\x1b[58:2::255:0:0mwavy\x1b[0m"),
        ("a color of 24 bits", "\x1b[38;2;1;2;3mdark\x1b[0m"),
        ("clear all, history too", "\x1b[2J\x1b[3J\x1b[H"),
        ("the other screen and back", "\x1b[?1049h\x1b[?1049l"),
    ];

    /// What a terminal sends to them.
    const TYPED: [(&str, &str); 14] = [
        ("text", "a\u{e4}\u{6f22}\u{1f600}"),
        ("up", "\x1b[A"),
        ("control and right", "\x1b[1;5C"),
        ("shift and enter", "\x1b[13;2u"),
        ("alt and enter", "\x1b\r"),
        ("control and C", "\x03"),
        ("a paste", "\x1b[200~two\nlines\x1b[201~"),
        ("a click", "\x1b[<0;10;5M"),
        ("the window has the keyboard", "\x1b[I"),
        ("the window lost it", "\x1b[O"),
        ("holding is known", "\x1b[?2026;2$y"),
        ("the background", "\x1b]11;rgb:1e1e/1e1e/1e1e\x1b\\"),
        ("what kind it is", "\x1b[?1;2c"),
        ("Kitty's keys", "\x1b[?1u"),
    ];
    const LAST_TYPED: &str = "#end#";

    /// What agents ask. A console can answer by itself, or hand the question on.
    const ASKED: [(&str, &str); 14] = [
        ("what kind", "\x1b[c"),
        ("what kind, the second", "\x1b[>c"),
        ("what kind, the third", "\x1b[=c"),
        ("how it is", "\x1b[5n"),
        ("where is the cursor", "\x1b[6n"),
        ("where is the cursor, the longer form", "\x1b[?6n"),
        ("is holding known", "\x1b[?2026$p"),
        ("are pastes marked", "\x1b[?2004$p"),
        ("the terminal's name", "\x1b[>0q"),
        ("Kitty's keys", "\x1b[?u"),
        ("the text color", "\x1b]10;?\x07"),
        ("the background", "\x1b]11;?\x07"),
        ("the first color", "\x1b]4;1;?\x07"),
        ("light or dark", "\x1b[?996n"),
    ];
    const ANSWERS_WITHIN: Duration = Duration::from_millis(250);

    pub fn main() {
        let words: Vec<String> = std::env::args().skip(1).collect();
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        match words.as_slice() {
            ["print", recording] => print_recording(Path::new(recording)),
            ["codes"] => print_codes(),
            ["hear", into] => hear(Path::new(into)),
            ["ask", into] => ask(Path::new(into)),
            ["on-close", into] => wait_for_the_close(Path::new(into)),
            ["count", into, milliseconds] => count(Path::new(into), milliseconds.parse().unwrap()),
            ["flood"] => flood(),
            ["much"] => print_much(),
            ["start", data, console, times] => {
                time_a_start(Path::new(data), console, Path::new(times));
            }
            [data, console, checkout, report] => {
                prove([data, console, checkout, report].map(Path::new));
            }
            _ => println!("The head of this file says how it is started."),
        }
    }

    // What the copies do.

    fn output() -> HANDLE {
        // SAFETY: it takes no pointer.
        unsafe { GetStdHandle(STD_OUTPUT_HANDLE) }.unwrap()
    }

    /// As Node sets it for an agent.
    fn print_codes_as_they_are() {
        let mode = ENABLE_PROCESSED_OUTPUT
            | ENABLE_WRAP_AT_EOL_OUTPUT
            | ENABLE_VIRTUAL_TERMINAL_PROCESSING
            | DISABLE_NEWLINE_AUTO_RETURN;
        // SAFETY: the handle is this program's own output, and open for as long as it runs.
        unsafe { SetConsoleMode(output(), mode) }.unwrap();
    }

    fn print(text: &str) {
        let mut output = std::io::stdout().lock();
        output.write_all(text.as_bytes()).unwrap();
        output.flush().unwrap();
    }

    fn stream_of(recording: &Path) -> (Value, Vec<String>) {
        let recording: Value = serde_json::from_slice(&fs::read(recording).unwrap()).unwrap();
        let pieces = recording["stream"].as_array().unwrap();
        let pieces = pieces
            .iter()
            .map(|piece| piece["data"].as_str().unwrap().to_owned())
            .collect();
        (recording, pieces)
    }

    fn print_recording(recording: &Path) {
        print_codes_as_they_are();
        for piece in stream_of(recording).1 {
            print(&piece);
        }
        sleep(SILENCE);
    }

    fn print_codes() {
        print_codes_as_they_are();
        for (index, (_, code)) in PRINTED.iter().enumerate() {
            print(&format!("\r\n<{index}>{code}</{index}>"));
            // So that the built-in one draws each by itself.
            sleep(Duration::from_millis(40));
        }
        sleep(SILENCE);
    }

    fn hear_codes_as_they_are() {
        // SAFETY: the handle is this program's own input, and open for as long as it runs.
        unsafe {
            let input = GetStdHandle(STD_INPUT_HANDLE).unwrap();
            SetConsoleMode(input, CONSOLE_MODE(ENABLE_VIRTUAL_TERMINAL_INPUT.0)).unwrap();
        }
    }

    /// Writes down what came back for each question.
    fn ask(into: &Path) {
        print_codes_as_they_are();
        hear_codes_as_they_are();
        let (heard, hears) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut room = [0; 4096];
            while let Ok(length @ 1..) = std::io::stdin().read(&mut room) {
                if heard.send(room[..length].to_vec()).is_err() {
                    break;
                }
            }
        });
        let mut answers = Vec::new();
        for (_, question) in ASKED {
            print(question);
            let mut answer = Vec::new();
            while let Ok(part) = hears.recv_timeout(ANSWERS_WITHIN) {
                answer.extend(part);
            }
            answers.push(String::from_utf8_lossy(&answer).into_owned());
        }
        fs::write(into, serde_json::to_vec(&answers).unwrap()).unwrap();
        // The thread still reads.
        std::process::exit(0);
    }

    fn hear(into: &Path) {
        print_codes_as_they_are();
        hear_codes_as_they_are();
        print("\x1b[?1004h\x1b[?1000h\x1b[?1006h\x1b[?2004hREADY");
        let mut heard = Vec::new();
        let mut room = [0; 4096];
        while !heard.ends_with(LAST_TYPED.as_bytes()) {
            let length = std::io::stdin().read(&mut room).unwrap();
            heard.extend_from_slice(&room[..length]);
        }
        fs::write(into, heard).unwrap();
    }

    static CLOSE_FILE: OnceLock<PathBuf> = OnceLock::new();

    unsafe extern "system" fn on_close(event: u32) -> BOOL {
        let file = CLOSE_FILE.get().unwrap();
        fs::write(file, format!("asked with {event}")).unwrap();
        // What an agent does with its last moments.
        sleep(Duration::from_millis(500));
        fs::write(
            file,
            format!("asked with {event}, and it had half a second"),
        )
        .unwrap();
        TRUE
    }

    fn wait_for_the_close(into: &Path) {
        CLOSE_FILE.set(into.to_owned()).unwrap();
        // SAFETY: the function lives as long as the program, and takes nothing that could be gone.
        unsafe { SetConsoleCtrlHandler(Some(on_close), true) }.unwrap();
        print("READY");
        sleep(LIMIT);
    }

    /// Writes a number down again and again, so that somebody else sees whether it still runs.
    fn count(into: &Path, milliseconds: u64) {
        let from = Instant::now();
        for number in 0_u32.. {
            fs::write(into, number.to_string()).unwrap();
            if from.elapsed() > Duration::from_millis(milliseconds) {
                break;
            }
            sleep(Duration::from_millis(50));
        }
        print("COUNTED");
    }

    fn colored(line: usize) -> String {
        let color = line % 6 + 31;
        format!(
            "\x1b[{color}m{line:07}\x1b[0m \x1b[1mcolored\x1b[0m \x1b[48;5;{color}mtext\x1b[0m of a program at work\r\n"
        )
    }

    fn flood() {
        print_codes_as_they_are();
        let from = Instant::now();
        let mut line = 0;
        while from.elapsed() < FLOOD {
            print(&(line..line + 40).map(colored).collect::<String>());
            line += 40;
        }
        let mut found = CONSOLE_SCREEN_BUFFER_INFO::default();
        // SAFETY: `found` lives through the call that fills it, and the handle is this program's own output.
        unsafe { GetConsoleScreenBufferInfo(output(), &raw mut found) }.unwrap();
        let (window, line) = (found.srWindow, line.to_string());
        let (columns, rows) = (
            window.Right - window.Left + 1,
            window.Bottom - window.Top + 1,
        );
        print(&format!("LAST {columns}x{rows} after {line}."));
        sleep(SILENCE);
    }

    fn print_much() {
        print_codes_as_they_are();
        let piece: String = (0..400).map(colored).collect();
        for _ in 0..SPEED_BYTES / piece.len() {
            print(&piece);
        }
        print("LAST");
    }

    // What looks at them.

    struct Run {
        terminal: Rc<dyn kangentic_pty_host::core::terminal::Terminal>,
        feed: TerminalFeed,
        printed: Vec<u8>,
        from: Instant,
    }

    impl Run {
        fn start(file: &str, args: &[&str], (columns, rows): (u32, u32)) -> Self {
            let args = RawArguments::List(args.iter().map(|&word| word.to_owned()).collect());
            let folder = std::env::temp_dir();
            let from = Instant::now();
            let started = SystemTerminals.start(TerminalStart {
                file,
                args: &args,
                cwd: folder.to_str().unwrap(),
                env: &process_environment(),
                columns,
                rows,
                name: "xterm-256color",
            });
            let StartedTerminal { terminal, feed } =
                started.map_err(|failure| format!("{failure:?}")).unwrap();
            Self {
                terminal,
                feed,
                printed: Vec::new(),
                from,
            }
        }

        /// A copy of this program.
        fn copy(args: &[&str], size: (u32, u32)) -> Self {
            Self::start(&this_program(), args, size)
        }

        /// How long it took until the text was there. It is looked for in what is new.
        async fn until(&mut self, text: &str) -> f64 {
            let mut looked_at: usize = 0;
            timeout(LIMIT, async {
                loop {
                    let near = looked_at.saturating_sub(text.len());
                    if self.printed[near..]
                        .windows(text.len())
                        .any(|part| part == text.as_bytes())
                    {
                        break;
                    }
                    looked_at = self.printed.len();
                    self.printed.extend(self.feed.output.recv().await.unwrap());
                }
            })
            .await
            .unwrap();
            self.milliseconds()
        }

        fn milliseconds(&self) -> f64 {
            self.from.elapsed().as_secs_f64() * 1000.0
        }

        /// Takes what is printed until the program has ended. Then the code, and when it was told.
        async fn exit(&mut self) -> (i64, f64) {
            timeout(LIMIT, async {
                loop {
                    tokio::select! {
                        exit = &mut self.feed.exited => {
                            break (exit.unwrap().code, self.from.elapsed().as_secs_f64() * 1000.0);
                        }
                        Some(chunk) = self.feed.output.recv() => self.printed.extend(chunk),
                    }
                }
            })
            .await
            .unwrap()
        }

        /// What comes after the end. True when the console ended too.
        async fn rest(&mut self, longest: Duration) -> bool {
            loop {
                match timeout(longest, self.feed.output.recv()).await {
                    Ok(Some(chunk)) => self.printed.extend(chunk),
                    Ok(None) => return true,
                    Err(_) => return false,
                }
            }
        }

        fn text(&self) -> String {
            String::from_utf8_lossy(&self.printed).into_owned()
        }
    }

    fn this_program() -> String {
        std::env::current_exe().unwrap().display().to_string()
    }

    fn middle(mut times: Vec<f64>) -> f64 {
        times.sort_by(f64::total_cmp);
        times[times.len() / 2]
    }

    /// The text of each row on the screen, and the same with each cell's colors.
    fn screen_of(text: &str, (columns, rows): (u32, u32)) -> Vec<(String, Vec<(u32, u32)>)> {
        let mut terminal = Terminal::new(columns as usize, rows as usize, Options::default());
        terminal.write(text);
        let buffer = terminal.content().buffer();
        (0..rows.cast_signed())
            .map(|row| {
                let line = buffer.line_at(buffer.base + row).unwrap();
                let colors = line.cells().map(|cell| (cell.fg, cell.bg)).collect();
                (line.text(true, 0, None), colors)
            })
            .collect()
    }

    async fn recordings(checkout: &Path, report: &mut String) {
        report.push_str("| Recording | Rows with other text | Rows with other colors | Sent on | ms |\n|---|---|---|---|---|\n");
        for name in RECORDINGS {
            let file = checkout.join(format!("tests/captures/fixtures/demo/{name}.json"));
            let (recording, pieces) = stream_of(&file);
            let side = |name: &str| u32::try_from(recording[name].as_u64().unwrap()).unwrap();
            let size = (side("cols"), side("rows"));
            let mut run = Run::copy(&["print", file.to_str().unwrap()], size);
            let (_, milliseconds) = run.exit().await;
            run.rest(SILENCE).await;
            run.terminal.release();
            let (meant, shown) = (
                screen_of(&pieces.concat(), size),
                screen_of(&run.text(), size),
            );
            let rows = || meant.iter().zip(&shown).enumerate();
            let texts: Vec<_> = rows()
                .filter(|(_, (one, other))| one.0 != other.0)
                .collect();
            let colors = rows().filter(|(_, (one, other))| one.0 == other.0 && one.1 != other.1);
            let sent: usize = pieces.iter().map(String::len).sum();
            writeln!(
                report,
                "| {name} | {} of {} | {} | {} of {sent} bytes | {milliseconds:.0} |",
                texts.len(),
                size.1,
                colors.count(),
                run.printed.len()
            )
            .unwrap();
            for (row, (meant, shown)) in texts.iter().take(3) {
                writeln!(
                    report,
                    "<!-- row {row}: meant {:?}, shown {:?} -->",
                    meant.0, shown.0
                )
                .unwrap();
            }
        }
    }

    async fn codes(folder: &Path, report: &mut String) {
        let mut run = Run::copy(&["codes"], (120, 40));
        run.exit().await;
        run.rest(SILENCE).await;
        run.terminal.release();
        let printed = run.text();
        report.push_str("\n| Printed by the agent | |\n|---|---|\n");
        for (index, (name, code)) in PRINTED.iter().enumerate() {
            let found = if printed.contains(&format!("<{index}>{code}</{index}>")) {
                "as sent"
            } else if printed.contains(code) {
                "there, among other codes"
            } else {
                "not as sent"
            };
            write!(report, "| {name} | {found}").unwrap();
            if found == "not as sent" {
                let after = printed
                    .split(&format!("<{index}>"))
                    .nth(1)
                    .unwrap_or_default();
                let shown: String = after.chars().take(60).collect();
                write!(report, ": `{}`", shown.escape_debug()).unwrap();
            }
            report.push_str(" |\n");
        }

        let answers_file = folder.join("answers");
        let mut run = Run::copy(&["ask", answers_file.to_str().unwrap()], (120, 40));
        run.exit().await;
        run.terminal.release();
        let answers: Vec<String> =
            serde_json::from_slice(&fs::read(answers_file).unwrap()).unwrap();
        report.push_str(
            "\n| Asked by the agent, with no window | The console's answer |\n|---|---|\n",
        );
        for ((name, _), answer) in ASKED.iter().zip(answers) {
            writeln!(report, "| {name} | `{}` |", answer.escape_debug()).unwrap();
        }

        let heard_file = folder.join("heard");
        let mut run = Run::copy(&["hear", heard_file.to_str().unwrap()], (120, 40));
        run.until("READY").await;
        for (_, code) in TYPED {
            run.terminal.write(&format!("{code}|")).unwrap();
            tokio::time::sleep(Duration::from_millis(60)).await;
        }
        run.terminal.write(LAST_TYPED).unwrap();
        run.exit().await;
        run.terminal.release();
        let heard = fs::read(heard_file).unwrap();
        let heard = String::from_utf8_lossy(&heard);
        report.push_str("\n| Sent to the agent | |\n|---|---|\n");
        for ((name, code), heard) in TYPED.iter().zip(heard.split('|')) {
            if heard == *code {
                writeln!(report, "| {name} | as sent |").unwrap();
            } else {
                writeln!(report, "| {name} | `{}` |", heard.escape_debug()).unwrap();
            }
        }
    }

    async fn ends(folder: &Path, report: &mut String) {
        let this = this_program();
        let file = |name: &str| folder.join(name).display().to_string();
        report.push('\n');

        let note = file("closed");
        let mut run = Run::start("cmd.exe", &["/c", &this, "on-close", &note], (100, 30));
        run.until("READY").await;
        run.from = Instant::now();
        run.terminal.kill().unwrap();
        let (_, told) = run.exit().await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        let note = fs::read_to_string(note).unwrap_or_else(|_| "never asked".to_owned());
        writeln!(
            report,
            "- A program whose console is closed: {note}. Its shell's end was told after {told:.0} ms."
        )
        .unwrap();

        let counted = file("left");
        let line = format!("start /b {this} count {counted} 2500");
        let mut run = Run::start("cmd.exe", &["/c", &line], (100, 30));
        let (_, told) = run.exit().await;
        let ended_too = run.rest(Duration::from_secs(4)).await;
        let went_on = run.text().contains("COUNTED");
        writeln!(
            report,
            "- A shell that ends while a program of it goes on: told after {told:.0} ms. The program went on to its end: {went_on}. \
             The console ended after it: {ended_too}."
        )
        .unwrap();
        run.terminal.release();

        let counted = file("killed");
        let mut run = Run::start(
            "cmd.exe",
            &["/c", &this, "count", &counted, "20000"],
            (100, 30),
        );
        while !Path::new(&counted).exists() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        run.from = Instant::now();
        run.terminal.kill().unwrap();
        let (_, told) = run.exit().await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        let first = fs::read_to_string(&counted).unwrap();
        tokio::time::sleep(Duration::from_millis(500)).await;
        let is_gone = fs::read_to_string(&counted).unwrap() == first;
        writeln!(
            report,
            "- A kill: told after {told:.0} ms. What ran in it is gone half a second later: {is_gone}."
        )
        .unwrap();

        let mut run = Run::start("cmd.exe", &["/c", "exit 3"], (100, 30));
        let (code, _) = run.exit().await;
        writeln!(report, "- `exit 3` is told as {code}.").unwrap();
        run.terminal.release();

        let mut run = Run::copy(&["flood"], (100, 30));
        for step in 0..30 {
            let (columns, rows) = if step % 2 == 0 { (160, 50) } else { (90, 24) };
            let until = Instant::now() + Duration::from_millis(60);
            while let Ok(Some(chunk)) = timeout(
                until.saturating_duration_since(Instant::now()),
                run.feed.output.recv(),
            )
            .await
            {
                run.printed.extend(chunk);
            }
            run.terminal.resize(columns, rows).unwrap();
        }
        run.terminal.resize(133, 41).unwrap();
        run.exit().await;
        run.rest(SILENCE).await;
        let printed = run.text();
        let last = printed
            .rfind("LAST ")
            .map_or("nothing", |at| &printed[at..]);
        let last = last.split('.').next().unwrap();
        writeln!(
            report,
            "- 31 new sizes in a flood, the last 133x41: the program saw `{last}` lines."
        )
        .unwrap();
        run.terminal.release();
    }

    async fn speed(report: &mut String) {
        let mut firsts = Vec::new();
        for _ in 0..STARTS {
            let mut run = Run::start("cmd.exe", &["/c", "echo here"], (100, 30));
            firsts.push(run.until("here").await);
            run.exit().await;
            run.terminal.release();
        }
        for is_answered in [false, true] {
            let mut run = Run::start("powershell.exe", &["-NoLogo", "-NoProfile"], (120, 30));
            run.terminal.resize(94, 29).unwrap();
            let mut asked = 0;
            while !run.text().contains("PS ") {
                let chunk = timeout(LIMIT, run.feed.output.recv())
                    .await
                    .unwrap()
                    .unwrap();
                run.printed.extend(chunk);
                let questions = run.text().matches("\x1b[6n").count();
                for _ in asked..questions {
                    if is_answered {
                        run.terminal.write("\x1b[1;1R").unwrap();
                    }
                }
                asked = questions;
            }
            let who = if is_answered { "somebody" } else { "nobody" };
            writeln!(
                report,
                "- PowerShell that gets a new size at its start shows its prompt after {:.0} ms. It asked {asked} times where \
                 the cursor is, and {who} answered.",
                run.milliseconds()
            )
            .unwrap();
            run.terminal.kill().unwrap();
        }
        let mut run = Run::copy(&["much"], (120, 40));
        let begun = run.until("colored").await;
        let took = run.until("LAST").await - begun;
        run.exit().await;
        run.terminal.release();
        #[expect(clippy::cast_precision_loss, reason = "20 MB are far below that")]
        let megabytes = SPEED_BYTES as f64 / 1_000_000.0;
        writeln!(
            report,
            "- `cmd.exe` prints its first word {:.0} ms after the start, the middle of {STARTS}. {megabytes:.0} MB of colored text \
             went through at {:.0} MB a second.",
            middle(firsts),
            megabytes / (took / 1000.0)
        )
        .unwrap();
    }

    /// Starts a program as the app starts an agent: a window's size at once, and the line 100 ms after the shell.
    async fn typed_start() -> [f64; 2] {
        let mut run = Run::start("powershell.exe", &["-NoLogo"], (120, 30));
        run.terminal.resize(94, 29).unwrap();
        let types_at = Instant::now() + Duration::from_millis(100);
        let (mut asked, mut is_typed, mut first) = (0, false, None);
        // What PowerShell shows of the line has the mark in it, and what the program prints has not.
        while !run.text().contains("DREW") {
            let until = if is_typed {
                Instant::now() + LIMIT
            } else {
                types_at
            };
            let wait = until.saturating_duration_since(Instant::now());
            if let Ok(chunk) = timeout(wait, run.feed.output.recv()).await {
                run.printed.extend(chunk.unwrap());
                first.get_or_insert(run.milliseconds());
            } else {
                assert!(!is_typed, "nothing came: {}", run.text());
                run.terminal.write("clear; cmd /c echo DR^EW\r").unwrap();
                is_typed = true;
            }
            let questions = run.text().matches("\x1b[6n").count();
            for _ in asked..questions {
                run.terminal.write("\x1b[1;1R").unwrap();
            }
            asked = questions;
        }
        let drew = run.milliseconds();
        run.terminal.kill().unwrap();
        [first.unwrap(), drew]
    }

    fn time_a_start(data: &Path, console: &str, times: &Path) {
        let guard = RunGuard::new(data).unwrap();
        if let Err(error) = PreviewJob::here(&guard) {
            println!("Type this in a terminal of a preview: {error}");
            return;
        }
        Fence::enter(&guard);
        let name = if console == "built-in" {
            "built-in"
        } else {
            use_newer_console(Path::new(console)).unwrap();
            "newer"
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let [first, drew] = LocalSet::new().block_on(&runtime, typed_start());
        let mut times = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(times)
            .unwrap();
        writeln!(times, "{name} first {first:.0} drew {drew:.0}").unwrap();
    }

    fn prove([data, console, checkout, report_file]: [&Path; 4]) {
        let guard = RunGuard::new(data).unwrap();
        if let Err(error) = PreviewJob::here(&guard) {
            println!("Type this in a terminal of a preview: {error}");
            return;
        }
        Fence::enter(&guard);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let mut report = String::new();
        for (name, is_newer) in [("The built-in console", false), ("The newer console", true)] {
            if is_newer {
                use_newer_console(console).unwrap();
            }
            println!("{name}");
            writeln!(report, "\n## {name}\n").unwrap();
            let folder = tempfile::tempdir().unwrap();
            LocalSet::new().block_on(&runtime, async {
                recordings(checkout, &mut report).await;
                println!("  recordings");
                codes(folder.path(), &mut report).await;
                println!("  codes");
                ends(folder.path(), &mut report).await;
                println!("  ends");
                speed(&mut report).await;
            });
            fs::write(report_file, &report).unwrap();
        }
        println!("PROVED");
    }
}
