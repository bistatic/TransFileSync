use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use iroh::endpoint::{presets, Connection};
use iroh::protocol::{AcceptError, ProtocolHandler, Router};
use iroh::Endpoint;
use iroh_gossip::net::{Gossip, GOSSIP_ALPN};
use iroh_gossip::proto::TopicId;
use iroh_tickets::endpoint::EndpointTicket;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use n0_future::join_all;

use crate::chat::Chat;
use crate::proto::{
    crc32_update, list_directory, read_header, resolve_shared_path, write_header,
    CHAT_ALPN, DIR_ALPN, DOWNLOAD_ALPN, ECHO_ALPN, FILE_ALPN,
};

const CHUNK_SIZE: usize = 262_144;

const SECRET_KEY_FILE: &str = "secretkey.dat";

// ---------- public traits ----------
pub trait RecvHandler: Send + Sync {
    fn on_start(&self, name: &str, size: u64);
    fn on_progress(&self, name: &str, received: u64, total: u64);
    fn on_done(&self, name: &str, size: u64, saved_path: &str);
}

pub trait Progress: Send + Sync {
    fn on_progress(&self, sent: u64, total: u64);
}

pub trait DirProgress: Send + Sync {
    fn on_file_start(&self, rel: &str);
    fn on_file_done(&self, rel: &str, report: &SendReport);
}

pub trait ChatHandler: Send + Sync {
    fn on_message(&self, from_id: &str, text: &str, ticket: &str, nickname: &str);
}

pub trait TicketSyncHandler: Send + Sync {
    fn on_peer_ticket(&self, ticket: &str);
}

pub trait FriendHandler: Send + Sync {
    fn on_friend_online(&self, ticket: &str, online: bool);
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Friend {
    pub name: String,
    pub ticket: String,
    #[serde(default)]
    pub remark: String,
    #[serde(default)]
    pub peer_id: String,
    #[serde(default)]
    pub chat_nickname: String,
}

#[derive(Debug, Clone)]
pub struct SendReport {
    pub bytes: u64,
    pub elapsed: Duration,
    pub mbps: f64,
}

// ---------- secret key persistence ----------
fn load_secret_key(dir: &Path) -> Option<iroh::SecretKey> {
    let path = dir.join(SECRET_KEY_FILE);
    let bytes = std::fs::read(&path).ok()?;
    if bytes.len() != 32 {
        log::warn!("[core] secret key file is {} bytes, expected 32", bytes.len());
        return None;
    }
    let arr: [u8; 32] = bytes.as_slice().try_into().ok()?;
    Some(iroh::SecretKey::from_bytes(&arr))
}

fn save_secret_key(dir: &Path, key: &iroh::SecretKey) {
    let path = dir.join(SECRET_KEY_FILE);
    if let Err(e) = std::fs::write(&path, key.to_bytes()) {
        log::error!("[core] failed to save secret key: {e}");
    }
}

fn generate_and_save_secret_key(dir: &Path) -> iroh::SecretKey {
    let key = iroh::SecretKey::generate();
    save_secret_key(dir, &key);
    key
}

// ---------- friend persistence ----------
const FRIENDS_FILE: &str = "friends.json";

fn load_friends(dir: &Path) -> Vec<Friend> {
    let path = dir.join(FRIENDS_FILE);
    let mut friends: Vec<Friend> = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    // Fill missing peer_id for existing friends
    for f in &mut friends {
        if f.peer_id.is_empty() {
            f.peer_id = ticket_to_peer_id(&f.ticket).unwrap_or_default();
        }
    }
    friends
}

fn ticket_to_peer_id(ticket: &str) -> Option<String> {
    ticket.trim().parse::<EndpointTicket>().ok().map(|t| t.endpoint_addr().id.fmt_short().to_string())
}

fn save_friends(dir: &Path, friends: &[Friend]) {
    let path = dir.join(FRIENDS_FILE);
    if let Ok(json) = serde_json::to_string_pretty(friends) {
        if let Err(e) = std::fs::write(&path, json) {
            log::error!("[core] failed to save friends: {e}");
        }
    }
}

pub fn update_friend_ticket_by_id(
    friends: &Arc<Mutex<Vec<Friend>>>,
    outdir: &Path,
    new_ticket: &str,
) -> Option<String> {
    let Ok(t) = new_ticket.parse::<EndpointTicket>() else {
        log::warn!("[core] update_friend_ticket_by_id: cannot parse new ticket");
        return None;
    };
    let peer_id = t.endpoint_addr().id.to_string();
    let mut list = friends.lock().unwrap();
    for f in list.iter_mut() {
        if f.ticket == new_ticket {
            return None;
        }
        if let Ok(ft) = f.ticket.parse::<EndpointTicket>() {
            if ft.endpoint_addr().id.to_string() == peer_id {
                let old = f.ticket.clone();
                log::info!("[core] updating ticket for friend '{}' (old len={}, new len={})", f.name, old.len(), new_ticket.len());
                f.ticket = new_ticket.to_string();
                f.peer_id = ticket_to_peer_id(new_ticket).unwrap_or_default();
                save_friends(outdir, &list);
                return Some(old);
            }
        }
    }
    None
}

pub fn find_friend_name_by_ticket(friends: &Arc<Mutex<Vec<Friend>>>, ticket: &str) -> Option<String> {
    let list = friends.lock().unwrap();
    list.iter().find(|f| f.ticket == ticket).map(|f| f.name.clone())
}

pub fn find_friend_by_peer_id(friends: &Arc<Mutex<Vec<Friend>>>, peer_id: &str) -> Option<Friend> {
    let list = friends.lock().unwrap();
    for f in list.iter() {
        if f.peer_id == peer_id {
            return Some(f.clone());
        }
    }
    None
}

// ---------- node ----------
pub struct Node {
    endpoint: Endpoint,
    _router: Router,
    outdir: PathBuf,
    recv: Arc<Mutex<Option<Arc<dyn RecvHandler>>>>,
    chat: Arc<Mutex<Option<Arc<dyn ChatHandler>>>>,
    ticket_sync: Arc<Mutex<Option<Arc<dyn TicketSyncHandler>>>>,
    friend_handler: Arc<Mutex<Option<Arc<dyn FriendHandler>>>>,
    friends: Arc<Mutex<Vec<Friend>>>,
    gossip: Arc<Mutex<Option<Gossip>>>,
    gossip_chat: Arc<Mutex<Option<Arc<Chat>>>>,
    nickname: Arc<Mutex<String>>,
    // v1.2.1 shared directory
    shared_dir: Arc<Mutex<Option<PathBuf>>>,
}

impl Node {
    pub async fn start(outdir: PathBuf) -> Result<Self> {
        Self::start_with(outdir, &[]).await
    }

    pub async fn start_with(outdir: PathBuf, extra_relays: &[String]) -> Result<Self> {
        log::info!("[core] step 1: Endpoint::bind");
        let secret_key = load_secret_key(&outdir).unwrap_or_else(|| {
            log::info!("[core] no persisted secret key, generating new one");
            generate_and_save_secret_key(&outdir)
        });
        let mut builder = Endpoint::builder(presets::N0).secret_key(secret_key);
        if !extra_relays.is_empty() {
            let mut urls: Vec<iroh::RelayUrl> = iroh::RelayMode::Default.relay_map().urls();
            for r in extra_relays {
                match r.parse::<iroh::RelayUrl>() {
                    Ok(url) => {
                        log::info!("[core] adding custom relay: {r}");
                        urls.push(url);
                    }
                    Err(e) => log::warn!("[core] invalid relay URL {r}: {e}"),
                }
            }
            builder = builder.relay_mode(iroh::RelayMode::custom(urls));
        }
        let endpoint = builder.bind().await?;
        log::info!("[core] step 2: bind done, online deferred to caller");

        let recv: Arc<Mutex<Option<Arc<dyn RecvHandler>>>> = Arc::new(Mutex::new(None));
        let chat: Arc<Mutex<Option<Arc<dyn ChatHandler>>>> = Arc::new(Mutex::new(None));
        let ticket_sync: Arc<Mutex<Option<Arc<dyn TicketSyncHandler>>>> = Arc::new(Mutex::new(None));
        let friend_handler: Arc<Mutex<Option<Arc<dyn FriendHandler>>>> = Arc::new(Mutex::new(None));
        let friends: Arc<Mutex<Vec<Friend>>> = Arc::new(Mutex::new(load_friends(&outdir)));
        let nickname: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));
        // shared directory state
        let shared_dir: Arc<Mutex<Option<PathBuf>>> = Arc::new(Mutex::new(None));

        let gossip = Gossip::builder().spawn(endpoint.clone());
        let gossip_arc = Arc::new(Mutex::new(Some(gossip)));

        let echo_handler = EchoHandler {
            ticket_sync: ticket_sync.clone(),
            my_ticket: EndpointTicket::new(endpoint.addr()).to_string(),
        };
        let file_handler = FileHandler {
            outdir: outdir.clone(),
            recv: recv.clone(),
        };
        let chat_handler = ChatHandlerImpl { chat: chat.clone(), friends: friends.clone(), outdir: outdir.clone() };
        let dir_listing_handler = DirListingHandler {
            shared_dir: shared_dir.clone(),
        };
        let download_handler = DownloadHandler {
            shared_dir: shared_dir.clone(),
        };

        let router = Router::builder(endpoint.clone())
            .accept(ECHO_ALPN, echo_handler)
            .accept(FILE_ALPN, file_handler)
            .accept(CHAT_ALPN, chat_handler)
            .accept(GOSSIP_ALPN, gossip_arc.lock().unwrap().clone().unwrap())
            .accept(DIR_ALPN, dir_listing_handler)
            .accept(DOWNLOAD_ALPN, download_handler)
            .spawn();
        log::info!("[core] step 3: router spawned with shared directory handlers");
        Ok(Node {
            endpoint,
            _router: router,
            outdir,
            recv,
            chat,
            ticket_sync,
            friend_handler,
            friends,
            gossip: gossip_arc,
            gossip_chat: Arc::new(Mutex::new(None)),
            nickname,
            shared_dir,
        })
    }

    pub fn ticket(&self) -> String {
        EndpointTicket::new(self.endpoint.addr()).to_string()
    }

    pub async fn wait_online(&self) {
        self.endpoint.online().await;
    }

    pub async fn wait_for_relay(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            let addr = self.endpoint.addr();
            if addr.addrs.iter().any(|a| matches!(a, iroh::TransportAddr::Relay(_))) {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }

    pub fn outdir(&self) -> &Path {
        &self.outdir
    }

    pub fn set_recv_handler(&self, h: Arc<dyn RecvHandler>) {
        *self.recv.lock().unwrap() = Some(h);
    }

    pub fn set_chat_handler(&self, h: Arc<dyn ChatHandler>) {
        *self.chat.lock().unwrap() = Some(h);
    }

    pub fn set_nickname(&self, name: String) {
        *self.nickname.lock().unwrap() = name;
    }

    pub fn set_ticket_sync_handler(&self, h: Arc<dyn TicketSyncHandler>) {
        *self.ticket_sync.lock().unwrap() = Some(h);
    }

    pub async fn send_msg(&self, ticket: &str, text: &str) -> Result<()> {
        let t: EndpointTicket = ticket
            .parse()
            .map_err(|e| anyhow!("parse ticket: {e}"))?;
        let addr = t.endpoint_addr().clone();
        log::info!("[chat] connecting to peer for chat");
        let conn = self.endpoint.connect(addr, CHAT_ALPN).await?;
        log::info!("[chat] connected, opening bi-stream");
        let (mut send, mut recv) = conn.open_bi().await?;
        let my_ticket = EndpointTicket::new(self.endpoint.addr()).to_string();
        let ticket_bytes = my_ticket.as_bytes();
        send.write_all(&(ticket_bytes.len() as u32).to_be_bytes()).await?;
        send.write_all(ticket_bytes).await?;
        let nick = self.nickname.lock().unwrap().clone();
        let nick_bytes = nick.as_bytes();
        send.write_all(&(nick_bytes.len() as u32).to_be_bytes()).await?;
        send.write_all(nick_bytes).await?;
        let bytes = text.as_bytes();
        send.write_all(&(bytes.len() as u32).to_be_bytes()).await?;
        send.write_all(bytes).await?;
        send.finish()?;
        log::info!("[chat] message sent, {} bytes", bytes.len());
        let _ = recv.read_to_end(16).await;
        Ok(())
    }

    pub async fn stop(self) {
        // 1. drop gossip chat first — triggers Chat::Drop which sets AtomicBool + aborts receiver task
        drop(self.gossip_chat.lock().unwrap().take());
        // 2. drop gossip to release all subscriptions
        drop(self.gossip.lock().unwrap().take());
        // 3. give receiver task a moment to observe the shutdown flag
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        // 4. shut down router with timeout
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(3),
            self._router.shutdown(),
        )
        .await;
        // 5. close endpoint with timeout
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            self.endpoint.close(),
        )
        .await;
    }

    pub async fn ping(&self, ticket: &str) -> Result<Duration> {
        let t: EndpointTicket = ticket
            .parse()
            .map_err(|e| anyhow!("parse ticket: {e}"))?;
        let addr = t.endpoint_addr().clone();
        let conn = self.endpoint.connect(addr, ECHO_ALPN).await?;
        let (mut send, mut recv) = conn.open_bi().await?;
        let payload = b"transfile-ping";
        let start = Instant::now();
        send.write_all(payload).await?;
        send.finish()?;
        let resp = recv.read_to_end(64).await?;
        let dt = start.elapsed();
        if resp != payload {
            return Err(anyhow!("echo mismatch"));
        }
        let my_ticket = self.ticket();
        log::info!("[ping] syncing our ticket ({} bytes) to peer", my_ticket.len());
        let (mut ts, mut tr) = conn.open_bi().await?;
        let tb = my_ticket.as_bytes();
        ts.write_all(&(tb.len() as u32).to_be_bytes()).await?;
        ts.write_all(tb).await?;
        ts.finish()?;
        let mut reply = tr.read_to_end(8192).await?;
        if reply.len() >= 2 && &reply[..2] == b"OK" {
            reply.drain(0..2);
            if reply.len() >= 4 {
                let mut b4 = [0u8; 4];
                b4.copy_from_slice(&reply[..4]);
                let tlen = u32::from_be_bytes(b4) as usize;
                if tlen > 0 && tlen <= 8192 && reply.len() >= 4 + tlen {
                    let peer_ticket = String::from_utf8_lossy(&reply[4..4 + tlen]).to_string();
                    log::info!("[ping] received peer ticket reply, len={}", peer_ticket.len());
                    if let Some(h) = self.ticket_sync.lock().unwrap().as_ref() {
                        h.on_peer_ticket(&peer_ticket);
                    }
                }
            }
        }
        conn.close(0u32.into(), b"bye");
        Ok(dt)
    }

    pub fn regenerate_ticket(&self) {
        log::info!("[core] regenerating secret key (ticket will change on restart)");
        generate_and_save_secret_key(&self.outdir);
    }

    // ---------- friend management ----------

    pub fn set_friend_handler(&self, h: Arc<dyn FriendHandler>) {
        *self.friend_handler.lock().unwrap() = Some(h);
    }

    pub fn add_friend(&self, name: &str, ticket: &str) -> Result<()> {
        let mut friends = self.friends.lock().unwrap();
        if friends.iter().any(|f| f.ticket == ticket) {
            return Err(anyhow!("friend with this ticket already exists"));
        }
        let peer_id = ticket_to_peer_id(ticket).unwrap_or_default();
        friends.push(Friend {
            name: name.to_string(),
            ticket: ticket.to_string(),
            remark: String::new(),
            peer_id,
            chat_nickname: String::new(),
        });
        save_friends(&self.outdir, &friends);
        log::info!("[core] added friend: {name}");
        Ok(())
    }

    pub fn remove_friend(&self, ticket: &str) -> Result<()> {
        let mut friends = self.friends.lock().unwrap();
        let before = friends.len();
        friends.retain(|f| f.ticket != ticket);
        if friends.len() == before {
            return Err(anyhow!("friend not found"));
        }
        save_friends(&self.outdir, &friends);
        Ok(())
    }

    pub fn get_friends(&self) -> Vec<Friend> {
        self.friends.lock().unwrap().clone()
    }

    pub fn friends_arc(&self) -> Arc<Mutex<Vec<Friend>>> {
        self.friends.clone()
    }

    pub fn update_friend(&self, ticket: &str, name: Option<&str>, remark: Option<&str>) -> Result<()> {
        let mut friends = self.friends.lock().unwrap();
        let f = friends
            .iter_mut()
            .find(|f| f.ticket == ticket)
            .ok_or_else(|| anyhow!("friend not found"))?;
        if let Some(n) = name {
            f.name = n.to_string();
        }
        if let Some(r) = remark {
            f.remark = r.to_string();
        }
        save_friends(&self.outdir, &friends);
        log::info!("[core] updated friend: {ticket}");
        Ok(())
    }

    /// Update a friend's chat nickname by their peer_id (fmt_short).
    /// Called when a direct message arrives with the sender's nickname.
    pub fn update_friend_chat_nickname(&self, peer_id: &str, nickname: &str) {
        if nickname.is_empty() {
            return;
        }
        let mut friends = self.friends.lock().unwrap();
        for f in friends.iter_mut() {
            if f.peer_id == peer_id {
                if f.chat_nickname != nickname {
                    f.chat_nickname = nickname.to_string();
                    log::info!("[core] updated chat_nickname for friend '{}' -> {}", f.name, nickname);
                }
                break;
            }
        }
        save_friends(&self.outdir, &friends);
    }

    pub fn update_friend_ticket_by_id(&self, new_ticket: &str) -> Option<String> {
        update_friend_ticket_by_id(&self.friends, &self.outdir, new_ticket)
    }

    pub async fn check_friend_online(&self, ticket: &str) -> bool {
        let online = self.ping(ticket).await.is_ok();
        let current_ticket = if online {
            let peer_id = match ticket.parse::<EndpointTicket>() {
                Ok(t) => t.endpoint_addr().id,
                Err(_) => return online,
            };
            self.friends.lock().unwrap()
                .iter()
                .find(|f| {
                    f.ticket.parse::<EndpointTicket>()
                        .map(|ft| ft.endpoint_addr().id == peer_id)
                        .unwrap_or(false)
                })
                .map(|f| f.ticket.clone())
        } else {
            None
        };
        let current_ticket = current_ticket.as_deref().unwrap_or(ticket);
        if let Some(h) = self.friend_handler.lock().unwrap().as_ref() {
            h.on_friend_online(current_ticket, online);
        }
        online
    }

    pub async fn check_all_friends(&self) {
        let tickets: Vec<String> = {
            self.friends.lock().unwrap().iter().map(|f| f.ticket.clone()).collect()
        };
        let futs: Vec<_> = tickets.iter().map(|t| self.check_friend_online(t)).collect();
        let results: Vec<bool> = join_all(futs).await;
        let _ = results;
    }

    pub async fn send_file(
        &self,
        ticket: &str,
        path: &Path,
        progress: Option<Arc<dyn Progress>>,
    ) -> Result<SendReport> {
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| anyhow!("invalid file name"))?
            .to_string();
        self.send_named(ticket, path, &name, progress).await
    }

    async fn send_named(
        &self,
        ticket: &str,
        path: &Path,
        name: &str,
        progress: Option<Arc<dyn Progress>>,
    ) -> Result<SendReport> {
        let t: EndpointTicket = ticket
            .parse()
            .map_err(|e| anyhow!("parse ticket: {e}"))?;
        let addr = t.endpoint_addr().clone();

        let meta = tokio::fs::metadata(path).await?;
        if !meta.is_file() {
            return Err(anyhow!("not a regular file: {}", path.display()));
        }
        let size = meta.len();

        let conn = self.endpoint.connect(addr, FILE_ALPN).await?;
        let (mut send, mut recv) = conn.open_bi().await?;
        write_header(&mut send, name, size).await?;

        let mut f = tokio::fs::File::open(path).await?;
        let mut chunk = vec![0u8; CHUNK_SIZE];
        let mut sent = 0u64;
        let mut crc = 0u32;
        let start = Instant::now();
        loop {
            let n = f.read(&mut chunk).await?;
            if n == 0 {
                break;
            }
            send.write_all(&chunk[..n]).await?;
            crc = crc32_update(crc, &chunk[..n]);
            sent += n as u64;
            if let Some(p) = &progress {
                p.on_progress(sent, size);
            }
        }
        send.write_all(&crc.to_be_bytes()).await?;
        send.finish()?;
        let _ = recv.read_to_end(16).await;
        let dt = start.elapsed();
        let mbps = (size as f64 * 8.0) / dt.as_secs_f64().max(1e-9) / 1_000_000.0;

        conn.close(0u32.into(), b"done");
        Ok(SendReport {
            bytes: size,
            elapsed: dt,
            mbps,
        })
    }

    pub async fn send_dir(
        &self,
        ticket: &str,
        root: &Path,
        progress: Option<Arc<dyn DirProgress>>,
    ) -> Result<Vec<SendReport>> {
        let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        let mut files = Vec::new();
        collect_files(&root, &root, &mut files)?;
        let mut reports = Vec::with_capacity(files.len());
        for (path, rel) in files {
            if let Some(p) = &progress {
                p.on_file_start(&rel.to_string_lossy());
            }
            let r = self.send_named(ticket, &path, &rel.to_string_lossy(), None).await?;
            if let Some(p) = &progress {
                p.on_file_done(&rel.to_string_lossy(), &r);
            }
            reports.push(r);
        }
        Ok(reports)
    }

    // ---------- gossip group chat ----------

    pub async fn join_group_chat(
        &self,
        topic: TopicId,
        bootstrap_tickets: &[String],
        handler: Arc<dyn crate::chat::ChatHandler>,
        group_id: String,
    ) -> Result<()> {
        // drop old chat first so its receiver loop shuts down before we start a new one
        if self.gossip_chat.lock().unwrap().take().is_some() {
            tokio::time::sleep(std::time::Duration::from_millis(600)).await;
        }

        let gossip = self.gossip.lock().unwrap().clone().ok_or_else(|| {
            anyhow!("gossip not available")
        })?;
        let mut peer_ids = Vec::new();
        for t in bootstrap_tickets {
            if let Ok(ticket) = t.parse::<EndpointTicket>() {
                peer_ids.push(ticket.endpoint_addr().id);
            }
        }
        let chat = Chat::start(gossip, self.endpoint.clone(), topic, peer_ids, handler, group_id).await?;
        *self.gossip_chat.lock().unwrap() = Some(Arc::new(chat));
        Ok(())
    }

    pub async fn send_group_text(&self, text: &str) -> Result<()> {
        let chat = self.gossip_chat.lock().unwrap().clone();
        if let Some(c) = chat {
            c.send_text(text).await?;
        }
        Ok(())
    }

    pub async fn announce_group(&self, name: &str, device_type: &str) -> Result<()> {
        let chat = self.gossip_chat.lock().unwrap().clone();
        if let Some(c) = chat {
            c.announce(name, device_type).await?;
        }
        Ok(())
    }

    pub async fn get_group_members(&self) -> Vec<(String, String, bool)> {
        let chat = self.gossip_chat.lock().unwrap().clone();
        match chat {
            Some(c) => c.peers_with_status().await,
            None => Vec::new(),
        }
    }

    pub fn get_self_peer_id(&self) -> Option<String> {
        self.gossip_chat.lock().unwrap().as_ref().map(|c| c.self_peer_id())
    }

    pub fn topic_from_passphrase(s: &str) -> TopicId {
        let hash = blake3::hash(s.as_bytes());
        TopicId::from_bytes(hash.into())
    }

    // ---------- v1.2.1 shared directory ----------

    /// Enable sharing of a directory. Remote peers can browse and download from it.
    pub fn set_shared_dir(&self, path: &Path) -> Result<()> {
        let canonical = path.canonicalize().map_err(|e| anyhow!("cannot access path: {e}"))?;
        if !canonical.is_dir() {
            return Err(anyhow!("not a directory: {}", path.display()));
        }
        *self.shared_dir.lock().unwrap() = Some(canonical.clone());
        log::info!("[share] shared directory enabled: {}", canonical.display());
        Ok(())
    }

    /// Disable directory sharing.
    pub fn clear_shared_dir(&self) {
        *self.shared_dir.lock().unwrap() = None;
        log::info!("[share] shared directory disabled");
    }

    /// Whether directory sharing is currently enabled.
    pub fn is_sharing(&self) -> bool {
        self.shared_dir.lock().unwrap().is_some()
    }

    /// Get the current shared directory path, if sharing is enabled.
    pub fn get_shared_dir(&self) -> Option<PathBuf> {
        self.shared_dir.lock().unwrap().clone()
    }

    /// List a remote peer's shared directory contents.
    /// Returns JSON bytes with the directory listing.
    pub async fn list_remote_dir(&self, ticket: &str, path: &str) -> Result<Vec<u8>> {
        let t: EndpointTicket = ticket
            .parse()
            .map_err(|e| anyhow!("parse ticket: {e}"))?;
        let addr = t.endpoint_addr().clone();
        let conn = self.endpoint.connect(addr, DIR_ALPN).await?;
        let (mut send, mut recv) = conn.open_bi().await?;

        let request = crate::proto::DirListRequest { path: path.to_string() };
        let json = serde_json::to_vec(&request)?;
        send.write_all(&(json.len() as u32).to_be_bytes()).await?;
        send.write_all(&json).await?;
        send.finish()?;

        let mut len_buf = [0u8; 4];
        recv.read_exact(&mut len_buf).await?;
        let resp_len = u32::from_be_bytes(len_buf) as usize;
        if resp_len > 65536 {
            return Err(anyhow!("response too large: {resp_len}"));
        }
        let mut resp_buf = vec![0u8; resp_len];
        recv.read_exact(&mut resp_buf).await?;

        conn.close(0u32.into(), b"done");
        Ok(resp_buf)
    }

    /// Download a file from a remote peer's shared directory.
    /// Saves to the local outdir and returns the saved path.
    pub async fn download_from_remote(
        &self,
        ticket: &str,
        remote_path: &str,
        save_relpath: Option<&str>,
        progress: Option<Arc<dyn Progress>>,
    ) -> Result<SendReport> {
        let t: EndpointTicket = ticket
            .parse()
            .map_err(|e| anyhow!("parse ticket: {e}"))?;
        let addr = t.endpoint_addr().clone();
        let conn = self.endpoint.connect(addr, DOWNLOAD_ALPN).await?;
        let (mut send, mut recv) = conn.open_bi().await?;

        let request = crate::proto::DownloadRequest { path: remote_path.to_string() };
        let json = serde_json::to_vec(&request)?;
        send.write_all(&(json.len() as u32).to_be_bytes()).await?;
        send.write_all(&json).await?;

        // Read response header: [u32 response_type] where 0=ok, 1=error
        let mut rt = [0u8; 4];
        recv.read_exact(&mut rt).await?;
        let resp_type = u32::from_be_bytes(rt);
        if resp_type == 1 {
            let mut err_len = [0u8; 4];
            recv.read_exact(&mut err_len).await?;
            let elen = u32::from_be_bytes(err_len) as usize;
            let mut err_buf = vec![0u8; elen.min(4096)];
            recv.read_exact(&mut err_buf).await?;
            let err_msg = String::from_utf8_lossy(&err_buf);
            return Err(anyhow!("remote error: {err_msg}"));
        }
        // Read file header (same as FILE_ALPN) and data with CRC32
        let (name, size) = read_header(&mut recv).await?;
        let safe_name = crate::proto::safe_name(&name);
        let outpath = match save_relpath {
            Some(rel) => {
                let dest = self.outdir.join(crate::proto::safe_rel_path(rel));
                if let Some(parent) = dest.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                unique_path(&dest)
            }
            None => unique_path(&self.outdir.join(&safe_name)),
        };

        let mut file = tokio::fs::File::create(&outpath).await?;
        let mut remaining = size;
        let mut chunk = vec![0u8; CHUNK_SIZE];
        let mut got = 0u64;
        let mut crc = 0u32;
        let start = Instant::now();
        while remaining > 0 {
            let n = std::cmp::min(remaining, chunk.len() as u64) as usize;
            recv.read_exact(&mut chunk[..n]).await?;
            file.write_all(&chunk[..n]).await?;
            crc = crate::proto::crc32_update(crc, &chunk[..n]);
            remaining -= n as u64;
            got += n as u64;
            if let Some(p) = &progress {
                p.on_progress(got, size);
            }
        }
        file.flush().await?;
        let mut crc_buf = [0u8; 4];
        recv.read_exact(&mut crc_buf).await?;
        let expected = u32::from_be_bytes(crc_buf);
        if expected != crc {
            let _ = tokio::fs::remove_file(&outpath).await;
            return Err(anyhow!("CRC32 mismatch for {safe_name}: expected {expected:#010x}, got {crc:#010x}"));
        }
        let dt = start.elapsed();
        let mbps = (size as f64 * 8.0) / dt.as_secs_f64().max(1e-9) / 1_000_000.0;
        send.write_all(b"OK").await?;
        send.finish()?;
        conn.close(0u32.into(), b"done");
        log::info!("[download] remote file '{safe_name}' saved to {}", outpath.display());
        Ok(SendReport {
            bytes: size,
            elapsed: dt,
            mbps,
        })
    }

    /// Recursively walk a remote directory tree and return all file paths.
    async fn walk_remote_dir(&self, ticket: &str, path: &str) -> Result<Vec<String>> {
        let mut files = Vec::new();
        let resp_bytes = self.list_remote_dir(ticket, path).await?;
        let resp: crate::proto::DirListResponse = serde_json::from_slice(&resp_bytes)
            .map_err(|e| anyhow!("parse dir listing: {e}"))?;
        for entry in resp.entries {
            let full = if path.is_empty() {
                entry.name.clone()
            } else {
                format!("{}/{}", path, entry.name)
            };
            if entry.is_dir {
                let sub = Box::pin(self.walk_remote_dir(ticket, &full)).await?;
                files.extend(sub);
            } else {
                files.push(full);
            }
        }
        Ok(files)
    }

    /// Download an entire remote directory (or single file) recursively.
    pub async fn download_dir_from_remote(
        &self,
        ticket: &str,
        path: &str,
        progress: Option<Arc<dyn DirProgress>>,
    ) -> Result<serde_json::Value> {
        let all_files = Box::pin(self.walk_remote_dir(ticket, path)).await?;
        if all_files.is_empty() {
            return Ok(serde_json::json!({ "files": 0, "bytes": 0, "elapsed_ms": 0, "mbps": 0.0 }));
        }
        let total = all_files.len() as u64;
        let start = Instant::now();
        let mut total_bytes: u64 = 0;

        for fpath in &all_files {
            if let Some(p) = &progress {
                p.on_file_start(fpath);
            }
            let report = self.download_from_remote(ticket, fpath, Some(fpath), Option::<Arc<dyn Progress>>::None).await?;
            total_bytes += report.bytes;
            if let Some(p) = &progress {
                p.on_file_done(fpath, &report);
            }
        }
        let elapsed = start.elapsed();
        let mbps = (total_bytes as f64 * 8.0) / elapsed.as_secs_f64().max(1e-9) / 1_000_000.0;

        Ok(serde_json::json!({
            "files": total,
            "bytes": total_bytes,
            "elapsed_ms": elapsed.as_millis() as u64,
            "mbps": mbps,
        }))
    }
}

// ---------- protocol handlers ----------

#[derive(Clone)]
struct EchoHandler {
    ticket_sync: Arc<Mutex<Option<Arc<dyn TicketSyncHandler>>>>,
    my_ticket: String,
}

impl std::fmt::Debug for EchoHandler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EchoHandler").finish()
    }
}

impl ProtocolHandler for EchoHandler {
    async fn accept(&self, conn: Connection) -> Result<(), AcceptError> {
        let (mut send, mut recv) = conn.accept_bi().await?;
        tokio::io::copy(&mut recv, &mut send)
            .await
            .map_err(AcceptError::from)?;
        send.finish().map_err(eof)?;

        let ts_handler = self.ticket_sync.clone();
        let my_ticket = self.my_ticket.clone();
        let conn2 = conn.clone();
        tokio::spawn(async move {
            let Ok((mut s2, mut r2)) = conn2.accept_bi().await else {
                return;
            };
            let mut b4 = [0u8; 4];
            if r2.read_exact(&mut b4).await.is_err() {
                return;
            }
            let len = u32::from_be_bytes(b4) as usize;
            if len > 8192 {
                let _ = s2.write_all(b"NO").await;
                return;
            }
            let mut buf = vec![0u8; len];
            if r2.read_exact(&mut buf).await.is_err() {
                return;
            }
            let ticket = String::from_utf8_lossy(&buf).to_string();
            log::info!("[echo] received peer ticket via sync, len={len}");
            if let Some(h) = ts_handler.lock().unwrap().as_ref() {
                h.on_peer_ticket(&ticket);
            }
            let _ = s2.write_all(b"OK").await;
            let tb = my_ticket.as_bytes();
            let _ = s2.write_all(&(tb.len() as u32).to_be_bytes()).await;
            let _ = s2.write_all(tb).await;
            let _ = s2.finish();
        });
        conn.closed().await;
        Ok(())
    }
}

#[derive(Clone)]
struct ChatHandlerImpl {
    chat: Arc<Mutex<Option<Arc<dyn ChatHandler>>>>,
    friends: Arc<Mutex<Vec<Friend>>>,
    outdir: PathBuf,
}

impl std::fmt::Debug for ChatHandlerImpl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChatHandlerImpl").finish()
    }
}

impl ProtocolHandler for ChatHandlerImpl {
    async fn accept(&self, conn: Connection) -> Result<(), AcceptError> {
        log::info!("[chat] accept: incoming chat connection");
        let from_id = conn.remote_id().fmt_short().to_string();
        let (mut send, mut recv) = conn.accept_bi().await?;
        let mut tb4 = [0u8; 4];
        recv.read_exact(&mut tb4).await.map_err(eof)?;
        let tlen = u32::from_be_bytes(tb4) as usize;
        let mut tbuf = vec![0u8; tlen.min(2048)];
        recv.read_exact(&mut tbuf).await.map_err(eof)?;
        let sender_ticket = String::from_utf8_lossy(&tbuf).to_string();
        // Read sender nickname
        let mut nb4 = [0u8; 4];
        recv.read_exact(&mut nb4).await.map_err(eof)?;
        let nlen = u32::from_be_bytes(nb4) as usize;
        let mut nbuf = vec![0u8; nlen.min(256)];
        recv.read_exact(&mut nbuf).await.map_err(eof)?;
        let sender_nick = String::from_utf8_lossy(&nbuf).to_string();
        let mut b4 = [0u8; 4];
        recv.read_exact(&mut b4).await.map_err(eof)?;
        let len = u32::from_be_bytes(b4) as usize;
        if len > 65536 {
            return Err(AcceptError::from(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "message too long",
            )));
        }
        let mut buf = vec![0u8; len];
        recv.read_exact(&mut buf).await.map_err(eof)?;
        let text = String::from_utf8_lossy(&buf).to_string();
        // Send OK response FIRST so sender doesn't hang if on_message fails
        send.write_all(b"OK").await.map_err(eof)?;
        send.finish().map_err(eof)?;
        // Auto-update friend's chat nickname from direct message
        if !sender_nick.is_empty() {
            let mut friends = self.friends.lock().unwrap_or_else(|e| e.into_inner());
            let mut changed = false;
            for f in friends.iter_mut() {
                if f.peer_id == from_id {
                    if f.chat_nickname != sender_nick {
                        f.chat_nickname = sender_nick.clone();
                        changed = true;
                    }
                    break;
                }
            }
            if changed {
                save_friends(&self.outdir, &friends);
            }
        }
        // Call handler (wrapped in catch_unwind to prevent panics from breaking accept)
        if let Some(h) = self.chat.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                h.on_message(&from_id, &text, &sender_ticket, &sender_nick);
            }));
        }
        Ok(())
    }
}

#[derive(Clone)]
struct FileHandler {
    outdir: PathBuf,
    recv: Arc<Mutex<Option<Arc<dyn RecvHandler>>>>,
}

impl std::fmt::Debug for FileHandler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileHandler")
            .field("outdir", &self.outdir)
            .finish()
    }
}

impl ProtocolHandler for FileHandler {
    async fn accept(&self, conn: Connection) -> Result<(), AcceptError> {
        let (mut send, mut recv) = conn.accept_bi().await?;
        let (name, size) = read_header(&mut recv).await.map_err(AcceptError::from)?;
        let rel = crate::proto::safe_rel_path(&name);
        let display = rel.display().to_string();

        let outpath = unique_path(&self.outdir.join(&rel));
        if let Some(parent) = outpath.parent() {
            std::fs::create_dir_all(parent).ok();
        }
        let handler = self.recv.lock().unwrap().clone();

        if let Some(h) = &handler {
            h.on_start(&display, size);
        }
        let mut file = tokio::fs::File::create(&outpath)
            .await
            .map_err(AcceptError::from)?;
        let mut remaining = size;
        let mut chunk = vec![0u8; CHUNK_SIZE];
        let mut got = 0u64;
        let mut crc = 0u32;
        while remaining > 0 {
            let n = std::cmp::min(remaining, chunk.len() as u64) as usize;
            recv.read_exact(&mut chunk[..n]).await.map_err(eof)?;
            file.write_all(&chunk[..n])
                .await
                .map_err(AcceptError::from)?;
            crc = crc32_update(crc, &chunk[..n]);
            remaining -= n as u64;
            got += n as u64;
            if let Some(h) = &handler {
                h.on_progress(&display, got, size);
            }
        }
        file.flush().await.map_err(AcceptError::from)?;
        let mut crc_buf = [0u8; 4];
        recv.read_exact(&mut crc_buf).await.map_err(eof)?;
        let expected = u32::from_be_bytes(crc_buf);
        if expected != crc {
            log::error!(
                "[recv] CRC32 mismatch for {display}: expected {expected:#010x}, got {crc:#010x}"
            );
            let _ = tokio::fs::remove_file(&outpath).await;
            return Err(AcceptError::from(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("CRC32 mismatch for {display}"),
            )));
        }
        if let Some(h) = &handler {
            h.on_done(&display, size, &outpath.to_string_lossy());
        }
        send.write_all(b"OK").await.map_err(eof)?;
        send.finish().map_err(eof)?;
        conn.closed().await;
        Ok(())
    }
}

// ---------- v1.2.1 shared directory handlers ----------

/// Handler for DIR_ALPN: remote directory listing.
#[derive(Clone)]
struct DirListingHandler {
    shared_dir: Arc<Mutex<Option<PathBuf>>>,
}

impl std::fmt::Debug for DirListingHandler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DirListingHandler").finish()
    }
}

impl ProtocolHandler for DirListingHandler {
    async fn accept(&self, conn: Connection) -> Result<(), AcceptError> {
        let from_id = conn.remote_id().fmt_short();
        log::info!("[dir] dir listing request from {from_id}");

        let (mut send, mut recv) = conn.accept_bi().await?;

        let mut len_buf = [0u8; 4];
        recv.read_exact(&mut len_buf).await.map_err(eof)?;
        let req_len = u32::from_be_bytes(len_buf) as usize;
        if req_len > 4096 {
            return Err(AcceptError::from(std::io::Error::new(
                std::io::ErrorKind::InvalidData, "request too large",
            )));
        }
        let mut req_buf = vec![0u8; req_len];
        recv.read_exact(&mut req_buf).await.map_err(eof)?;

        let request: crate::proto::DirListRequest = match serde_json::from_slice(&req_buf) {
            Ok(r) => r,
            Err(e) => {
                let resp = crate::proto::DirListResponse {
                    entries: Vec::new(),
                    error: Some(format!("invalid request: {e}")),
                };
                let json = serde_json::to_vec(&resp).map_err(|_| eof("json"))?;
                send.write_all(&(json.len() as u32).to_be_bytes()).await.map_err(eof)?;
                send.write_all(&json).await.map_err(eof)?;
                send.finish().map_err(eof)?;
                return Ok(());
            }
        };

        let response = {
            let guard = self.shared_dir.lock().unwrap();
            match guard.as_ref() {
                Some(shared_root) => {
                    let resp = list_directory(shared_root, &request.path);
                    if resp.error.is_some() {
                        log::warn!("[dir] listing error for '{}': {:?}", request.path, resp.error);
                    }
                    resp
                }
                None => crate::proto::DirListResponse {
                    entries: Vec::new(),
                    error: Some("directory sharing is disabled".to_string()),
                },
            }
        };

        let json = serde_json::to_vec(&response).map_err(|e| eof(e))?;
        send.write_all(&(json.len() as u32).to_be_bytes()).await.map_err(eof)?;
        send.write_all(&json).await.map_err(eof)?;
        send.finish().map_err(eof)?;
        conn.closed().await;
        log::info!("[dir] sent {} entries to {from_id}", response.entries.len());
        Ok(())
    }
}

/// Handler for DOWNLOAD_ALPN: remote file download from shared directory.
#[derive(Clone)]
struct DownloadHandler {
    shared_dir: Arc<Mutex<Option<PathBuf>>>,
}

impl std::fmt::Debug for DownloadHandler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DownloadHandler").finish()
    }
}

impl ProtocolHandler for DownloadHandler {
    async fn accept(&self, conn: Connection) -> Result<(), AcceptError> {
        let from_id = conn.remote_id().fmt_short();
        log::info!("[download] download request from {from_id}");

        let (mut send, mut recv) = conn.accept_bi().await?;

        let mut len_buf = [0u8; 4];
        recv.read_exact(&mut len_buf).await.map_err(eof)?;
        let req_len = u32::from_be_bytes(len_buf) as usize;
        if req_len > 4096 {
            return Err(AcceptError::from(std::io::Error::new(
                std::io::ErrorKind::InvalidData, "request too large",
            )));
        }
        let mut req_buf = vec![0u8; req_len];
        recv.read_exact(&mut req_buf).await.map_err(eof)?;

        let request: crate::proto::DownloadRequest = match serde_json::from_slice(&req_buf) {
            Ok(r) => r,
            Err(e) => {
                send.write_all(&1u32.to_be_bytes()).await.map_err(eof)?; // error type
                let msg = format!("invalid request: {e}");
                send.write_all(&(msg.len() as u32).to_be_bytes()).await.map_err(eof)?;
                send.write_all(msg.as_bytes()).await.map_err(eof)?;
                send.finish().map_err(eof)?;
                return Ok(());
            }
        };

        let shared_root = {
            let guard = self.shared_dir.lock().unwrap();
            guard.as_ref().cloned()
        };
        let shared_root = match shared_root {
            Some(p) => p,
            None => {
                send.write_all(&1u32.to_be_bytes()).await.map_err(eof)?;
                let msg = "directory sharing is disabled";
                send.write_all(&(msg.len() as u32).to_be_bytes()).await.map_err(eof)?;
                send.write_all(msg.as_bytes()).await.map_err(eof)?;
                send.finish().map_err(eof)?;
                return Ok(());
            }
        };

        let file_path = match resolve_shared_path(&shared_root, &request.path) {
            Some(p) => p,
            None => {
                send.write_all(&1u32.to_be_bytes()).await.map_err(eof)?;
                let msg = format!("invalid path: {}", request.path);
                send.write_all(&(msg.len() as u32).to_be_bytes()).await.map_err(eof)?;
                send.write_all(msg.as_bytes()).await.map_err(eof)?;
                send.finish().map_err(eof)?;
                return Ok(());
            }
        };

        if !file_path.is_file() {
            send.write_all(&1u32.to_be_bytes()).await.map_err(eof)?;
            let msg = "not a file or does not exist";
            send.write_all(&(msg.len() as u32).to_be_bytes()).await.map_err(eof)?;
            send.write_all(msg.as_bytes()).await.map_err(eof)?;
            send.finish().map_err(eof)?;
            return Ok(());
        }

        let meta = match tokio::fs::metadata(&file_path).await {
            Ok(m) => m,
            Err(e) => {
                send.write_all(&1u32.to_be_bytes()).await.map_err(eof)?;
                let msg = format!("cannot read file: {e}");
                send.write_all(&(msg.len() as u32).to_be_bytes()).await.map_err(eof)?;
                send.write_all(msg.as_bytes()).await.map_err(eof)?;
                send.finish().map_err(eof)?;
                return Ok(());
            }
        };
        let size = meta.len();
        let display_name = file_path.file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("file")
            .to_string();

        // Send response type 0 = ok, then file header + data + CRC32
        send.write_all(&0u32.to_be_bytes()).await.map_err(eof)?;
        write_header(&mut send, &display_name, size).await.map_err(eof)?;

        let mut f = match tokio::fs::File::open(&file_path).await {
            Ok(f) => f,
            Err(e) => {
                log::error!("[download] cannot open file for send: {e}");
                return Err(eof(e));
            }
        };
        let mut chunk = vec![0u8; CHUNK_SIZE];
        let mut sent = 0u64;
        let mut crc = 0u32;
        loop {
            let n = f.read(&mut chunk).await.map_err(eof)?;
            if n == 0 {
                break;
            }
            send.write_all(&chunk[..n]).await.map_err(eof)?;
            crc = crate::proto::crc32_update(crc, &chunk[..n]);
            sent += n as u64;
        }
        send.write_all(&crc.to_be_bytes()).await.map_err(eof)?;
        send.finish().map_err(eof)?;
        let _ = recv.read_to_end(16).await;

        log::info!("[download] sent '{display_name}' ({sent} bytes) to {from_id}");
        conn.close(0u32.into(), b"done");
        Ok(())
    }
}

// ---------- helpers ----------

fn eof<E: std::fmt::Display>(e: E) -> AcceptError {
    AcceptError::from(std::io::Error::new(
        std::io::ErrorKind::UnexpectedEof,
        format!("{e}"),
    ))
}

fn collect_files(root: &Path, dir: &Path, out: &mut Vec<(PathBuf, PathBuf)>) -> Result<()> {
    let root_name = root.file_name().unwrap_or_else(|| std::ffi::OsStr::new("."));
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_files(root, &path, out)?;
        } else if path.is_file() {
            let stripped = path.strip_prefix(root).unwrap_or(&path);
            let rel = Path::new(root_name).join(stripped);
            out.push((path, rel));
        }
    }
    Ok(())
}

fn unique_path(path: &Path) -> PathBuf {
    if !path.exists() {
        return path.to_path_buf();
    }
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("file");
    let ext = path.extension().and_then(|s| s.to_str());
    for i in 1..u64::MAX {
        let candidate = match ext {
            Some(ext) => parent.join(format!("{stem}-{i}.{ext}")),
            None => parent.join(format!("{stem}-{i}")),
        };
        if !candidate.exists() {
            return candidate;
        }
    }
    path.to_path_buf()
}
