mod agents;
mod connectors;
mod local;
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
struct BackedUp(Mutex<HashSet<PathBuf>>);

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct MemoryFile {
    path: String,
    content: String,
}

#[tauri::command]
fn read_memory() -> Result<MemoryFile, String> {
    let content = memory::read_memory().map_err(|e| format!("Could not read memory.md: {e}"))?;
    Ok(MemoryFile {
        path: memory::memory_path().display().to_string(),
        content,
    })
}

#[tauri::command]
fn save_memory(content: String) -> Result<(), String> {
    memory::write_memory(&content).map_err(|e| format!("Could not save memory.md: {e}"))
}

fn do_sync(state: &BackedUp) -> Result<Vec<memory::SyncResult>, String> {
    let content = memory::read_memory().map_err(|e| format!("Could not read memory.md: {e}"))?;
    if content.trim() == memory::TEMPLATE.trim() {
        // Don't copy a page of blanks into every agent.
        return Err("Fill in memory.md before syncing it.".into());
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
    on_event: Channel<tasks::TaskEvent>,
) -> Result<(), String> {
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
            None => (PathBuf::from(cwd), None),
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
        };
        runs.start_local(run_id, req, move |event| {
            let _ = on_event.send(event);
        });
        return Ok(());
    }
    // Agents read memory from their own files, so make sure those are current.
    // A memory.md that is still the blank template simply isn't synced.
    let _ = do_sync(&backed_up);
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
        None => (PathBuf::from(cwd), connectors::entries_for(&agent)),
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
    };
    runs.start(req, move |event| {
        let _ = on_event.send(event);
    })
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
            list_spaces,
            create_space,
            update_space,
            delete_space,
            read_space_doc,
            save_space_doc,
            space_folder,
            save_conversation,
            list_conversations
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
