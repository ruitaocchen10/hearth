mod agents;
mod apps;
mod connectors;
mod jobs;
mod local;
mod media;
mod memory;
mod models;
mod runner;
mod spaces;
mod tasks;

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::ipc::Channel;

/// Files backed up during this run of the app, so each is backed up only once.
#[derive(Default)]
pub struct BackedUp(Mutex<HashSet<PathBuf>>);

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct MemoryFile {
    path: String,
    content: String,
    /// Still the starter template, so nothing is copied anywhere yet.
    template: bool,
}

fn is_template(content: &str) -> bool {
    content.trim() == memory::TEMPLATE.trim()
}

#[tauri::command]
fn read_memory() -> Result<MemoryFile, String> {
    let content = memory::read_memory().map_err(|e| format!("Could not read memory.md: {e}"))?;
    Ok(MemoryFile {
        path: memory::memory_path().display().to_string(),
        template: is_template(&content),
        content,
    })
}

/// Saves memory.md and says whether it's still the starter template.
#[tauri::command]
fn save_memory(content: String) -> Result<bool, String> {
    memory::write_memory(&content).map_err(|e| format!("Could not save memory.md: {e}"))?;
    Ok(is_template(&content))
}

fn do_sync(state: &BackedUp) -> Result<Vec<memory::SyncResult>, String> {
    let content = memory::read_memory().map_err(|e| format!("Could not read memory.md: {e}"))?;
    if is_template(&content) {
        // Don't copy a page of blanks into every agent; list where it will go instead.
        return Ok(memory::sync_targets()
            .into_iter()
            .map(|t| memory::SyncResult {
                agent: t.agent,
                path: t.path.display().to_string(),
                status: "skipped".into(),
                detail: Some("Waiting for you to write it".into()),
                backup: None,
                custom: t.custom,
            })
            .collect());
    }
    let mut backed_up = state
        .0
        .lock()
        .map_err(|_| "Sync is busy, try again".to_string())?;
    Ok(memory::sync_all(
        &content,
        &memory::sync_targets(),
        &mut backed_up,
    ))
}

#[tauri::command]
fn sync_memory(state: tauri::State<BackedUp>) -> Result<Vec<memory::SyncResult>, String> {
    do_sync(&state)
}

/// The name on this Mac's account ("Ruitao Chen"), for the profile button;
/// the short login name if there's no full name.
#[tauri::command]
async fn user_name() -> Result<String, String> {
    blocking(|| {
        let full = std::process::Command::new("id")
            .arg("-F")
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|s| !s.is_empty());
        Ok(full.or_else(|| std::env::var("USER").ok()).unwrap_or_default())
    })
    .await
}

/// The agent CLIs, plus Ollama when it's running, as "local".
#[tauri::command]
async fn agent_status() -> Result<Vec<agents::AgentStatus>, String> {
    blocking(|| {
        let mut all = agents::detect();
        let ollama = local::status();
        all.push(agents::AgentStatus {
            id: "local".into(),
            name: "Ollama".into(),
            command: "ollama".into(),
            installed: ollama.running,
            path: Some(ollama.host),
        });
        Ok(all)
    })
    .await
}

#[tauri::command]
async fn local_models() -> Result<local::LocalStatus, String> {
    blocking(|| Ok(local::status())).await
}

/// Where tasks run when no folder is picked.
#[tauri::command]
fn default_workspace() -> String {
    memory::hearth_home()
        .join("workspace")
        .display()
        .to_string()
}

/// Everything needed to start one run of an agent, from the UI or a scheduled job.
pub struct StartRequest {
    pub run_id: String,
    pub agent: String,
    pub prompt: String,
    pub cwd: PathBuf,
    pub allow_edits: bool,
    pub resume: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub space_id: Option<String>,
    pub history: Option<Vec<local::ChatMessage>>,
    /// Paths of pictures and videos attached to this turn, in ~/Hearth/attachments.
    pub attachments: Vec<String>,
}

/// Starts a run and returns at once; its events arrive through `emit`.
pub fn start_task<F>(
    runs: &runner::Runs,
    backed_up: &BackedUp,
    req: StartRequest,
    emit: F,
) -> Result<(), String>
where
    F: Fn(tasks::TaskEvent) + Send + Sync + 'static,
{
    let StartRequest {
        run_id,
        agent,
        prompt,
        cwd,
        allow_edits,
        resume,
        model,
        effort,
        space_id,
        history,
        attachments,
    } = req;
    let attachments = media::check(&attachments)?;
    let prompt = format!("{prompt}{}", media::prompt_note(&agent, &attachments));
    if agent == "local" {
        let (cwd, space) = match space_id.as_deref() {
            Some(id) => {
                let (space, files) = spaces::prepare(id)?;
                let instructions = spaces::read_doc(id, spaces::Doc::Instructions)?;
                let memory = spaces::read_doc(id, spaces::Doc::Memory)?;
                let ctx = local::SpaceContext {
                    block: spaces::block(&space, &instructions, &connectors::names()),
                    memory,
                };
                (files, Some(ctx))
            }
            None => (cwd, None),
        };
        let personal_memory = memory::read_memory()
            .ok()
            .filter(|m| m.trim() != memory::TEMPLATE.trim());
        let req = local::Request {
            model,
            prompt,
            history: history.unwrap_or_default(),
            cwd,
            allow_edits,
            personal_memory,
            space,
            images: local_images(&attachments)?,
        };
        runs.start_local(run_id, req, emit);
        return Ok(());
    }
    // Agents read memory from their own files, so make sure those are current.
    // A memory.md that is still the blank template simply isn't synced.
    let _ = do_sync(backed_up);
    // In a space, the task runs in the space's folder, with its instructions
    // written where the agent reads them, and only the connectors it allows.
    let (cwd, connectors) = match space_id.as_deref() {
        Some(id) => {
            let (space, files) = spaces::prepare(id)?;
            (
                files,
                connectors::entries_for_space(&agent, &space.connectors),
            )
        }
        None => (cwd, connectors::entries_for(&agent)),
    };
    let req = runner::Request {
        connectors,
        model,
        effort,
        run_id,
        agent,
        prompt,
        cwd,
        allow_edits,
        resume,
        attachments,
    };
    runs.start(req, emit)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
fn run_task(
    runs: tauri::State<runner::Runs>,
    backed_up: tauri::State<BackedUp>,
    run_id: String,
    agent: String,
    prompt: String,
    cwd: String,
    allow_edits: bool,
    resume: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    space_id: Option<String>,
    history: Option<Vec<local::ChatMessage>>,
    attachments: Option<Vec<String>>,
    on_event: Channel<tasks::TaskEvent>,
) -> Result<(), String> {
    let req = StartRequest {
        run_id,
        agent,
        prompt,
        cwd: PathBuf::from(cwd),
        allow_edits,
        resume,
        model,
        effort,
        space_id,
        history,
        attachments: attachments.unwrap_or_default(),
    };
    start_task(&runs, &backed_up, req, move |event| {
        let _ = on_event.send(event);
    })
}

/// Ollama takes pictures inline; it can't watch videos, which the note covers.
fn local_images(files: &[(PathBuf, media::Kind)]) -> Result<Vec<String>, String> {
    use base64::Engine;
    files
        .iter()
        .filter(|(_, k)| *k == media::Kind::Image)
        .map(|(p, _)| {
            std::fs::read(p)
                .map(|b| base64::engine::general_purpose::STANDARD.encode(b))
                .map_err(|e| format!("Could not read {}: {e}", p.display()))
        })
        .collect()
}

/// Copies a picture or video you dropped or picked into Hearth's attachments.
#[tauri::command]
async fn add_attachment(path: String) -> Result<media::Attachment, String> {
    blocking(move || media::store_file(std::path::Path::new(&path))).await
}

/// Saves a pasted picture. The bytes come as the request body and the file
/// name, URI-encoded, in the `x-name` header.
#[tauri::command]
async fn add_attachment_bytes(request: tauri::ipc::Request<'_>) -> Result<media::Attachment, String> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("Expected the file's bytes.".into());
    };
    let name = request
        .headers()
        .get("x-name")
        .and_then(|v| v.to_str().ok())
        .map(percent_decode)
        .unwrap_or_else(|| "pasted.png".into());
    let bytes = bytes.clone();
    blocking(move || media::store_bytes(&name, &bytes)).await
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or(""), 16)
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The pictures and videos an answer mentions that exist on this Mac, as full
/// paths. Each is opened to the window, so it can be shown, and nothing else is.
#[tauri::command]
async fn find_media(
    app: tauri::AppHandle,
    cwd: String,
    candidates: Vec<String>,
) -> Result<Vec<String>, String> {
    use tauri::Manager;
    let found = blocking(move || Ok(media::find(std::path::Path::new(&cwd), &candidates))).await?;
    let scope = app.asset_protocol_scope();
    Ok(found
        .into_iter()
        .filter(|p| scope.allow_file(p).is_ok())
        .map(|p| p.display().to_string())
        .collect())
}

/// Connector work runs off the main thread: it waits on the network and the browser.
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn list_models() -> Result<models::Catalog, String> {
    blocking(|| Ok(models::catalog())).await
}

#[tauri::command]
async fn list_connectors() -> Result<Vec<connectors::ConnectorView>, String> {
    blocking(connectors::list).await
}

#[tauri::command]
async fn add_connector(name: String, url: String) -> Result<connectors::Connector, String> {
    blocking(move || connectors::add(&name, &url)).await
}

#[tauri::command]
async fn sign_in_connector(id: String) -> Result<(), String> {
    blocking(move || connectors::sign_in(&id)).await
}

#[tauri::command]
async fn set_connector_agent(id: String, agent: String, on: bool) -> Result<(), String> {
    blocking(move || connectors::set_agent(&id, &agent, on)).await
}

#[tauri::command]
async fn remove_connector(id: String) -> Result<(), String> {
    blocking(move || connectors::remove(&id)).await
}

/// Apps that reach the personal context over MCP: Cursor, Claude Desktop, Windsurf, VS Code.
#[tauri::command]
async fn list_apps() -> Result<Vec<apps::AppView>, String> {
    blocking(|| Ok(apps::list())).await
}

#[tauri::command]
async fn set_app_context(id: String, on: bool) -> Result<(), String> {
    blocking(move || apps::set_context(&id, on)).await
}

/// Adds a file the personal context is copied into, and copies it there now.
#[tauri::command]
fn add_context_file(
    state: tauri::State<BackedUp>,
    path: String,
) -> Result<Vec<memory::SyncResult>, String> {
    memory::add_custom_file(&path)?;
    do_sync(&state)
}

#[tauri::command]
fn remove_context_file(path: String) -> Result<(), String> {
    memory::remove_custom_file(&path)
}

#[tauri::command]
fn list_spaces() -> Vec<spaces::Space> {
    spaces::list()
}

#[tauri::command]
fn create_space(name: String) -> Result<spaces::Space, String> {
    spaces::create(&name)
}

#[tauri::command]
fn update_space(space: spaces::Space) -> Result<spaces::Space, String> {
    spaces::update(space)
}

#[tauri::command]
fn delete_space(id: String) -> Result<(), String> {
    spaces::delete(&id)
}

#[tauri::command]
fn read_space_doc(id: String, doc: spaces::Doc) -> Result<String, String> {
    spaces::read_doc(&id, doc)
}

#[tauri::command]
fn save_space_doc(id: String, doc: spaces::Doc, content: String) -> Result<(), String> {
    spaces::write_doc(&id, doc, &content)
}

#[tauri::command]
fn space_folder(id: String) -> Result<String, String> {
    spaces::files_dir(&id).map(|p| p.display().to_string())
}

#[tauri::command]
fn save_conversation(
    space_id: Option<String>,
    conversation: serde_json::Value,
) -> Result<(), String> {
    spaces::save_conversation(space_id.as_deref(), &conversation)
}

#[tauri::command]
fn list_conversations() -> Vec<serde_json::Value> {
    spaces::list_conversations()
}

/// Each job's last run and next time, for a space's page.
#[tauri::command]
fn job_status(space_id: String) -> Result<Vec<jobs::JobView>, String> {
    jobs::status(&space_id)
}

/// Runs a job now, outside its schedule. Returns the conversation's id.
#[tauri::command]
fn run_job_now(app: tauri::AppHandle, space_id: String, job_id: String) -> Result<String, String> {
    jobs::start(&app, &space_id, &job_id, None)
}

#[tauri::command]
fn stop_task(runs: tauri::State<runner::Runs>, run_id: String) {
    runs.stop(&run_id);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    agents::warm_up();
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(BackedUp::default())
        .manage(runner::Runs::default())
        .invoke_handler(tauri::generate_handler![
            read_memory,
            save_memory,
            sync_memory,
            agent_status,
            user_name,
            default_workspace,
            run_task,
            stop_task,
            list_models,
            local_models,
            list_connectors,
            add_connector,
            sign_in_connector,
            set_connector_agent,
            remove_connector,
            list_apps,
            set_app_context,
            add_context_file,
            remove_context_file,
            list_spaces,
            create_space,
            update_space,
            delete_space,
            read_space_doc,
            save_space_doc,
            space_folder,
            save_conversation,
            list_conversations,
            job_status,
            run_job_now,
            add_attachment,
            add_attachment_bytes,
            find_media
        ])
        .setup(|app| {
            use tauri::Manager;
            // Attachments are shown in the thread; other files only once an answer names them.
            let dir = media::attachments_dir();
            let _ = std::fs::create_dir_all(&dir);
            let _ = app.asset_protocol_scope().allow_directory(&dir, true);
            jobs::start_scheduler(app.handle().clone());
            Ok(())
        })
        // Closing the window keeps Hearth running, so scheduled jobs still run;
        // Quit (⌘Q) ends it. Clicking the Dock icon brings the window back.
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| {
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = event {
                use tauri::Manager;
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.show();
                    let _ = w.set_focus();
                }
            }
            #[cfg(not(target_os = "macos"))]
            let _ = (app, event);
        });
}
