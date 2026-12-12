use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, BufReader, Write},
    path::Path,
    process::{Child, Command, Stdio},
    thread,
};

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Spectrum {
    pub input: Vec<u8>,
    pub output: Vec<u8>,
    pub bin_hz: f32,
}

pub enum Event {
    Audio(Spectrum),
    Message(Value),
    Closed,
}

// EOF closes the other end, whether the UI or the service host started first.
pub struct Engine(Option<Box<dyn Write>>);
impl Engine {
    pub fn spawn() -> io::Result<(Self, async_channel::Receiver<Event>)> {
        if Self::packaged() {
            return Ok(Self::connect(io::stdin(), io::stdout(), None));
        }
        let data = std::env::var_os("FAI_DATA_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| {
                std::env::home_dir()
                    .expect("home folder")
                    .join("Library/Application Support/future-of-ai-interface-native")
            });
        Self::start(&data)
    }
    pub fn packaged() -> bool {
        std::env::args_os()
            .nth(1)
            .is_some_and(|s| s == "--gpui-window")
    }
    fn start(data: &Path) -> io::Result<(Self, async_channel::Receiver<Event>)> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        std::fs::create_dir_all(data)?;
        let mut child = Command::new(
            root.join("node_modules/electron/dist/Electron.app/Contents/MacOS/Electron"),
        )
        .current_dir(root)
        .args([".", "--gpui-engine"])
        .env("FAI_DATA_DIR", data)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
        Ok(Self::connect(
            child.stdout.take().unwrap(),
            child.stdin.take().unwrap(),
            Some(child),
        ))
    }
    fn connect(
        input: impl io::Read + Send + 'static,
        output: impl Write + 'static,
        child: Option<Child>,
    ) -> (Self, async_channel::Receiver<Event>) {
        let reader = BufReader::new(input);
        let (tx, rx) = async_channel::bounded(96);
        thread::spawn(move || {
            for line in reader.lines().map_while(Result::ok) {
                let Some(data) = line.strip_prefix("fai:") else {
                    continue;
                };
                let Ok(msg) = serde_json::from_str::<Value>(data) else {
                    continue;
                };
                let event = if msg["_tag"] == "Spectrum" {
                    let Ok(audio) = serde_json::from_value(msg) else {
                        continue;
                    };
                    Event::Audio(audio)
                } else {
                    Event::Message(msg)
                };
                if tx.send_blocking(event).is_err() {
                    break;
                }
            }
            let _ = tx.send_blocking(Event::Closed);
            if let Some(mut child) = child {
                let _ = child.wait();
            }
        });
        (Self(Some(Box::new(output))), rx)
    }
    #[cfg(feature = "snapshots")]
    pub fn offline() -> Self {
        Self(None)
    }
    pub fn send(&mut self, name: &str, payload: Value) {
        if let Some(stdin) = self.0.as_mut() {
            let mut request = json!({"name":name});
            if !payload.is_null() {
                request["payload"] = payload;
            }
            if writeln!(stdin, "fai:{request}").is_err() {
                self.0 = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // Run explicitly after pnpm build. This opens a real worker and its SQLite
    // store in a unique folder, without opening the microphone or running a task.
    #[test]
    #[ignore = "requires the macOS worker built by pnpm build"]
    fn worker_roundtrip() {
        let path = std::env::temp_dir().join(format!(
            "fai-gpui-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let (mut engine, rx) = Engine::start(&path).unwrap();
        let receive = |tag: &str| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
            loop {
                assert!(std::time::Instant::now() < deadline, "no {tag} from worker");
                match rx.try_recv() {
                    Ok(Event::Message(v)) if v["_tag"] == tag => break v,
                    Ok(Event::Closed) => panic!("unexpected worker shutdown"),
                    _ => std::thread::sleep(std::time::Duration::from_millis(20)),
                }
            }
        };
        receive("Ready");
        engine.send("threads.list", Value::Null);
        assert_eq!(receive("Reply")["value"], json!([]));
        engine.send("threads.get", json!({"id":"missing-thread"}));
        let reply = receive("Reply");
        assert_eq!(reply["request"]["id"], "missing-thread");
        assert!(reply["value"].is_null());
        engine.send("settings.update", json!({"voiceModel":"native-test"}));
        assert_eq!(receive("Reply")["value"]["voiceModel"], "native-test");
        engine.send("settings.get", Value::Null);
        let settings = receive("Reply");
        assert_eq!(settings["value"]["voiceModel"], "native-test");
        assert!(settings["value"].get("openAiKey").is_none());
        drop(engine);
        for _ in 0..250 {
            if rx.is_closed() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(
            rx.is_closed(),
            "worker still running after parent closed the pipe"
        );
        std::fs::remove_dir_all(path).unwrap();
    }
}
