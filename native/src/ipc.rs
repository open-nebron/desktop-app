use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::Sender;
use std::thread;

const IPC_ADDR: &str = "127.0.0.1:47821";

/// If another instance of nebron-native is already running, forward the nebron:// URL to it
/// and return true so this process can exit immediately.
pub fn forward_deep_link_to_running_instance(url: &str) -> bool {
    let Ok(mut stream) = TcpStream::connect(IPC_ADDR) else {
        return false;
    };
    let payload = url.trim().as_bytes();
    stream.write_all(payload).is_ok()
}

/// Start a tiny localhost IPC listener so browser OAuth callbacks (`nebron:///oauth/callback?...`)
/// arrive directly inside the running native window with zero manual copy/paste.
pub fn start_ipc_listener(tx: Sender<String>, ctx: egui::Context) {
    thread::spawn(move || {
        let Ok(listener) = TcpListener::bind(IPC_ADDR) else {
            return;
        };
        for stream in listener.incoming().flatten() {
            let mut s = stream;
            let mut buf = String::new();
            if s.read_to_string(&mut buf).is_ok() {
                let trimmed = buf.trim().to_string();
                if trimmed.starts_with("nebron://") {
                    let _ = tx.send(trimmed);
                    ctx.request_repaint();
                }
            }
        }
    });
}
