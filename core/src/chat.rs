use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use bytes::Bytes;
use iroh::Endpoint;
use iroh_gossip::{
    api::{Event, GossipReceiver, GossipSender},
    net::Gossip,
    proto::TopicId,
};
use n0_future::StreamExt;
use serde::{Deserialize, Serialize};
use serde_byte_array::ByteArray;
use tokio::sync::Mutex;

const SIGNATURE_LENGTH: usize = iroh::Signature::LENGTH;
type Signature = ByteArray<SIGNATURE_LENGTH>;

#[derive(Debug, Serialize, Deserialize)]
pub enum ChatMsg {
    AboutMe { name: String, device_type: String },
    Text { text: String },
    FileOffer { name: String, size: u64, rel: String },
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SignedMessage {
    from: iroh::PublicKey,
    data: Bytes,
    signature: Signature,
}

impl SignedMessage {
    fn verify_and_decode(bytes: &[u8]) -> anyhow::Result<(iroh::PublicKey, ChatMsg)> {
        let sm: Self = postcard::from_bytes(bytes)?;
        let key = sm.from;
        key.verify(&sm.data, &iroh::Signature::from_bytes(&sm.signature))?;
        let msg: ChatMsg = postcard::from_bytes(&sm.data)?;
        Ok((key, msg))
    }

    fn sign_and_encode(secret: &iroh::SecretKey, msg: &ChatMsg) -> anyhow::Result<Bytes> {
        let data: Bytes = postcard::to_stdvec(msg)?.into();
        let signature = secret.sign(&data);
        let from = secret.public();
        let sm = Self {
            from,
            data,
            signature: ByteArray::new(signature.to_bytes()),
        };
        Ok(postcard::to_stdvec(&sm)?.into())
    }
}

pub trait ChatHandler: Send + Sync {
    fn on_peer(&self, id: &str, name: &str, device_type: &str);
    fn on_message(&self, from_id: &str, from_name: &str, text: &str, group_id: &str);
    fn on_peer_online(&self, id: &str, online: bool);
}

type SharedSender = Arc<std::sync::Mutex<Option<GossipSender>>>;

pub struct Chat {
    sender: SharedSender,
    secret: iroh::SecretKey,
    gossip: Gossip,
    topic: TopicId,
    peer_ids: Vec<iroh::PublicKey>,
    group_id: String,
    peers: Arc<Mutex<HashMap<iroh::PublicKey, String>>>,
    peers_online: Arc<Mutex<HashSet<iroh::PublicKey>>>,
    handler: Arc<Mutex<Option<Arc<dyn ChatHandler>>>>,
    my_name: Arc<Mutex<Option<String>>>,
    my_device: Arc<Mutex<String>>,
    shutdown: Arc<AtomicBool>,
    abort_handle: tokio::task::AbortHandle,
}

impl Drop for Chat {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        self.abort_handle.abort();
    }
}

impl Chat {
    pub async fn start(
        gossip: Gossip,
        endpoint: Endpoint,
        topic: TopicId,
        peer_ids: Vec<iroh::PublicKey>,
        handler: Arc<dyn ChatHandler>,
        group_id: String,
    ) -> anyhow::Result<Self> {
        let sub = match tokio::time::timeout(
            std::time::Duration::from_secs(3),
            gossip.subscribe_and_join(topic, peer_ids.clone()),
        )
        .await
        {
            Ok(Ok(s)) => s,
            Ok(Err(e)) => return Err(anyhow::anyhow!("subscribe_and_join failed: {e}")),
            Err(_) => {
                log::warn!("[chat] subscribe_and_join timed out after 3s, proceeding anyway");
                gossip.subscribe(topic, peer_ids.clone())
                    .await
                    .map_err(|e| anyhow::anyhow!("subscribe failed: {e}"))?
            }
        };
        let (sender, receiver) = sub.split();
        let secret = endpoint.secret_key().clone();
        let peers = Arc::new(Mutex::new(HashMap::new()));
        let peers_online = Arc::new(Mutex::new(HashSet::new()));
        let handler_arc = Arc::new(Mutex::new(Some(handler)));
        let shutdown = Arc::new(AtomicBool::new(false));
        let sender_arc: SharedSender = Arc::new(std::sync::Mutex::new(Some(sender)));
        let my_name: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let my_device: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));

        let abort_handle = tokio::spawn(Self::receiver_loop(
            receiver,
            sender_arc.clone(),
            secret.clone(),
            gossip.clone(),
            topic,
            peer_ids.clone(),
            group_id.clone(),
            peers.clone(),
            peers_online.clone(),
            handler_arc.clone(),
            my_name.clone(),
            my_device.clone(),
            shutdown.clone(),
        ))
        .abort_handle();

        Ok(Chat {
            sender: sender_arc,
            secret,
            gossip,
            topic,
            peer_ids,
            group_id,
            peers,
            peers_online,
            handler: handler_arc,
            my_name,
            my_device,
            shutdown,
            abort_handle,
        })
    }

    pub async fn announce(&self, name: &str, device_type: &str) -> anyhow::Result<()> {
        *self.my_name.lock().await = Some(name.to_string());
        *self.my_device.lock().await = device_type.to_string();
        let msg = ChatMsg::AboutMe {
            name: name.to_string(),
            device_type: device_type.to_string(),
        };
        let encoded = SignedMessage::sign_and_encode(&self.secret, &msg)?;
        self.broadcast_or_reconnect(encoded).await
    }

    pub async fn send_text(&self, text: &str) -> anyhow::Result<()> {
        let msg = ChatMsg::Text {
            text: text.to_string(),
        };
        let encoded = SignedMessage::sign_and_encode(&self.secret, &msg)?;
        self.broadcast_or_reconnect(encoded).await
    }

    pub fn topic(&self) -> TopicId {
        self.topic
    }

    pub fn self_peer_id(&self) -> String {
        self.secret.public().fmt_short().to_string()
    }

    pub async fn peers_with_status(&self) -> Vec<(String, String, bool)> {
        let pmap = self.peers.lock().await;
        let online = self.peers_online.lock().await;
        let mut result: Vec<_> = pmap
            .iter()
            .map(|(key, name)| (key.fmt_short().to_string(), name.clone(), online.contains(key)))
            .collect();
        // Include self
        let my_key = self.secret.public();
        let my_name = self.my_name.lock().await.clone().unwrap_or_else(|| "我".to_string());
        result.push((my_key.fmt_short().to_string(), my_name, true));
        result.sort_by(|a, b| b.2.cmp(&a.2).then(a.1.cmp(&b.1)));
        result
    }

    async fn broadcast_or_reconnect(&self, encoded: Bytes) -> anyhow::Result<()> {
        let sender = self.sender.lock().unwrap().clone();
        if let Some(s) = sender {
            if s.broadcast(encoded.clone()).await.is_ok() {
                return Ok(());
            }
            log::debug!("[chat] broadcast failed, reconnecting...");
        }
        // subscription is dead — reconnect
        match self.reconnect().await {
            Ok(s) => {
                s.broadcast(encoded).await?;
                Ok(())
            }
            Err(e) => Err(anyhow::anyhow!("send failed after reconnect: {e}")),
        }
    }

    async fn reconnect(&self) -> anyhow::Result<GossipSender> {
        let sub = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            self.gossip.subscribe_and_join(self.topic, self.peer_ids.clone()),
        )
        .await
        .map_err(|_| anyhow::anyhow!("reconnect subscribe timed out"))?
        .map_err(|e| anyhow::anyhow!("reconnect subscribe failed: {e}"))?;
        let (sender, receiver) = sub.split();
        *self.sender.lock().unwrap() = Some(sender.clone());
        tokio::spawn(Self::receiver_loop(
            receiver,
            self.sender.clone(),
            self.secret.clone(),
            self.gossip.clone(),
            self.topic,
            self.peer_ids.clone(),
            self.group_id.clone(),
            self.peers.clone(),
            self.peers_online.clone(),
            self.handler.clone(),
            self.my_name.clone(),
            self.my_device.clone(),
            self.shutdown.clone(),
        ));
        Ok(sender)
    }

    async fn receiver_loop(
        mut receiver: GossipReceiver,
        sender: SharedSender,
        secret: iroh::SecretKey,
        gossip: Gossip,
        topic: TopicId,
        peer_ids: Vec<iroh::PublicKey>,
        gid: String,
        peers: Arc<Mutex<HashMap<iroh::PublicKey, String>>>,
        peers_online: Arc<Mutex<HashSet<iroh::PublicKey>>>,
        handler: Arc<Mutex<Option<Arc<dyn ChatHandler>>>>,
        my_name: Arc<Mutex<Option<String>>>,
        my_device: Arc<Mutex<String>>,
        shutdown: Arc<AtomicBool>,
    ) {
        let mut seen: Vec<[u8; 32]> = Vec::with_capacity(256);
        loop {
            tokio::select! {
                biased;
                _ = async {
                    while !shutdown.load(Ordering::Relaxed) {
                        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                    }
                } => {
                    log::debug!("[chat] receiver loop shutting down");
                    break;
                }
                event = receiver.next() => {
                    match event {
                        Some(Ok(Event::NeighborUp(peer))) => {
                            let id_str = peer.fmt_short().to_string();
                            peers_online.lock().await.insert(peer);
                            if let Some(h) = &handler.lock().await.clone() {
                                h.on_peer_online(&id_str, true);
                            }
                            // Auto-announce so the new neighbor learns our name
                            let name_opt = my_name.lock().await.clone();
                            if let Some(name) = name_opt {
                                let device = my_device.lock().await.clone();
                                let msg = ChatMsg::AboutMe { name, device_type: device };
                                if let Ok(encoded) = SignedMessage::sign_and_encode(&secret, &msg) {
                                    let s = sender.lock().unwrap().clone();
                                    if let Some(s) = s {
                                        let _ = s.broadcast(encoded).await;
                                    }
                                }
                            }
                        }
                        Some(Ok(Event::NeighborDown(peer))) => {
                            let id_str = peer.fmt_short().to_string();
                            peers_online.lock().await.remove(&peer);
                            if let Some(h) = &handler.lock().await.clone() {
                                h.on_peer_online(&id_str, false);
                            }
                        }
                        Some(Ok(Event::Received(msg))) => {
                            let digest = blake3::hash(&msg.content);
                            if seen.contains(&digest.as_bytes()) {
                                continue;
                            }
                            seen.push(*digest.as_bytes());
                            if seen.len() > 256 {
                                seen.drain(0..128);
                            }
                            if let Ok((from, chat_msg)) =
                                SignedMessage::verify_and_decode(&msg.content)
                            {
                                let id_str = from.fmt_short().to_string();
                                let mut pmap = peers.lock().await;
                                match chat_msg {
                                    ChatMsg::AboutMe { name, device_type } => {
                                        let was_new = !pmap.contains_key(&from);
                                        pmap.insert(from, name.clone());
                                        let is_online = peers_online.lock().await.contains(&from);
                                        drop(pmap);
                                        if let Some(h) = &handler.lock().await.clone() {
                                            h.on_peer(&id_str, &name, &device_type);
                                            h.on_peer_online(&id_str, is_online);
                                        }
                                        // If this is a new peer, auto-announce so they learn about us
                                        if was_new {
                                            let name_opt = my_name.lock().await.clone();
                                            if let Some(my_n) = name_opt {
                                                let device = my_device.lock().await.clone();
                                                let ann = ChatMsg::AboutMe { name: my_n, device_type: device };
                                                if let Ok(encoded) = SignedMessage::sign_and_encode(&secret, &ann) {
                                                    let s = sender.lock().unwrap().clone();
                                                    if let Some(s) = s {
                                                        let _ = s.broadcast(encoded).await;
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    ChatMsg::Text { ref text } => {
                                        let name = pmap
                                            .get(&from)
                                            .cloned()
                                            .unwrap_or_else(|| id_str.clone());
                                        drop(pmap);
                                        if let Some(h) = &handler.lock().await.clone() {
                                            h.on_message(&id_str, &name, &text, &gid);
                                        }
                                    }
                                    ChatMsg::FileOffer { .. } => {}
                                }
                            }
                        }
                        Some(Ok(Event::Lagged)) => {
                            log::debug!("[chat] gossip receiver lagged, skipping");
                        }
                        Some(Err(e)) => {
                            log::debug!("[chat] gossip receive error: {e}");
                        }
                        None => {
                            log::debug!("[chat] gossip stream ended, reconnecting...");
                            *sender.lock().unwrap() = None;
                            // re-subscribe and restart this loop with a new receiver
                            match tokio::time::timeout(
                                std::time::Duration::from_secs(5),
                                gossip.subscribe_and_join(topic, peer_ids.clone()),
                            ).await {
                                Ok(Ok(sub)) => {
                                    let (new_sender, new_receiver) = sub.split();
                                    *sender.lock().unwrap() = Some(new_sender);
                                    receiver = new_receiver;
                                    seen.clear();
                                    log::debug!("[chat] reconnected successfully");
                                }
                                Ok(Err(e)) => {
                                    log::debug!("[chat] reconnect subscribe failed: {e}, retrying in 5s");
                                    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                                }
                                Err(_) => {
                                    log::debug!("[chat] reconnect subscribe timed out, retrying in 5s");
                                    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
