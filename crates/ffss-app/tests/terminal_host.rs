//! The shell of a Terminal pane in a Flatpak runs on the system, in a
//! session of its own that takes the pane's terminal as its controlling
//! one, as `flatpak-spawn --host` has it. A small Python program does the
//! same here: it is refused the terminal while the program the pane
//! started holds it, and given it once ffss has let go
//! (`ffss_core::host::LET_GO`).

#![cfg(target_os = "linux")]

use ffss_term::{Said, Screen, Session, Start};

/// Runs `program` with `args` on a terminal, and gives what it wrote
/// once it ended, and how it ended.
fn run(program: &str, args: &[&str]) -> (String, Said) {
    let start = Start {
        program: Some((
            program.into(),
            args.iter().map(|a| (*a).to_owned()).collect(),
        )),
        ..Start::default()
    };
    let mut session = Session::start(start, || {}).unwrap();
    let mut screen = Screen::default();
    for _ in 0..500 {
        let said = session.poll();
        if let Some(ended) = said.into_iter().find(|s| matches!(s, Said::Ended(_))) {
            std::thread::sleep(std::time::Duration::from_millis(20));
            session.screen(&mut screen);
            return (screen.text(), ended);
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    session.screen(&mut screen);
    panic!("never ended. The screen:\n{}", screen.text());
}

/// What `flatpak-session-helper` does with the shell on the system: a
/// session of its own, which asks for the terminal as its controlling
/// one (TIOCSCTTY without stealing it), then a program that needs it.
const SHELL_ON_THE_SYSTEM: &str = "
import fcntl, os, sys, termios
child = os.fork()
if child == 0:
    os.setsid()
    fcntl.ioctl(0, termios.TIOCSCTTY, 0)
    os.close(os.open('/dev/tty', os.O_RDWR))
    print('has-a-terminal')
    sys.exit(0)
sys.exit(os.waitstatus_to_exitcode(os.waitpid(child, 0)[1]))
";

fn has_python() -> bool {
    std::process::Command::new("python3")
        .arg("--version")
        .output()
        .is_ok_and(|out| out.status.success())
}

#[test]
fn a_shell_in_a_session_of_its_own_gets_the_terminal_once_ffss_lets_go() {
    if !has_python() {
        return;
    }
    // Without letting go, as the pane started flatpak-spawn before: the
    // terminal is refused (EPERM), as the user's fish was.
    let (text, ended) = run("python3", &["-I", "-c", SHELL_ON_THE_SYSTEM]);
    assert!(text.contains("PermissionError"), "{text}");
    assert_ne!(ended, Said::Ended(Some(0)), "{text}");

    // With ffss in front, which lets go and becomes the program.
    let args = [
        ffss_core::host::LET_GO,
        "python3",
        "-I",
        "-c",
        SHELL_ON_THE_SYSTEM,
    ];
    let (text, ended) = run(env!("CARGO_BIN_EXE_ffss-app"), &args);
    assert_eq!(text, "has-a-terminal");
    assert_eq!(ended, Said::Ended(Some(0)));
}

#[test]
fn a_program_that_cannot_be_started_ends_the_terminal_with_a_word() {
    let me = env!("CARGO_BIN_EXE_ffss-app");
    let (text, ended) = run(me, &[ffss_core::host::LET_GO, "/no/such/program"]);
    assert!(
        text.contains("/no/such/program could not be started"),
        "{text}"
    );
    assert_eq!(ended, Said::Ended(Some(127)));
}
