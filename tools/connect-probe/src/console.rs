//! Lines typed into the console, read on one background thread so a prompt
//! can be abandoned (Ctrl+C during probe 2's restart prompt) without leaving
//! a blocked `read_line` holding stdin for the next prompt.

use std::sync::OnceLock;

use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};
use tokio::sync::Mutex;

static LINES: OnceLock<Mutex<UnboundedReceiver<String>>> = OnceLock::new();

fn lines() -> &'static Mutex<UnboundedReceiver<String>> {
    LINES.get_or_init(|| {
        let (tx, rx) = unbounded_channel();
        std::thread::spawn(move || {
            let stdin = std::io::stdin();
            loop {
                let mut line = String::new();
                match stdin.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        if tx.send(line).is_err() {
                            break;
                        }
                    }
                }
            }
        });
        Mutex::new(rx)
    })
}

/// The next line typed (without its line ending), or `None` once stdin has
/// closed. Cancel-safe: dropping the future loses no line.
pub async fn read_line() -> Option<String> {
    let mut rx = lines().lock().await;
    rx.recv()
        .await
        .map(|l| l.trim_end_matches(['\r', '\n']).to_string())
}
