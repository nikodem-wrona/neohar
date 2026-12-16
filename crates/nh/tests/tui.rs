//! The demo of slice 3, on one machine: `nh tui` in a pseudo terminal (driven by `python3`)
//! makes a task with the form and shows it `COMPLETED` with its result.

#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use common::{NH, Setup, script};

const FAKE_CLAUDE: &str = r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo "2.1.0 (Claude Code)"; exit 0; fi
cat > /dev/null
echo '{"type":"system","subtype":"init","session_id":"sess-tui"}'
sleep 1
echo "hello" > HELLO
echo '{"type":"result","subtype":"success","is_error":false,"result":"Wrote HELLO.","num_turns":1}'
"#;

/// Runs `nh tui` in a pseudo terminal of 120 x 30, sends the keys of a new task, waits for
/// `COMPLETED`, quits, and prints the screen text without escape codes.
const DRIVER: &str = r#"
import fcntl, os, pty, re, select, struct, sys, termios, time
nh = sys.argv[1]
pid, fd = pty.fork()
if pid == 0:
    os.environ["TERM"] = "xterm-256color"
    os.execv(nh, [nh, "tui"])
fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 30, 120, 0, 0))
out = b""
def text():
    return re.sub(rb"\x1b\[[0-9;?]*[a-zA-Z]", b" ", out).decode(errors="replace")
def read_until(needle, seconds):
    global out
    end = time.time() + seconds
    while time.time() < end:
        r, _, _ = select.select([fd], [], [], 0.1)
        if r:
            try:
                out += os.read(fd, 65536)
            except OSError:
                break
        if needle in text():
            return True
    return False
assert read_until("mac-1", 20), text()
time.sleep(0.5)
for keys in [b"n", b"neohar", b"\t", b"\t", b"\t", b"Write HELLO", b"\r"]:
    os.write(fd, keys)
    time.sleep(0.2)
ok = read_until("Wrote HELLO.", 30)
os.write(fd, b"q")
time.sleep(0.3)
os.write(fd, b"q")
read_until("never", 2)
_, status = os.waitpid(pid, 0)
print(text())
print("EXIT", os.waitstatus_to_exitcode(status), "OK" if ok else "MISSING")
"#;

#[tokio::test(flavor = "multi_thread")]
async fn the_tui_makes_a_task() {
    let setup = Setup::new(FAKE_CLAUDE);
    let mut server = setup.spawn("server");
    let mut node = setup.spawn("node");
    setup.wait_for_server().await;
    setup.wait_online().await;

    let driver = script(setup.dir.path(), "driver.py", DRIVER);
    let output = tokio::time::timeout(
        Duration::from_secs(90),
        tokio::process::Command::new("python3")
            .arg("-I")
            .arg(&driver)
            .arg(NH)
            .env("NEOHAR_CONFIG_DIR", setup.dir.path().join("config"))
            .env("NEOHAR_DATA_DIR", setup.dir.path().join("data"))
            .kill_on_drop(true)
            .output(),
    )
    .await
    .unwrap()
    .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    eprintln!("{}", String::from_utf8_lossy(&output.stderr));
    assert!(
        text.contains("EXIT 0 OK"),
        "the TUI did not show the result:\n{text}"
    );
    for needle in ["COMPLETED", "Write HELLO", "Changed files"] {
        assert!(text.contains(needle), "no {needle:?} in:\n{text}");
    }
    assert!(setup.project().join("HELLO").exists());

    server.kill().await.unwrap();
    node.kill().await.unwrap();
}
