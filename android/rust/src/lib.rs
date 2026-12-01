//! Android JNI bridge for TransFileSync core (iroh-based).
//!
//! Package: com.cospace.filetrans.p2p.P2PNative

use filetrans_core::{
    ChatHandler, FriendHandler, GossipChatHandler, Node, RecvHandler, TicketSyncHandler,
};
use jni::objects::{GlobalRef, JClass, JObject, JObjectArray, JString, JValue};
use jni::sys::{jboolean, jlong, jobjectArray, jstring, JNI_FALSE, JNI_TRUE};
use jni::JNIEnv;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::{Arc, Mutex as StdMutex};
use tokio::runtime::Runtime;

static RUNTIME: StdMutex<Option<Arc<Runtime>>> = StdMutex::new(None);
static NODE: StdMutex<Option<Arc<Node>>> = StdMutex::new(None);
static VM: StdMutex<Option<Arc<jni::JavaVM>>> = StdMutex::new(None);
static CALLBACK: StdMutex<Option<GlobalRef>> = StdMutex::new(None);
static LOGGER: std::sync::Once = std::sync::Once::new();

/// Global log buffer for UI display.
static LOGS: StdMutex<Vec<String>> = StdMutex::new(Vec::new());

/// Path to the crash log file (set when startNode is called).
static LOG_FILE: StdMutex<Option<PathBuf>> = StdMutex::new(None);

fn write_log_file(msg: &str) {
    let path = match LOG_FILE.lock().unwrap().clone() {
        Some(p) => p,
        None => return,
    };
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let _ = writeln!(f, "[{now}] {msg}");
    }
}

fn push_log(msg: &str) {
    log::info!("{msg}");
    if let Ok(mut v) = LOGS.lock() {
        v.push(msg.to_string());
        if v.len() > 500 {
            v.drain(0..400);
        }
    }
    write_log_file(msg);
}

/// When we receive a fresh ticket from a peer (via on_peer_ticket or embedded
/// in a chat message), update the matching friend in the Node's friends list
/// so that check_all_friends uses the latest ticket.
/// Returns the old ticket if a friend was updated, empty string otherwise.
fn update_friend_ticket(ticket: &str) -> String {
    let guard = NODE.lock().unwrap();
    if let Some(ref node) = *guard {
        if let Some(old) = node.update_friend_ticket_by_id(ticket) {
            push_log(&format!("[ticket-sync] updated friend ticket (old_len={}, new_len={})", old.len(), ticket.len()));
            return old;
        }
    }
    String::new()
}

fn init_logger() {
    LOGGER.call_once(|| {
        android_logger::init_once(
            android_logger::Config::default()
                .with_max_level(log::LevelFilter::Info)
                .with_tag("TransFileSync"),
        );
        let default = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let bt = std::backtrace::Backtrace::force_capture();
            let msg = format!("PANIC: {info}\n{bt}");
            push_log(&msg);
            default(info);
        }));

        // Install signal handlers for native crashes (SIGSEGV, SIGABRT, SIGBUS, SIGILL)
        extern "C" fn signal_handler(sig: i32) {
            let info = format!("NATIVE CRASH: signal {sig} ({})", signal_name(sig));
            // Write directly to file — can't use push_log safely in signal handler
            let path = LOG_FILE.lock().unwrap().clone();
            if let Some(path) = path {
                use std::io::Write;
                if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs();
                    let _ = writeln!(f, "[{now}] {info}");
                    let bt = std::backtrace::Backtrace::force_capture();
                    let _ = writeln!(f, "{bt}");
                }
            }
            // Restore default handler and re-raise to let the process die
            unsafe {
                libc::signal(sig, libc::SIG_DFL);
                libc::raise(sig);
            }
        }
        type SigHandler = unsafe extern "C" fn(i32);
        unsafe {
            let h = signal_handler as SigHandler;
            libc::signal(libc::SIGSEGV, h as usize);
            libc::signal(libc::SIGABRT, h as usize);
            libc::signal(libc::SIGBUS, h as usize);
            libc::signal(libc::SIGILL, h as usize);
        }
    });
}

extern "C" fn signal_name(sig: i32) -> &'static str {
    match sig {
        11 => "SIGSEGV",
        6 => "SIGABRT",
        7 => "SIGBUS",
        4 => "SIGILL",
        _ => "UNKNOWN",
    }
}

/// Initialize the Android Context for ndk-context (required by iroh's DNS resolver).
/// Must be called once with the app's Context before any iroh networking.
fn init_android_context(env: &mut JNIEnv, context: &JObject) -> bool {
    let vm = match env.get_java_vm() {
        Ok(vm) => vm,
        Err(e) => {
            push_log(&format!("init ctx: get_java_vm failed: {e}"));
            return false;
        }
    };
    if env.find_class("android/content/Context").is_err() {
        push_log("init ctx: find_class failed");
        return false;
    }
    let class_loader = match env.call_method(context, "getClassLoader", "()Ljava/lang/ClassLoader;", &[]) {
        Ok(v) => v.l().unwrap_or(JObject::null()),
        Err(e) => {
            push_log(&format!("init ctx: getClassLoader failed: {e:?}"));
            return false;
        }
    };
    unsafe {
        ndk_context::initialize_android_context(
            vm.get_java_vm_pointer() as *mut _,
            context.as_raw() as *mut _,
        );
    }
    push_log("Android Context 已初始化");
    true
}

// ---------- callback into Kotlin ----------
#[derive(Clone)]
struct KotlinRecv {
    callback: Arc<GlobalRef>,
    group_id: String,
}

impl KotlinRecv {
    fn with_env<F>(&self, f: F)
    where
        F: FnOnce(&mut JNIEnv, &JObject),
    {
        let vm = {
            let guard = VM.lock().unwrap();
            match guard.as_ref() {
                Some(vm) => Arc::clone(vm),
                None => return,
            }
        };
        let mut env = match vm.attach_current_thread() {
            Ok(e) => e,
            Err(e) => {
                log::warn!("attach thread: {e:?}");
                return;
            }
        };
        let obj = self.callback.as_obj();
        f(&mut env, obj);
    }
}

impl RecvHandler for KotlinRecv {
    fn on_start(&self, name: &str, size: u64) {
        self.with_env(|env, obj| {
            let jn = env.new_string(name).unwrap_or_default();
            let _ = env.call_method(
                obj,
                "onRecvStart",
                "(Ljava/lang/String;J)V",
                &[JValue::Object(&JObject::from(jn)), JValue::Long(size as i64)],
            );
        });
    }
    fn on_progress(&self, name: &str, received: u64, total: u64) {
        self.with_env(|env, obj| {
            let jn = env.new_string(name).unwrap_or_default();
            let _ = env.call_method(
                obj,
                "onRecvProgress",
                "(Ljava/lang/String;JJ)V",
                &[
                    JValue::Object(&JObject::from(jn)),
                    JValue::Long(received as i64),
                    JValue::Long(total as i64),
                ],
            );
        });
    }
    fn on_done(&self, name: &str, size: u64, saved_path: &str) {
        self.with_env(|env, obj| {
            let jn = env.new_string(name).unwrap_or_default();
            let jp = env.new_string(saved_path).unwrap_or_default();
            let _ = env.call_method(
                obj,
                "onRecvDone",
                "(Ljava/lang/String;JLjava/lang/String;)V",
                &[
                    JValue::Object(&JObject::from(jn)),
                    JValue::Long(size as i64),
                    JValue::Object(&JObject::from(jp)),
                ],
            );
        });
    }
}

impl ChatHandler for KotlinRecv {
    fn on_message(&self, from_id: &str, text: &str, ticket: &str, nickname: &str) {
        // The sender's ticket is now embedded in the protocol.
        // Use it directly; fall back to friends-list resolution only if empty.
        let (from_ticket, from_name, old_ticket) = if ticket.is_empty() {
            let node_guard = NODE.lock().unwrap();
            let mut resolved: Option<String> = None;
            if let Some(ref node) = *node_guard {
                for f in node.get_friends() {
                    if f.peer_id == from_id {
                        resolved = Some(f.ticket.clone());
                        break;
                    }
                }
            }
            (resolved, None, String::new())
        } else {
            // Update the matching friend's ticket so check_all_friends
            // uses the latest ticket.
            let old_ticket = update_friend_ticket(ticket);
            // Resolve friend name from the (now updated) friends list.
            let name = resolve_name_from_ticket(ticket);
            (Some(ticket.to_string()), name, old_ticket)
        };
        let ft = from_ticket.unwrap_or_default();
        let fn2 = from_name.unwrap_or_default();
        self.with_env(|env, obj| {
            let jf = env.new_string(from_id).unwrap_or_default();
            let jt = env.new_string(text).unwrap_or_default();
            let jft = env.new_string(&ft).unwrap_or_default();
            let jfn = env.new_string(&fn2).unwrap_or_default();
            let jnick = env.new_string(nickname).unwrap_or_default();
            let _ = env.call_method(
                obj,
                "onChatMessage",
                "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V",
                &[
                    JValue::Object(&JObject::from(jf)),
                    JValue::Object(&JObject::from(jt)),
                    JValue::Object(&JObject::from(jft)),
                    JValue::Object(&JObject::from(jfn)),
                    JValue::Object(&JObject::from(jnick)),
                ],
            );
            if !old_ticket.is_empty() {
                let (jo, jn) = (
                    env.new_string(&old_ticket).unwrap_or_default(),
                    env.new_string(ticket).unwrap_or_default(),
                );
                let _ = env.call_method(
                    obj,
                    "onFriendUpdated",
                    "(Ljava/lang/String;Ljava/lang/String;)V",
                    &[JValue::Object(&JObject::from(jo)), JValue::Object(&JObject::from(jn))],
                );
            }
        });
    }
}

fn resolve_name_from_ticket(ticket: &str) -> Option<String> {
    let guard = NODE.lock().unwrap();
    guard.as_ref().and_then(|node| {
        node.get_friends()
            .iter()
            .find(|f| f.ticket == ticket)
            .map(|f| f.name.clone())
    })
}

impl TicketSyncHandler for KotlinRecv {
    fn on_peer_ticket(&self, ticket: &str) {
        push_log(&format!("[ticket-sync] received peer ticket, len={}", ticket.len()));
        // Update the matching friend's ticket in the node's friends list,
        // so that check_all_friends uses the latest ticket.
        let old_ticket = update_friend_ticket(ticket);
        self.with_env(|env, obj| {
            let jt = env.new_string(ticket).unwrap_or_default();
            let _ = env.call_method(
                obj,
                "onPeerTicket",
                "(Ljava/lang/String;)V",
                &[JValue::Object(&JObject::from(jt))],
            );
            if !old_ticket.is_empty() {
                let (jo, jn) = (
                    env.new_string(&old_ticket).unwrap_or_default(),
                    env.new_string(ticket).unwrap_or_default(),
                );
                let _ = env.call_method(
                    obj,
                    "onFriendUpdated",
                    "(Ljava/lang/String;Ljava/lang/String;)V",
                    &[JValue::Object(&JObject::from(jo)), JValue::Object(&JObject::from(jn))],
                );
            }
        });
    }
}

impl GossipChatHandler for KotlinRecv {
    fn on_peer(&self, id: &str, name: &str, _device_type: &str) {
        self.with_env(|env, obj| {
            let ji = env.new_string(id).unwrap_or_default();
            let jn = env.new_string(name).unwrap_or_default();
            let _ = env.call_method(
                obj,
                "onGossipPeer",
                "(Ljava/lang/String;Ljava/lang/String;)V",
                &[JValue::Object(&JObject::from(ji)), JValue::Object(&JObject::from(jn))],
            );
        });
    }
    fn on_message(&self, from_id: &str, from_name: &str, text: &str, _group_id: &str) {
        self.with_env(|env, obj| {
            let ji = env.new_string(from_id).unwrap_or_default();
            let jn = env.new_string(from_name).unwrap_or_default();
            let jt = env.new_string(text).unwrap_or_default();
            let jg = env.new_string(&self.group_id).unwrap_or_default();
            let _ = env.call_method(
                obj,
                "onGossipMessage",
                "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V",
                &[
                    JValue::Object(&JObject::from(ji)),
                    JValue::Object(&JObject::from(jn)),
                    JValue::Object(&JObject::from(jt)),
                    JValue::Object(&JObject::from(jg)),
                ],
            );
        });
    }
    fn on_peer_online(&self, id: &str, online: bool) {
        self.with_env(|env, obj| {
            let ji = env.new_string(id).unwrap_or_default();
            let _ = env.call_method(
                obj,
                "onGossipPeerOnline",
                "(Ljava/lang/String;Z)V",
                &[JValue::Object(&JObject::from(ji)), JValue::Bool(if online { 1 } else { 0 })],
            );
        });
    }
}

impl FriendHandler for KotlinRecv {
    fn on_friend_online(&self, ticket: &str, online: bool) {
        self.with_env(|env, obj| {
            let jt = env.new_string(ticket).unwrap_or_default();
            let _ = env.call_method(
                obj,
                "onFriendOnline",
                "(Ljava/lang/String;Z)V",
                &[JValue::Object(&JObject::from(jt)), JValue::Bool(if online { 1 } else { 0 })],
            );
        });
    }
}

/// Get the app's internal files directory via JNI (context.getFilesDir()).
/// This path survives app updates and is always writable.
fn get_files_dir(env: &mut JNIEnv, context: &JObject) -> Option<PathBuf> {
    let files_dir = env.call_method(context, "getFilesDir", "()Ljava/io/File;", &[]).ok()?;
    let file_obj = files_dir.l().ok()?;
    let path_obj = env.call_method(&file_obj, "getAbsolutePath", "()Ljava/lang/String;", &[]).ok()?;
    let path_jobj: JObject = path_obj.l().ok()?;
    let path_jstr: JString = path_jobj.into();
    let path: String = env.get_string(&path_jstr).ok()?.into();
    Some(PathBuf::from(path))
}

// ---------- JNI entry points ----------
#[no_mangle]
pub extern "system" fn Java_com_cospace_filetrans_p2p_P2PNative_startNode(
    mut env: JNIEnv,
    _class: JClass,
    context: JObject,
    outdir: JString,
    callback: JObject,
) -> jstring {
    init_logger();
    push_log("startNode called");
    // MUST initialize Android Context before any iroh networking (DNS resolver needs it).
    init_android_context(&mut env, &context);
    let outdir: String = match env.get_string(&outdir) {
        Ok(s) => s.into(),
        Err(e) => return env.new_string(format!("ERROR: get outdir: {e}")).unwrap().into_raw(),
    };
    push_log(&format!("outdir = {outdir}"));
    // Verify the outdir is writable before proceeding.
    let outdir_path = std::path::Path::new(&outdir);
    match std::fs::create_dir_all(outdir_path) {
        Ok(_) => {
            let test_file = outdir_path.join(".filetrans_wtest");
            match std::fs::write(&test_file, b"ok") {
                Ok(_) => {
                    let _ = std::fs::remove_file(&test_file);
                    push_log("outdir 可写");
                    // Set crash log file path
                    *LOG_FILE.lock().unwrap() = Some(outdir_path.join("crash.log"));
                    push_log(&format!("日志文件: {}/crash.log", outdir));
                }
                Err(e) => {
                    push_log(&format!("ERROR: outdir 不可写: {e}"));
                    return env.new_string(format!("ERROR: 接收目录不可写: {e}")).unwrap().into_raw();
                }
            }
        }
        Err(e) => {
            push_log(&format!("ERROR: create_dir_all 失败: {e}"));
            return env.new_string(format!("ERROR: 无法创建接收目录: {e}")).unwrap().into_raw();
        }
    }
    let vm = match env.get_java_vm() {
        Ok(vm) => vm,
        Err(e) => return env.new_string(format!("ERROR: get_java_vm: {e}")).unwrap().into_raw(),
    };
    let callback_ref = match env.new_global_ref(callback) {
        Ok(r) => Arc::new(r),
        Err(e) => return env.new_string(format!("ERROR: global_ref: {e}")).unwrap().into_raw(),
    };
    *VM.lock().unwrap() = Some(Arc::new(vm));
    *CALLBACK.lock().unwrap() = Some((*callback_ref).clone());

    let rt = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(r) => Arc::new(r),
        Err(e) => {
            push_log(&format!("ERROR: runtime build: {e}"));
            return env.new_string(format!("ERROR: runtime: {e}")).unwrap().into_raw();
        }
    };
    *RUNTIME.lock().unwrap() = Some(rt.clone());
    push_log("runtime 创建成功");

    let outdir_str = outdir.clone();
    let outdir_for_key = std::path::Path::new(&outdir_str);
    // --- SecretKey persistence across reinstalls ---
    // The secretkey.dat is stored in outdir by the core library, but outdir
    // may be on external storage and could be cleared. We additionally back
    // it up to the app's internal files dir (context.getFilesDir()), which
    // survives app updates. On each start, we restore from the backup if
    // the outdir copy is missing.
    let files_dir = get_files_dir(&mut env, &context);
    let outdir_key = outdir_for_key.join("secretkey.dat");
    if let Some(ref fd) = files_dir {
        let backup_key = fd.join("secretkey.dat");
        if !outdir_key.exists() && backup_key.exists() {
            push_log("从内部存储恢复 secretkey.dat");
            let _ = std::fs::copy(&backup_key, &outdir_key);
        }
    }

    let outdir = PathBuf::from(outdir);
    let files_dir_clone = files_dir.clone();
    let outdir_key_clone = outdir_for_key.join("secretkey.dat");
    let cb = KotlinRecv { callback: callback_ref.clone(), group_id: String::new() };
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        rt.block_on(async move {
            push_log("block_on 开始, 调用 Node::start");
            let result = tokio::time::timeout(
                std::time::Duration::from_secs(20),
                Node::start(outdir),
            ).await;
            push_log(&format!("Node::start 返回, ok={}", result.is_ok()));
            let msg = match result {
                Ok(Ok(node)) => {
                    let arc = Arc::new(node);
                    arc.set_recv_handler(Arc::new(cb.clone()));
                    arc.set_chat_handler(Arc::new(cb.clone()));
                    arc.set_ticket_sync_handler(Arc::new(cb.clone()));
                    arc.set_friend_handler(Arc::new(cb));
                    push_log("等待 endpoint online (最多30s)...");
                    let _ = tokio::time::timeout(
                        std::time::Duration::from_secs(30),
                        arc.wait_online(),
                    ).await;
                    push_log("等待 relay URL 出现在地址中...");
                    if arc.wait_for_relay(std::time::Duration::from_secs(30)).await {
                        push_log("relay URL 已就绪");
                    } else {
                        push_log("WARN: relay URL 未就绪，ticket 可能无法跨网络连接");
                    }
                    match catch_unwind(AssertUnwindSafe(|| arc.ticket())) {
                        Ok(t) => {
                            push_log(&format!("ticket 生成成功, len={}", t.len()));
                            // Backup secretkey.dat to internal storage
                            if let Some(ref fd) = files_dir_clone {
                                if outdir_key_clone.exists() {
                                    let backup_key = fd.join("secretkey.dat");
                                    let _ = std::fs::copy(&outdir_key_clone, &backup_key);
                                    push_log("secretkey.dat 已备份到内部存储");
                                }
                            }
                            *NODE.lock().unwrap() = Some(arc);
                            t
                        }
                        Err(p) => {
                            push_log(&format!("ticket panic: {p:?}"));
                            format!("ERROR: ticket 崩溃: {p:?}")
                        }
                    }
                }
                Ok(Err(e)) => {
                    push_log(&format!("start err: {e}"));
                    format!("ERROR: start: {e}")
                }
                Err(_) => {
                    push_log("timeout 20s");
                    "ERROR: 启动超时(20s)".to_string()
                }
            };
            let _ = tx.send(msg);
            push_log("节点运行中，保持 runtime 活跃");
            let mut tick: u64 = 0;
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(20)).await;
                tick += 1;
                // Only emit a heartbeat log every 5 minutes (15 * 20s = 300s)
                // to avoid flooding the log buffer / logcat.
                if tick % 15 == 0 {
                    push_log("heartbeat: 节点运行中");
                }
            }
        });
    });
    let ticket = rx.recv_timeout(std::time::Duration::from_secs(25))
        .unwrap_or_else(|e| {
            push_log(&format!("recv 超时: {e}"));
            "ERROR: 等待结果超时".to_string()
        });
    env.new_string(ticket).unwrap_or_else(|_| env.new_string("ERROR: new_string failed").unwrap()).into_raw()
}

#[no_mangle]
pub extern "system" fn Java_com_cospace_filetrans_p2p_P2PNative_pollLogs(
    mut env: JNIEnv,
    _class: JClass,
) -> jobjectArray {
    let logs: Vec<String> = LOGS.lock().unwrap().drain(..).collect();
    let arr = env.new_object_array(
        logs.len() as jni::sys::jsize,
        "java/lang/String",
        JObject::null(),
    ).unwrap();
    for (i, l) in logs.iter().enumerate() {
        let s = env.new_string(l).unwrap();
        let _ = env.set_object_array_element(&arr, i as jni::sys::jsize, s);
    }
    arr.into_raw()
}

#[no_mangle]
pub extern "system" fn Java_com_cospace_filetrans_p2p_P2PNative_getTicket(
    env: JNIEnv,
    _class: JClass,
) -> jstring {
    let guard = NODE.lock().unwrap();
    let ticket = guard.as_ref().map(|n| n.ticket()).unwrap_or_default();
    env.new_string(ticket).unwrap().into_raw()
}

#[no_mangle]
pub extern "system" fn Java_com_cospace_filetrans_p2p_P2PNative_ping(
    mut env: JNIEnv,
    _class: JClass,
    ticket: JString,
) -> jlong {
    let ticket: String = match env.get_string(&ticket) {
        Ok(s) => s.into(),
        Err(_) => return -1,
    };
    let node = match NODE.lock().unwrap().clone() {
        Some(n) => n,
        None => return -1,
    };
    let rt = match RUNTIME.lock().unwrap().clone() {
        Some(r) => r,
        None => return -1,
    };
    let (tx, rx) = std::sync::mpsc::channel::<Option<u64>>();
    rt.spawn(async move {
        let r = node.ping(&ticket).await.ok();
        let _ = tx.send(r.map(|d| d.as_millis() as u64));
    });
    match rx.recv() {
        Ok(Some(ms)) => ms as jlong,
        _ => -1,
    }
}

#[no_mangle]
pub extern "system" fn Java_com_cospace_filetrans_p2p_P2PNative_sendFile(
    mut env: JNIEnv,
    _class: JClass,
    ticket: JString,
    path: JString,
) -> jboolean {
    let ticket: String = match env.get_string(&ticket) {
        Ok(s) => s.into(),
        Err(_) => return JNI_FALSE,
    };
    let path: String = match env.get_string(&path) {
        Ok(s) => s.into(),
        Err(_) => return JNI_FALSE,
    };
    let node = match NODE.lock().unwrap().clone() {
        Some(n) => n,
        None => return JNI_FALSE,
    };
    let rt = match RUNTIME.lock().unwrap().clone() {
        Some(r) => r,
        None => return JNI_FALSE,
    };
    let (tx, rx) = std::sync::mpsc::channel::<bool>();
    rt.spawn(async move {
        let ok = node
            .send_file(&ticket, std::path::Path::new(&path), None)
            .await
            .is_ok();
        let _ = tx.send(ok);
    });
    match rx.recv() {
        Ok(true) => JNI_TRUE,
        _ => JNI_FALSE,
    }
}

#[no_mangle]
pub extern "system" fn Java_com_cospace_filetrans_p2p_P2PNative_sendMsg(
    mut env: JNIEnv,
    _class: JClass,
    ticket: JString,
    text: JString,
) -> jboolean {
    let ticket: String = match env.get_string(&ticket) {
        Ok(s) => s.into(),
        Err(_) => return JNI_FALSE,
    };
    let text: String = match env.get_string(&text) {
        Ok(s) => s.into(),
        Err(_) => return JNI_FALSE,
    };
    let node = match NODE.lock().unwrap().clone() {
        Some(n) => n,
        None => return JNI_FALSE,
    };
    let rt = match RUNTIME.lock().unwrap().clone() {
        Some(r) => r,
        None => return JNI_FALSE,
    };
    let (tx, rx) = std::sync::mpsc::channel::<bool>();
    rt.spawn(async move {
        let ok = node.send_msg(&ticket, &text).await.is_ok();
        let _ = tx.send(ok);
    });
    match rx.recv() {
        Ok(true) => JNI_TRUE,
        _ => JNI_FALSE,
    }
}

#[no_mangle]
pub extern "system" fn Java_com_cospace_filetrans_p2p_P2PNative_stop(
    _env: JNIEnv,
    _class: JClass,
) {
    *NODE.lock().unwrap() = None;
    *CALLBACK.lock().unwrap() = None;
    *RUNTIME.lock().unwrap() = None;
    *VM.lock().unwrap() = None;
}

#[no_mangle]
pub extern "system" fn Java_com_cospace_filetrans_p2p_P2PNative_regenerateTicket(
    _env: JNIEnv,
    _class: JClass,
) {
    if let Some(node) = NODE.lock().unwrap().as_ref() {
        node.regenerate_ticket();
        push_log("ticket regenerated (restart node to take effect)");
    }
}

#[no_mangle]
pub extern "system" fn Java_com_cospace_filetrans_p2p_P2PNative_joinGroupChat(
    mut env: JNIEnv,
    _class: JClass,
    passphrase: JString,
    bootstrap: jobjectArray,
) -> jboolean {
    let passphrase: String = match env.get_string(&passphrase) {
        Ok(s) => s.into(),
        Err(_) => return JNI_FALSE,
    };
    let node = match NODE.lock().unwrap().clone() {
        Some(n) => n,
        None => return JNI_FALSE,
    };
    let rt = match RUNTIME.lock().unwrap().clone() {
        Some(r) => r,
        None => return JNI_FALSE,
    };
    let group_id = format!("group:{passphrase}");
    let callback = match CALLBACK.lock().unwrap().clone() {
        Some(c) => KotlinRecv { callback: Arc::new(c), group_id: group_id.clone() },
        None => return JNI_FALSE,
    };
    let bootstrap_arr = unsafe { JObjectArray::from_raw(bootstrap) };
    let len = env.get_array_length(&bootstrap_arr).unwrap_or(0);
    let mut tickets: Vec<String> = Vec::with_capacity(len as usize);
    for i in 0..len {
        if let Ok(s) = env.get_object_array_element(&bootstrap_arr, i) {
            if let Ok(js) = env.get_string(&s.into()) {
                tickets.push(js.into());
            }
        }
    }
    let (tx, rx) = std::sync::mpsc::channel::<bool>();
    rt.spawn(async move {
        let topic = Node::topic_from_passphrase(&passphrase);
        let ok = node
            .join_group_chat(topic, &tickets, Arc::new(callback), group_id)
            .await
            .is_ok();
        let _ = tx.send(ok);
    });
    match rx.recv() {
        Ok(true) => JNI_TRUE,
        _ => JNI_FALSE,
    }
}

#[no_mangle]
pub extern "system" fn Java_com_cospace_filetrans_p2p_P2PNative_sendGroupMsg(
    mut env: JNIEnv,
    _class: JClass,
    text: JString,
) -> jboolean {
    let text: String = match env.get_string(&text) {
        Ok(s) => s.into(),
        Err(_) => return JNI_FALSE,
    };
    let node = match NODE.lock().unwrap().clone() {
        Some(n) => n,
        None => return JNI_FALSE,
    };
    let rt = match RUNTIME.lock().unwrap().clone() {
        Some(r) => r,
        None => return JNI_FALSE,
    };
    let (tx, rx) = std::sync::mpsc::channel::<bool>();
    rt.spawn(async move {
        let ok = node.send_group_text(&text).await.is_ok();
        let _ = tx.send(ok);
    });
    match rx.recv() {
        Ok(true) => JNI_TRUE,
        _ => JNI_FALSE,
    }
}

#[no_mangle]
pub extern "system" fn Java_com_cospace_filetrans_p2p_P2PNative_announceGroup(
    mut env: JNIEnv,
    _class: JClass,
    nickname: JString,
) -> jboolean {
    let nickname: String = match env.get_string(&nickname) {
        Ok(s) => s.into(),
        Err(_) => return JNI_FALSE,
    };
    let node = match NODE.lock().unwrap().clone() {
        Some(n) => n,
        None => return JNI_FALSE,
    };
    let rt = match RUNTIME.lock().unwrap().clone() {
        Some(r) => r,
        None => return JNI_FALSE,
    };
    let (tx, rx) = std::sync::mpsc::channel::<bool>();
    rt.spawn(async move {
        let ok = node.announce_group(&nickname, "android").await.is_ok();
        let _ = tx.send(ok);
    });
    match rx.recv() {
        Ok(true) => JNI_TRUE,
        _ => JNI_FALSE,
    }
}

#[no_mangle]
pub extern "system" fn Java_com_cospace_filetrans_p2p_P2PNative_setNickname(
    mut env: JNIEnv,
    _class: JClass,
    nickname: JString,
) {
    let nickname: String = match env.get_string(&nickname) {
        Ok(s) => s.into(),
        Err(_) => return,
    };
    let node = match NODE.lock().unwrap().clone() {
        Some(n) => n,
        None => return,
    };
    node.set_nickname(nickname);
}

#[no_mangle]
pub extern "system" fn Java_com_cospace_filetrans_p2p_P2PNative_getSelfPeerId<'a>(
    mut env: JNIEnv<'a>,
    _class: JClass<'a>,
) -> JString<'a> {
    let node = match NODE.lock().unwrap().clone() {
        Some(n) => n,
        None => return env.new_string("").unwrap_or_default().into(),
    };
    let id = node.get_self_peer_id().unwrap_or_default();
    env.new_string(&id).unwrap_or_default().into()
}

#[no_mangle]
pub extern "system" fn Java_com_cospace_filetrans_p2p_P2PNative_addFriend(
    mut env: JNIEnv,
    _class: JClass,
    name: JString,
    ticket: JString,
) -> jboolean {
    let name: String = match env.get_string(&name) { Ok(s) => s.into(), Err(_) => return JNI_FALSE };
    let ticket: String = match env.get_string(&ticket) { Ok(s) => s.into(), Err(_) => return JNI_FALSE };
    let node = match NODE.lock().unwrap().clone() { Some(n) => n, None => return JNI_FALSE };
    match node.add_friend(&name, &ticket) {
        Ok(_) => JNI_TRUE,
        Err(e) => { push_log(&format!("addFriend err: {e}")); JNI_FALSE }
    }
}

#[no_mangle]
pub extern "system" fn Java_com_cospace_filetrans_p2p_P2PNative_removeFriend(
    mut env: JNIEnv,
    _class: JClass,
    ticket: JString,
) -> jboolean {
    let ticket: String = match env.get_string(&ticket) { Ok(s) => s.into(), Err(_) => return JNI_FALSE };
    let node = match NODE.lock().unwrap().clone() { Some(n) => n, None => return JNI_FALSE };
    match node.remove_friend(&ticket) {
        Ok(_) => JNI_TRUE,
        Err(_) => JNI_FALSE,
    }
}

#[no_mangle]
pub extern "system" fn Java_com_cospace_filetrans_p2p_P2PNative_getFriends(
    mut env: JNIEnv,
    _class: JClass,
) -> jobjectArray {
    let node = match NODE.lock().unwrap().clone() {
        Some(n) => n,
        None => {
            let arr = env.new_object_array(0, "java/lang/String", JObject::null()).unwrap();
            return arr.into_raw();
        }
    };
    let friends = node.get_friends();
    let entries: Vec<String> = friends.iter().map(|f| format!("{}\t{}\t{}\t{}\t{}", f.name, f.ticket, f.remark, f.peer_id, f.chat_nickname)).collect();
    let arr = env.new_object_array(entries.len() as jni::sys::jsize, "java/lang/String", JObject::null()).unwrap();
    for (i, e) in entries.iter().enumerate() {
        let s = env.new_string(e).unwrap();
        let _ = env.set_object_array_element(&arr, i as jni::sys::jsize, s);
    }
    arr.into_raw()
}

#[no_mangle]
pub extern "system" fn Java_com_cospace_filetrans_p2p_P2PNative_updateFriend(
    mut env: JNIEnv,
    _class: JClass,
    ticket: JString,
    name: JString,
    remark: JString,
) -> jboolean {
    let ticket: String = match env.get_string(&ticket) { Ok(s) => s.into(), Err(_) => return JNI_FALSE };
    let name: String = match env.get_string(&name) { Ok(s) => s.into(), Err(_) => return JNI_FALSE };
    let remark: String = match env.get_string(&remark) { Ok(s) => s.into(), Err(_) => return JNI_FALSE };
    let node = match NODE.lock().unwrap().clone() { Some(n) => n, None => return JNI_FALSE };
    match node.update_friend(&ticket, Some(&name), Some(&remark)) {
        Ok(_) => JNI_TRUE,
        Err(e) => { push_log(&format!("updateFriend err: {e}")); JNI_FALSE }
    }
}

#[no_mangle]
pub extern "system" fn Java_com_cospace_filetrans_p2p_P2PNative_checkFriendsOnline(
    _env: JNIEnv,
    _class: JClass,
) {
    let node = match NODE.lock().unwrap().clone() { Some(n) => n, None => return };
    let rt = match RUNTIME.lock().unwrap().clone() { Some(r) => r, None => return };
    rt.spawn(async move {
        node.check_all_friends().await;
    });
}

// ---------- v1.2.1 shared directory JNI ----------

#[no_mangle]
pub extern "system" fn Java_com_cospace_filetrans_p2p_P2PNative_setSharedDir(
    mut env: JNIEnv,
    _class: JClass,
    path: JString,
) -> jboolean {
    let path: String = match env.get_string(&path) { Ok(s) => s.into(), Err(_) => return JNI_FALSE };
    let node = match NODE.lock().unwrap().clone() { Some(n) => n, None => return JNI_FALSE };
    match node.set_shared_dir(std::path::Path::new(&path)) {
        Ok(_) => { push_log(&format!("[share] shared dir set: {path}")); JNI_TRUE }
        Err(e) => { push_log(&format!("[share] set failed: {e}")); JNI_FALSE }
    }
}

#[no_mangle]
pub extern "system" fn Java_com_cospace_filetrans_p2p_P2PNative_clearSharedDir(
    _env: JNIEnv,
    _class: JClass,
) {
    if let Some(node) = NODE.lock().unwrap().as_ref() {
        node.clear_shared_dir();
        push_log("[share] shared dir cleared");
    }
}

#[no_mangle]
pub extern "system" fn Java_com_cospace_filetrans_p2p_P2PNative_isSharing(
    _env: JNIEnv,
    _class: JClass,
) -> jboolean {
    match NODE.lock().unwrap().as_ref() {
        Some(node) if node.is_sharing() => JNI_TRUE,
        _ => JNI_FALSE,
    }
}

#[no_mangle]
pub extern "system" fn Java_com_cospace_filetrans_p2p_P2PNative_getSharedDir(
    env: JNIEnv,
    _class: JClass,
) -> jstring {
    let path = match NODE.lock().unwrap().as_ref() {
        Some(node) => node.get_shared_dir().map(|p| p.to_string_lossy().to_string()),
        None => None,
    };
    env.new_string(path.unwrap_or_default()).unwrap().into_raw()
}

#[no_mangle]
pub extern "system" fn Java_com_cospace_filetrans_p2p_P2PNative_listRemoteDir(
    mut env: JNIEnv,
    _class: JClass,
    ticket: JString,
    path: JString,
) -> jstring {
    let ticket: String = match env.get_string(&ticket) { Ok(s) => s.into(), Err(_) => return std::ptr::null_mut() };
    let path: String = match env.get_string(&path) { Ok(s) => s.into(), Err(_) => return std::ptr::null_mut() };
    let node = match NODE.lock().unwrap().clone() { Some(n) => n, None => return std::ptr::null_mut() };
    let rt = match RUNTIME.lock().unwrap().clone() { Some(r) => r, None => return std::ptr::null_mut() };
    let (tx, rx) = std::sync::mpsc::channel::<Option<String>>();
    rt.spawn(async move {
        let result = node.list_remote_dir(&ticket, &path).await;
        match result {
            Ok(bytes) => {
                let _ = tx.send(Some(String::from_utf8_lossy(&bytes).to_string()));
            }
            Err(e) => {
                let err = serde_json::json!({"entries":[],"error":e.to_string()});
                let _ = tx.send(Some(err.to_string()));
            }
        }
    });
    match rx.recv() {
        Ok(Some(s)) => env.new_string(s).unwrap().into_raw(),
        _ => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "system" fn Java_com_cospace_filetrans_p2p_P2PNative_downloadFromRemote(
    mut env: JNIEnv,
    _class: JClass,
    ticket: JString,
    path: JString,
) -> jboolean {
    let ticket: String = match env.get_string(&ticket) { Ok(s) => s.into(), Err(_) => return JNI_FALSE };
    let path: String = match env.get_string(&path) { Ok(s) => s.into(), Err(_) => return JNI_FALSE };
    let node = match NODE.lock().unwrap().clone() { Some(n) => n, None => return JNI_FALSE };
    let rt = match RUNTIME.lock().unwrap().clone() { Some(r) => r, None => return JNI_FALSE };
    let (tx, rx) = std::sync::mpsc::channel::<bool>();
    rt.spawn(async move {
        let ok = node.download_from_remote(&ticket, &path, None, None).await.is_ok();
        let _ = tx.send(ok);
    });
    match rx.recv() {
        Ok(true) => JNI_TRUE,
        _ => JNI_FALSE,
    }
}

#[no_mangle]
pub extern "system" fn Java_com_cospace_filetrans_p2p_P2PNative_downloadDirFromRemote(
    mut env: JNIEnv,
    _class: JClass,
    ticket: JString,
    path: JString,
) -> jstring {
    let ticket: String = match env.get_string(&ticket) { Ok(s) => s.into(), Err(_) => return std::ptr::null_mut() };
    let path: String = match env.get_string(&path) { Ok(s) => s.into(), Err(_) => return std::ptr::null_mut() };
    let node = match NODE.lock().unwrap().clone() { Some(n) => n, None => return std::ptr::null_mut() };
    let rt = match RUNTIME.lock().unwrap().clone() { Some(r) => r, None => return std::ptr::null_mut() };
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    rt.spawn(async move {
        let result = node.download_dir_from_remote(&ticket, &path, None).await;
        let msg = match result {
            Ok(json) => json.to_string(),
            Err(e) => serde_json::json!({"error": e.to_string()}).to_string(),
        };
        let _ = tx.send(msg);
    });
    // rx.recv() returns Err(RecvError) if the spawned task panicked (tx dropped without send)
    let s = match rx.recv() {
        Ok(msg) => msg,
        Err(_) => serde_json::json!({"error": "internal error: task panicked"}).to_string(),
    };
    match env.new_string(&s) {
        Ok(js) => js.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}
