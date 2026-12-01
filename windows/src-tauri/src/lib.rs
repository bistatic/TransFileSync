use filetrans_core::{
    ChatHandler, DirProgress, Friend, FriendHandler, Node, Progress, RecvHandler, SendReport,
    TicketSyncHandler,
};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, State, WindowEvent,
};

static LOG_BUF: OnceLock<Mutex<Vec<String>>> = OnceLock::new();

fn init_logger() {
    LOG_BUF.get_or_init(|| Mutex::new(Vec::new()));
    struct BufLogger;
    impl log::Log for BufLogger {
        fn enabled(&self, _metadata: &log::Metadata) -> bool { true }
        fn log(&self, record: &log::Record) {
            match record.level() {
                log::Level::Error | log::Level::Warn | log::Level::Info => {}
                _ => return,
            }
            if let Some(buf) = LOG_BUF.get() {
                if let Ok(mut v) = buf.lock() {
                    let msg = format!("[{}] {}", record.level(), record.args());
                    v.push(msg);
                    if v.len() > 500 {
                        v.drain(0..400);
                    }
                }
            }
            eprintln!("[{}] {}", record.level(), record.args());
        }
        fn flush(&self) {}
    }
    let _ = log::set_logger(&BufLogger).map(|()| log::set_max_level(log::LevelFilter::Info));
}

#[tauri::command]
fn poll_logs() -> Vec<String> {
    if let Some(buf) = LOG_BUF.get() {
        if let Ok(mut v) = buf.lock() {
            let out = v.clone();
            v.clear();
            return out;
        }
    }
    vec![]
}

struct AppState {
    node: tokio::sync::Mutex<Option<Node>>,
}

#[derive(serde::Serialize, serde::Deserialize, Default, Clone)]
struct AppConfig {
    outdir: Option<String>,
    nickname: Option<String>,
    shared_dir: Option<String>,
    is_sharing: Option<bool>,
}

fn config_path(app: &AppHandle) -> PathBuf {
    let dir = app.path().app_config_dir().unwrap_or_else(|_| PathBuf::from("."));
    std::fs::create_dir_all(&dir).ok();
    dir.join("filetrans-config.json")
}

fn load_config(app: &AppHandle) -> AppConfig {
    let path = config_path(app);
    std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_config(app: &AppHandle, cfg: &AppConfig) {
    let path = config_path(app);
    if let Ok(json) = serde_json::to_string_pretty(cfg) {
        let _ = std::fs::write(&path, json);
    }
}

struct EventRecv {
    app: AppHandle,
}

impl RecvHandler for EventRecv {
    fn on_start(&self, name: &str, size: u64) {
        let _ = self.app
            .emit("recv-start", serde_json::json!({ "name": name, "size": size }));
    }
    fn on_progress(&self, name: &str, received: u64, total: u64) {
        let _ = self.app.emit(
            "recv-progress",
            serde_json::json!({ "name": name, "received": received, "total": total }),
        );
    }
    fn on_done(&self, name: &str, size: u64, saved_path: &str) {
        let _ = self.app.emit(
            "recv-done",
            serde_json::json!({ "name": name, "size": size, "path": saved_path }),
        );
    }
}

struct SendProgress {
    app: AppHandle,
}

impl Progress for SendProgress {
    fn on_progress(&self, sent: u64, total: u64) {
        let _ = self.app.emit(
            "send-progress",
            serde_json::json!({ "sent": sent, "total": total }),
        );
    }
}

struct DirSendProgress {
    app: AppHandle,
}

struct EventChat {
    app: AppHandle,
    friends: Arc<Mutex<Vec<Friend>>>,
    outdir: PathBuf,
}

struct EventTicketSync {
    app: AppHandle,
    friends: Arc<Mutex<Vec<Friend>>>,
    outdir: PathBuf,
}

impl TicketSyncHandler for EventTicketSync {
    fn on_peer_ticket(&self, ticket: &str) {
        log::info!("[tauri] received peer ticket via sync: len={}", ticket.len());
        if let Some(old_ticket) = filetrans_core::update_friend_ticket_by_id(&self.friends, &self.outdir, ticket) {
            let _ = self.app.emit("friend-updated", serde_json::json!({
                "old_ticket": old_ticket,
                "new_ticket": ticket,
            }));
        }
        let _ = self.app.emit("peer-ticket", serde_json::json!({ "ticket": ticket }));
    }
}

struct EventFriendHandler {
    app: AppHandle,
}

impl FriendHandler for EventFriendHandler {
    fn on_friend_online(&self, ticket: &str, online: bool) {
        let _ = self.app.emit(
            "friend-online",
            serde_json::json!({ "ticket": ticket, "online": online }),
        );
    }
}

impl ChatHandler for EventChat {
    fn on_message(&self, from_id: &str, text: &str, ticket: &str, nickname: &str) {
        log::info!("[chat] on_message from_id={from_id} text={text} nick={nickname}");
        let (from_ticket, from_name) = if ticket.is_empty() {
            let name = filetrans_core::find_friend_by_peer_id(&self.friends, from_id)
                .map(|f| f.ticket.clone());
            (name, None)
        } else {
            if let Some(old_ticket) = filetrans_core::update_friend_ticket_by_id(&self.friends, &self.outdir, ticket) {
                let _ = self.app.emit("friend-updated", serde_json::json!({
                    "old_ticket": old_ticket,
                    "new_ticket": ticket,
                }));
            }
            let name = filetrans_core::find_friend_name_by_ticket(&self.friends, ticket);
            (Some(ticket.to_string()), name)
        };
        let _ = self.app.emit(
            "chat-message",
            serde_json::json!({
                "from": from_id,
                "from_ticket": from_ticket,
                "from_name": from_name,
                "from_nickname": nickname,
                "text": text,
            }),
        );
    }
}

impl DirProgress for DirSendProgress {
    fn on_file_start(&self, rel: &str) {
        let _ = self.app
            .emit("dir-send-start", serde_json::json!({ "name": rel }));
    }
    fn on_file_done(&self, rel: &str, report: &SendReport) {
        let _ = self.app.emit(
            "dir-send-done",
            serde_json::json!({
                "name": rel,
                "bytes": report.bytes,
                "mbps": report.mbps
            }),
        );
    }
}

#[tauri::command]
async fn start_node(
    state: State<'_, AppState>,
    app: AppHandle,
    outdir: String,
) -> Result<String, String> {
    let mut guard = state.node.lock().await;
    if guard.is_some() {
        return Err("node already started".into());
    }
    let outdir_path = PathBuf::from(&outdir);
    let node = Node::start(outdir_path.clone())
        .await
        .map_err(|e| e.to_string())?;
    let friends = node.friends_arc();
    node.set_recv_handler(Arc::new(EventRecv { app: app.clone() }));
    node.set_chat_handler(Arc::new(EventChat { app: app.clone(), friends: friends.clone(), outdir: outdir_path.clone() }));
    node.set_ticket_sync_handler(Arc::new(EventTicketSync { app: app.clone(), friends: friends.clone(), outdir: outdir_path.clone() }));
    node.set_friend_handler(Arc::new(EventFriendHandler { app }));
    let online = tokio::time::timeout(std::time::Duration::from_secs(20), node.wait_online()).await;
    if online.is_err() {
        log::warn!("[start_node] timed out (20s) waiting for endpoint online");
    }
    let relay_ok = node.wait_for_relay(std::time::Duration::from_secs(20)).await;
    if !relay_ok {
        log::warn!("[start_node] relay not ready within 20s — group chat may not work");
    }
    let ticket = node.ticket();
    *guard = Some(node);
    Ok(ticket)
}

#[tauri::command]
async fn get_ticket(state: State<'_, AppState>) -> Result<String, String> {
    let guard = state.node.lock().await;
    guard
        .as_ref()
        .map(|n| n.ticket())
        .ok_or("node not started".into())
}

#[tauri::command]
async fn set_nickname(state: State<'_, AppState>, nickname: String) -> Result<(), String> {
    let guard = state.node.lock().await;
    let node = guard.as_ref().ok_or("node not started")?;
    node.set_nickname(nickname);
    Ok(())
}

#[tauri::command]
async fn stop_node(state: State<'_, AppState>) -> Result<(), String> {
    let node = state.node.lock().await.take();
    if let Some(n) = node {
        n.stop().await;
    }
    Ok(())
}

#[tauri::command]
async fn ping(state: State<'_, AppState>, ticket: String) -> Result<u64, String> {
    let guard = state.node.lock().await;
    let node = guard.as_ref().ok_or("node not started")?;
    let rtt = node.ping(&ticket).await.map_err(|e| e.to_string())?;
    Ok(rtt.as_millis() as u64)
}

#[tauri::command]
async fn send_file(
    state: State<'_, AppState>,
    app: AppHandle,
    ticket: String,
    path: String,
) -> Result<serde_json::Value, String> {
    let guard = state.node.lock().await;
    let node = guard.as_ref().ok_or("node not started")?;
    let progress = Arc::new(SendProgress { app });
    let report = node
        .send_file(&ticket, Path::new(&path), Some(progress))
        .await
        .map_err(|e| e.to_string())?;
    Ok(serde_json::json!({
        "bytes": report.bytes,
        "elapsed_ms": report.elapsed.as_millis() as u64,
        "mbps": report.mbps
    }))
}

#[tauri::command]
async fn send_dir(
    state: State<'_, AppState>,
    app: AppHandle,
    ticket: String,
    path: String,
) -> Result<serde_json::Value, String> {
    let guard = state.node.lock().await;
    let node = guard.as_ref().ok_or("node not started")?;
    let progress = Arc::new(DirSendProgress { app });
    let reports = node
        .send_dir(&ticket, Path::new(&path), Some(progress))
        .await
        .map_err(|e| e.to_string())?;
    let total: u64 = reports.iter().map(|r| r.bytes).sum();
    Ok(serde_json::json!({
        "files": reports.len(),
        "bytes": total
    }))
}

#[tauri::command]
fn peer_id(ticket: String) -> String {
    let t = ticket.trim();
    if t.len() >= 6 {
        t.chars().rev().take(6).collect::<String>().chars().rev().collect()
    } else {
        t.to_string()
    }
}

#[tauri::command]
fn peer_fmt_short(ticket: String) -> String {
    ticket.parse::<filetrans_core::EndpointTicket>()
        .map(|t| t.endpoint_addr().id.fmt_short().to_string())
        .unwrap_or_default()
}

#[tauri::command]
async fn send_msg(
    state: State<'_, AppState>,
    ticket: String,
    text: String,
) -> Result<(), String> {
    let guard = state.node.lock().await;
    let node = guard.as_ref().ok_or("node not started")?;
    node.send_msg(&ticket, &text).await.map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
fn open_path(path: String) -> Result<(), String> {
    std::process::Command::new("explorer.exe")
        .arg(&path)
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
fn stat_path(path: String) -> Result<serde_json::Value, String> {
    let p = Path::new(&path);
    let meta = std::fs::metadata(p).map_err(|e| e.to_string())?;
    let name = p
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();
    Ok(serde_json::json!({
        "isDir": meta.is_dir(),
        "size": if meta.is_file() { meta.len() } else { 0 },
        "name": name
    }))
}

#[tauri::command]
fn load_config_cmd(app: AppHandle) -> Result<serde_json::Value, String> {
    let cfg = load_config(&app);
    Ok(serde_json::json!({
        "outdir": cfg.outdir,
        "nickname": cfg.nickname,
        "sharedDir": cfg.shared_dir,
        "isSharing": cfg.is_sharing,
    }))
}

#[tauri::command]
fn save_config_cmd(app: AppHandle, outdir: Option<String>, nickname: Option<String>, #[allow(non_snake_case)] sharedDir: Option<String>, #[allow(non_snake_case)] isSharing: Option<bool>) -> Result<(), String> {
    let mut cfg = load_config(&app);
    if outdir.is_some() { cfg.outdir = outdir; }
    if nickname.is_some() { cfg.nickname = nickname; }
    if sharedDir.is_some() { cfg.shared_dir = sharedDir; }
    if isSharing.is_some() { cfg.is_sharing = isSharing; }
    save_config(&app, &cfg);
    Ok(())
}

#[tauri::command]
async fn regenerate_ticket(state: State<'_, AppState>) -> Result<(), String> {
    let guard = state.node.lock().await;
    if let Some(node) = guard.as_ref() {
        node.regenerate_ticket();
        Ok(())
    } else {
        Err("node not started".into())
    }
}

#[tauri::command]
async fn join_group_chat(
    state: State<'_, AppState>,
    app: AppHandle,
    passphrase: String,
    bootstrap_tickets: Vec<String>,
) -> Result<(), String> {
    let guard = state.node.lock().await;
    let node = guard.as_ref().ok_or("node not started")?;
    let topic = Node::topic_from_passphrase(&passphrase);
    let group_id = format!("group:{passphrase}");
    let handler = Arc::new(EventGossipChat { app, group_id: group_id.clone() });
    node.join_group_chat(topic, &bootstrap_tickets, handler, group_id)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
async fn send_group_msg(state: State<'_, AppState>, text: String) -> Result<(), String> {
    let guard = state.node.lock().await;
    let node = guard.as_ref().ok_or("node not started")?;
    node.send_group_text(&text).await.map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
async fn announce_group(state: State<'_, AppState>, nickname: String) -> Result<(), String> {
    let guard = state.node.lock().await;
    let node = guard.as_ref().ok_or("node not started")?;
    node.announce_group(&nickname, "desktop")
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
async fn get_group_members(state: State<'_, AppState>) -> Result<Vec<serde_json::Value>, String> {
    let guard = state.node.lock().await;
    let node = guard.as_ref().ok_or("node not started")?;
    let members = node.get_group_members().await;
    let result: Vec<serde_json::Value> = members
        .into_iter()
        .map(|(id, name, online)| {
            serde_json::json!({ "id": id, "name": name, "online": online })
        })
        .collect();
    Ok(result)
}

#[tauri::command]
async fn get_self_peer_id(state: State<'_, AppState>) -> Result<String, String> {
    let guard = state.node.lock().await;
    let node = guard.as_ref().ok_or("node not started")?;
    node.get_self_peer_id().ok_or_else(|| "not in a group".to_string())
}

struct EventGossipChat {
    app: AppHandle,
    group_id: String,
}

impl filetrans_core::GossipChatHandler for EventGossipChat {
    fn on_peer(&self, id: &str, name: &str, _device_type: &str) {
        let _ = self.app.emit("gossip-peer", serde_json::json!({ "id": id, "name": name, "group_id": self.group_id }));
    }
    fn on_message(&self, from_id: &str, from_name: &str, text: &str, group_id: &str) {
        let _ = self.app.emit(
            "gossip-message",
            serde_json::json!({ "from_id": from_id, "from": from_name, "text": text, "group_id": group_id }),
        );
    }
    fn on_peer_online(&self, id: &str, online: bool) {
        let _ = self.app.emit("gossip-peer-online", serde_json::json!({ "id": id, "online": online, "group_id": self.group_id }));
    }
}

// ---------- friend commands ----------

#[tauri::command]
async fn add_friend(state: State<'_, AppState>, name: String, ticket: String) -> Result<(), String> {
    let guard = state.node.lock().await;
    let node = guard.as_ref().ok_or("node not started")?;
    node.add_friend(&name, &ticket).map_err(|e| e.to_string())
}

#[tauri::command]
async fn remove_friend(state: State<'_, AppState>, ticket: String) -> Result<(), String> {
    let guard = state.node.lock().await;
    let node = guard.as_ref().ok_or("node not started")?;
    node.remove_friend(&ticket).map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_friends(state: State<'_, AppState>) -> Result<Vec<Friend>, String> {
    let guard = state.node.lock().await;
    let node = guard.as_ref().ok_or("node not started")?;
    Ok(node.get_friends())
}

#[tauri::command]
async fn update_friend(state: State<'_, AppState>, ticket: String, name: Option<String>, remark: Option<String>) -> Result<(), String> {
    let guard = state.node.lock().await;
    let node = guard.as_ref().ok_or("node not started")?;
    node.update_friend(&ticket, name.as_deref(), remark.as_deref())
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn check_friends_online(state: State<'_, AppState>) -> Result<(), String> {
    let guard = state.node.lock().await;
    let node = guard.as_ref().ok_or("node not started")?;
    node.check_all_friends().await;
    Ok(())
}

// ---------- v1.2.1 shared directory commands ----------

#[tauri::command]
async fn set_shared_dir(state: State<'_, AppState>, path: String) -> Result<(), String> {
    let guard = state.node.lock().await;
    let node = guard.as_ref().ok_or("node not started")?;
    node.set_shared_dir(Path::new(&path)).map_err(|e| e.to_string())
}

#[tauri::command]
async fn clear_shared_dir(state: State<'_, AppState>) -> Result<(), String> {
    let guard = state.node.lock().await;
    let node = guard.as_ref().ok_or("node not started")?;
    node.clear_shared_dir();
    Ok(())
}

#[tauri::command]
async fn get_shared_dir(state: State<'_, AppState>) -> Result<Option<String>, String> {
    let guard = state.node.lock().await;
    let node = guard.as_ref().ok_or("node not started")?;
    Ok(node.get_shared_dir().map(|p| p.to_string_lossy().to_string()))
}

#[tauri::command]
async fn is_sharing(state: State<'_, AppState>) -> Result<bool, String> {
    let guard = state.node.lock().await;
    let node = guard.as_ref().ok_or("node not started")?;
    Ok(node.is_sharing())
}

#[tauri::command]
async fn list_remote_dir(
    state: State<'_, AppState>,
    ticket: String,
    path: String,
) -> Result<filetrans_core::DirListResponse, String> {
    let guard = state.node.lock().await;
    let node = guard.as_ref().ok_or("node not started")?;
    let resp_bytes = node.list_remote_dir(&ticket, &path).await.map_err(|e| e.to_string())?;
    let resp: filetrans_core::DirListResponse = serde_json::from_slice(&resp_bytes)
        .map_err(|e| format!("invalid response: {e}"))?;
    Ok(resp)
}

#[tauri::command]
async fn download_from_remote(
    state: State<'_, AppState>,
    app: AppHandle,
    ticket: String,
    path: String,
) -> Result<serde_json::Value, String> {
    let guard = state.node.lock().await;
    let node = guard.as_ref().ok_or("node not started")?;
    let progress = Arc::new(SendProgress { app });
    let report = node
        .download_from_remote(&ticket, &path, None, Some(progress))
        .await
        .map_err(|e| e.to_string())?;
    Ok(serde_json::json!({
        "bytes": report.bytes,
        "elapsed_ms": report.elapsed.as_millis() as u64,
        "mbps": report.mbps
    }))
}

struct DirDownloadProgress {
    app: AppHandle,
}

impl filetrans_core::DirProgress for DirDownloadProgress {
    fn on_file_start(&self, rel: &str) {
        let _ = self.app
            .emit("dir-download-start", serde_json::json!({ "name": rel }));
    }
    fn on_file_done(&self, rel: &str, report: &filetrans_core::SendReport) {
        let _ = self.app.emit(
            "dir-download-done",
            serde_json::json!({
                "name": rel,
                "bytes": report.bytes,
                "mbps": report.mbps
            }),
        );
    }
}

#[tauri::command]
async fn download_dir_from_remote(
    state: State<'_, AppState>,
    app: AppHandle,
    ticket: String,
    path: String,
) -> Result<serde_json::Value, String> {
    let guard = state.node.lock().await;
    let node = guard.as_ref().ok_or("node not started")?;
    let progress = Arc::new(DirDownloadProgress { app });
    let result = node
        .download_dir_from_remote(&ticket, &path, Some(progress))
        .await
        .map_err(|e| e.to_string())?;
    Ok(result)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState {
            node: tokio::sync::Mutex::new(None),
        })
        .invoke_handler(tauri::generate_handler![
            start_node, stop_node, get_ticket, ping, send_file, send_dir, peer_id, open_path,
            load_config_cmd, save_config_cmd, send_msg, stat_path,
            regenerate_ticket, join_group_chat, send_group_msg, announce_group, get_group_members, get_self_peer_id,
            add_friend, remove_friend, get_friends, update_friend, check_friends_online, peer_fmt_short,
            set_nickname,
            poll_logs,
            // v1.2.1 shared directory commands
            set_shared_dir, clear_shared_dir, get_shared_dir, is_sharing,
            list_remote_dir, download_from_remote, download_dir_from_remote,
        ])
        .setup(|app| {
            init_logger();
            log::info!("transfile-windows v1.2.2 started");
            let show_item = MenuItem::with_id(app, "show", "显示窗口", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show_item, &quit_item])?;

            let _tray = TrayIconBuilder::new()
                .icon(app.default_window_icon().cloned().unwrap())
                .tooltip("TransFileSync v1.2.2")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => {
                        if let Some(window) = app.get_webview_window("main") {
                            let _ = window.show();
                            let _ = window.set_focus();
                        }
                    }
                    "quit" => {
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        let app = tray.app_handle();
                        if let Some(window) = app.get_webview_window("main") {
                            if window.is_visible().unwrap_or(false) {
                                let _ = window.hide();
                            } else {
                                let _ = window.show();
                                let _ = window.set_focus();
                            }
                        }
                    }
                })
                .build(app)?;

            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let _ = window.hide();
                api.prevent_close();
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
