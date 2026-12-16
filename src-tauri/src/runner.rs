//! Starts agent CLIs, streams their events to the UI and stops them on request.

use crate::tasks::{self, TaskEvent};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

#[derive(Default, Clone)]
pub struct Runs {
    children: Arc<Mutex<HashMap<String, Child>>>,
    stopped: Arc<Mutex<HashSet<String>>>,
    /// Runs on a local model, which Hearth drives itself: Stop sets the flag.
    local: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
}

pub struct Request {
    pub run_id: String,
    pub agent: String,
    pub prompt: String,
    pub cwd: PathBuf,
    pub allow_edits: bool,
    pub resume: Option<String>,
    /// Hearth connector entries switched on for this agent.
    pub connectors: Vec<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// Pictures and videos attached to this turn, already checked.
    pub attachments: Vec<(PathBuf, crate::media::Kind)>,
}

impl Runs {
    /// Starts the run and returns at once; events arrive through `emit`.
    pub fn start<F>(&self, req: Request, emit: F) -> Result<(), String>
    where
        F: Fn(TaskEvent) + Send + Sync + 'static,
    {
        let Some(mut inv) = tasks::invocation(
            &req.agent,
            req.allow_edits,
            req.resume.as_deref(),
            &req.connectors,
            req.model.as_deref(),
            req.effort.as_deref(),
        ) else {
            return Err(format!("Unknown agent: {}", req.agent));
        };
        tasks::attach(&req.agent, &mut inv, &req.attachments);
        let command = match req.agent.as_str() {
            "claude" => "claude",
            "codex" => "codex",
            "gemini" => "gemini",
            _ => "muse",
        };
        let Some(bin) = crate::agents::find_command(command) else {
            emit(TaskEvent::Failed {
                kind: "not_installed".into(),
                message: format!("`{command}` isn't installed on this Mac."),
            });
            return Ok(());
        };
        std::fs::create_dir_all(&req.cwd)
            .map_err(|e| format!("Could not open the folder {}: {e}", req.cwd.display()))?;
        for (path, text) in &inv.files {
            crate::memory::write_atomic(path, text)
                .map_err(|e| format!("Could not write {}: {e}", path.display()))?;
        }

        // Its own process group, so Stop also ends the tools and commands it started.
        let mut child = Command::new(bin)
            .process_group(0)
            .args(&inv.args)
            .current_dir(&req.cwd)
            .env("PATH", crate::agents::path_env())
            .envs(inv.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Could not start {command}: {e}"))?;

        // Write the prompt and close stdin so the agent knows it has all of it.
        if let Some(mut stdin) = child.stdin.take() {
            let prompt = req.prompt.clone();
            thread::spawn(move || {
                let _ = stdin.write_all(prompt.as_bytes());
            });
        }
        let stdout = child.stdout.take().expect("stdout is piped");
        let stderr = child.stderr.take().expect("stderr is piped");
        self.children
            .lock()
            .unwrap()
            .insert(req.run_id.clone(), child);

        // Keep the end of stderr: it explains failures the JSON stream doesn't.
        let tail = Arc::new(Mutex::new(VecDeque::<String>::new()));
        let tail_w = tail.clone();
        let err_thread = thread::spawn(move || {
            let mut buf = String::new();
            let _ = BufReader::new(stderr).read_to_string(&mut buf);
            let mut t = tail_w.lock().unwrap();
            for line in buf.lines().filter(|l| !l.trim().is_empty()) {
                t.push_back(line.to_string());
                if t.len() > 20 {
                    t.pop_front();
                }
            }
        });

        let runs = self.clone();
        thread::spawn(move || {
            let mut finished = false;
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                for event in (inv.parse)(&line) {
                    // A limit or error ends the run for the UI, even if the CLI prints more.
                    if finished {
                        continue;
                    }
                    finished = matches!(event, TaskEvent::Done { .. } | TaskEvent::Failed { .. });
                    emit(event);
                }
            }
            let _ = err_thread.join();
            let status = runs
                .children
                .lock()
                .unwrap()
                .remove(&req.run_id)
                .and_then(|mut c| c.wait().ok());
            let was_stopped = runs.stopped.lock().unwrap().remove(&req.run_id);
            if finished {
                return;
            }
            if was_stopped {
                emit(TaskEvent::Failed {
                    kind: "stopped".into(),
                    message: "Stopped.".into(),
                });
            } else if status.map(|s| s.success()).unwrap_or(false) {
                emit(TaskEvent::Done { cost_usd: None });
            } else {
                let text = tail
                    .lock()
                    .unwrap()
                    .iter()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("\n");
                // Prefer the lines that say what went wrong over warnings.
                let msg = text
                    .lines()
                    .rev()
                    .find(|l| l.to_lowercase().contains("error"))
                    .map(str::to_string)
                    .unwrap_or_else(|| {
                        if text.is_empty() {
                            format!("{command} stopped unexpectedly.")
                        } else {
                            text.clone()
                        }
                    });
                let kind = tasks::classify(&text);
                emit(TaskEvent::Failed {
                    kind: kind.into(),
                    message: msg.trim_start_matches("ERROR:").trim().to_string(),
                });
            }
        });
        Ok(())
    }

    /// Runs a task on a local model through Ollama, on its own thread.
    pub fn start_local<F>(&self, run_id: String, req: crate::local::Request, emit: F)
    where
        F: Fn(TaskEvent) + Send + Sync + 'static,
    {
        let cancel = Arc::new(AtomicBool::new(false));
        self.local
            .lock()
            .unwrap()
            .insert(run_id.clone(), cancel.clone());
        let runs = self.clone();
        thread::spawn(move || {
            crate::local::run(req, &cancel, &emit);
            runs.local.lock().unwrap().remove(&run_id);
        });
    }

    pub fn stop(&self, run_id: &str) {
        if let Some(cancel) = self.local.lock().unwrap().get(run_id) {
            cancel.store(true, Ordering::Relaxed);
            return;
        }
        if let Some(child) = self.children.lock().unwrap().get_mut(run_id) {
            self.stopped.lock().unwrap().insert(run_id.to_string());
            let group = format!("-{}", child.id());
            let ended = Command::new("kill")
                .args(["-TERM", "--", &group])
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if !ended {
                let _ = child.kill();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    /// Runs a real agent on your own sign-in. Not part of the normal test run:
    /// `HEARTH_LIVE_AGENT=claude cargo test live_agent -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_agent() {
        let agent = std::env::var("HEARTH_LIVE_AGENT").unwrap_or_else(|_| "claude".into());
        let (tx, rx) = mpsc::channel();
        let runs = Runs::default();
        // HEARTH_LIVE_ATTACH=/path/to/picture.png attaches a file the way the app does.
        let attachments = match std::env::var("HEARTH_LIVE_ATTACH") {
            Ok(p) => {
                let a = crate::media::store_file(std::path::Path::new(&p)).unwrap();
                crate::media::check(&[a.path]).unwrap()
            }
            Err(_) => vec![],
        };
        let prompt = std::env::var("HEARTH_LIVE_PROMPT")
            .unwrap_or_else(|_| "Reply with exactly: hearth ok".into());
        let req = Request {
            run_id: "live".into(),
            prompt: format!("{prompt}{}", crate::media::prompt_note(&agent, &attachments)),
            agent,
            cwd: std::env::temp_dir().join("hearth-live-test"),
            allow_edits: false,
            resume: None,
            connectors: crate::connectors::entries_for(
                &std::env::var("HEARTH_LIVE_AGENT").unwrap_or_else(|_| "claude".into()),
            ),
            model: std::env::var("HEARTH_LIVE_MODEL").ok(),
            effort: std::env::var("HEARTH_LIVE_EFFORT").ok(),
            attachments,
        };
        runs.start(req, move |e| tx.send(e).unwrap()).unwrap();
        let mut text = String::new();
        loop {
            let e = rx
                .recv_timeout(Duration::from_secs(180))
                .expect("the agent took too long");
            println!("{e:?}");
            match e {
                TaskEvent::Text { delta } => text.push_str(&delta),
                TaskEvent::Message { text: t } => text.push_str(&t),
                TaskEvent::Done { .. } | TaskEvent::Failed { .. } => break,
                _ => {}
            }
        }
        println!("ANSWER: {text}");
    }
}
