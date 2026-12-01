import { ref, onMounted } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export interface SendItem { path: string; name: string; isDir: boolean; size: number; }
export interface ChatMsg { from: string; text: string; mine: boolean; }
export interface Peer { ticket: string; id: string; connected: boolean; }
export interface Friend { name: string; ticket: string; online: boolean; remark: string; peer_id?: string; chat_nickname?: string; }
export interface Conversation { id: string; title: string; ticket: string; msgs: ChatMsg[]; isGroup: boolean; }
export interface GroupMember { id: string; name: string; online: boolean; }

export interface DirEntry {
  name: string;
  is_dir: boolean;
  size: number;
  modified: number;
}

export interface DirListResponse {
  entries: DirEntry[];
  error?: string;
}

export const ticket = ref("");
export const peerTicket = ref("");
export const outdir = ref("");
export const nickname = ref("");
export const status = ref("未启动");
export const pingResult = ref("");
export const sendResult = ref("");
export const sendItems = ref<SendItem[]>([]);
export const recvLog = ref<{ name: string; size: number; path?: string }[]>([]);
export const recvProgress = ref<{ name: string; received: number; total: number } | null>(null);
export const sendProgress = ref<{ sent: number; total: number } | null>(null);
export const dirSendInfo = ref<{ current: string; done: number; total: number } | null>(null);
export const peers = ref<Peer[]>([]);
export const chatInput = ref("");

export const systemLogs = ref<string[]>([]);
export const unreadRecv = ref(0);
export const unreadChat = ref(0);
export const friends = ref<Friend[]>([]);
export const conversations = ref<Conversation[]>([]);
export const groupMembers = ref<GroupMember[]>([]);
export const chatNicknames = ref<Record<string, string>>({});
export const ownedGroups = ref<Set<string>>(new Set());
export const kickedFromGroups = ref<Set<string>>(new Set());
export const activeConversationId = ref<string | null>(null);
export const selectedFriendTicket = ref<string | null>(null);
export const transferTargetTicket = ref<string>("");
export const transferTargetName = ref<string>("");

// v1.2.1 shared directory state
export const sharedDir = ref("");
export const isSharing = ref(false);
export const remoteBrowseTicket = ref("");
export const remoteBrowsePath = ref("");
export const remoteDirEntries = ref<DirEntry[]>([]);
export const remoteBrowseError = ref("");
export const remoteBrowseLoading = ref(false);
export const remoteDownloadResult = ref("");
export const remoteDirStack = ref<string[]>([]);

export function fmtSize(n: number) {
  if (n < 1024) return n + " B";
  if (n < 1048576) return (n / 1024).toFixed(1) + " KB";
  return (n / 1048576).toFixed(1) + " MB";
}

export function avatarColor(name: string): string {
  const colors = ["#e74c3c", "#3498db", "#2ecc71", "#f39c12", "#9b59b6", "#1abc9c", "#e67e22", "#34495e"];
  let hash = 0;
  for (let i = 0; i < name.length; i++) hash = name.charCodeAt(i) + ((hash << 5) - hash);
  return colors[Math.abs(hash) % colors.length];
}

export function getOrCreateConversation(friend: Friend): Conversation {
  let conv = conversations.value.find(c => c.id === friend.ticket);
  if (!conv) {
    conv = { id: friend.ticket, title: friend.name, ticket: friend.ticket, msgs: [], isGroup: false };
    conversations.value.unshift(conv);
  }
  return conv;
}

let initialized = false;
export function initApp() {
  if (initialized) return;
  initialized = true;
  onMounted(async () => {
    try {
      const cfg = await invoke<{ outdir?: string; nickname?: string; sharedDir?: string; isSharing?: boolean }>("load_config_cmd");
      if (cfg.outdir) outdir.value = cfg.outdir;
      if (cfg.nickname) nickname.value = cfg.nickname;
      if (cfg.sharedDir) sharedDir.value = cfg.sharedDir;
      if (cfg.sharedDir && cfg.isSharing) isSharing.value = true;
    } catch {}
    await listen("recv-start", (e: any) => {
      recvProgress.value = { name: e.payload.name, received: 0, total: e.payload.size };
    });
    await listen("recv-progress", (e: any) => {
      recvProgress.value = { name: e.payload.name, received: e.payload.received, total: e.payload.total };
    });
    await listen("recv-done", (e: any) => {
      recvLog.value.unshift({ name: e.payload.name, size: e.payload.size, path: e.payload.path });
      recvProgress.value = null;
      unreadRecv.value++;
    });
    await listen("send-progress", (e: any) => {
      sendProgress.value = { sent: e.payload.sent, total: e.payload.total };
    });
    await listen("dir-send-start", (e: any) => {
      dirSendInfo.value = { current: e.payload.name, done: dirSendInfo.value?.done || 0, total: (dirSendInfo.value?.total || 0) + 1 };
    });
    await listen("dir-send-done", () => {
      if (dirSendInfo.value) dirSendInfo.value.done++;
    });
    await listen("chat-message", (e: any) => {
      const fromId = e.payload.from || "peer";
      const fromTicket = e.payload.from_ticket || "";
      const fromName = e.payload.from_name || "";
      const fromNickname = e.payload.from_nickname || "";
      const text = e.payload.text;

      // Store sender's chat nickname (from direct message, independent of group)
      if (fromNickname) {
        chatNicknames.value = { ...chatNicknames.value, [fromId]: fromNickname };
        // Also update the friend's chat_nickname for immediate UI refresh
        const f = friends.value.find(f => f.peer_id === fromId);
        if (f && f.chat_nickname !== fromNickname) {
          f.chat_nickname = fromNickname;
        }
      }

      // Intercept group invite messages
      if (text.startsWith("__GROUP_INVITE__:")) {
        const invitePassphrase = text.slice("__GROUP_INVITE__:".length);
        const bootstrap = fromTicket ? [fromTicket] : [];
        invoke("join_group_chat", { passphrase: invitePassphrase, bootstrapTickets: bootstrap })
          .then(() => {
            const convId = "group:" + invitePassphrase;
            kickedFromGroups.value.delete(convId);
            if (!conversations.value.find(c => c.id === convId)) {
              conversations.value.unshift({ id: convId, title: "群聊: " + invitePassphrase, ticket: "", msgs: [], isGroup: true });
            }
            if (nickname.value) invoke("announce_group", { nickname: nickname.value });
          })
          .catch(() => {});
        return;
      }

      const displayName = fromName || fromId.slice(0, 8);
      unreadChat.value++;

      let conv: Conversation | undefined;

      if (fromTicket) {
        conv = conversations.value.find(c => c.id === fromTicket);
      }

      // fromTicket may have changed since conversation was created; try knownTicket/friend match
      if (!conv && fromTicket) {
        const knownTicket = peers.value.find(p => p.ticket === fromTicket);
        if (knownTicket) {
          conv = conversations.value.find(c => c.id === knownTicket.ticket);
        }
        if (!conv) {
          const friend = friends.value.find(f => f.ticket === fromTicket);
          if (friend) {
            conv = conversations.value.find(c => c.id === friend.ticket);
          }
        }
      }

      if (!conv && fromId) {
        const oldConv = conversations.value.find(c => !c.isGroup && c.id === fromId);
        if (oldConv) {
          conv = oldConv;
        }
      }

      if (conv) {
        if (fromTicket && conv.id !== fromTicket) { conv.id = fromTicket; conv.ticket = fromTicket; }
        if (displayName) conv.title = displayName;
      } else {
        conv = { id: fromTicket || fromId, title: displayName, ticket: fromTicket || "", msgs: [], isGroup: false };
        conversations.value.unshift(conv);
      }

      conv.msgs.push({ from: displayName, text, mine: false });
    });
    await listen("peer-ticket", (e: any) => {
      const t = e.payload.ticket as string;
      const ex = peers.value.find(p => p.ticket === t);
      if (!ex) {
        peers.value.push({ ticket: t, id: "", connected: true });
      } else {
        ex.connected = true;
      }
    });
    await listen("gossip-message", (e: any) => {
      const groupId = e.payload.group_id || "group:default";
      const text = e.payload.text as string;

      // Intercept group name change
      if (text.startsWith("__GROUP_NAME__:")) {
        const rest = text.slice("__GROUP_NAME__:".length);
        const newlineIdx = rest.indexOf("\n");
        const newName = newlineIdx >= 0 ? rest.slice(0, newlineIdx) : rest;
        const groupConv = conversations.value.find(c => c.id === groupId);
        if (groupConv) groupConv.title = newName;
        // If there's actual message content after the newline, show it
        if (newlineIdx >= 0) {
          const actualText = rest.slice(newlineIdx + 1);
          unreadChat.value++;
          let groupConv = conversations.value.find(c => c.id === groupId);
          if (!groupConv) {
            groupConv = { id: groupId, title: "群聊", ticket: "", msgs: [], isGroup: true };
            conversations.value.unshift(groupConv);
          }
          groupConv.msgs.push({ from: e.payload.from, text: actualText, mine: false });
        }
        return;
      }

      // Intercept group kick
      if (text.startsWith("__GROUP_KICK__:")) {
        const kickedId = text.slice("__GROUP_KICK__:".length);
        // Remove from group members on all clients
        groupMembers.value = groupMembers.value.filter(m => m.id !== kickedId);
        // Check if we are the kicked member
        invoke<string>("get_self_peer_id").then((myId) => {
          if (myId === kickedId) {
            kickedFromGroups.value.add(groupId);
          }
        }).catch(() => {});
        return;
      }

      unreadChat.value++;
      let groupConv = conversations.value.find(c => c.id === groupId);
      if (!groupConv) {
        groupConv = { id: groupId, title: "群聊", ticket: "", msgs: [], isGroup: true };
        conversations.value.unshift(groupConv);
      }
      groupConv.msgs.push({ from: e.payload.from, text, mine: false });
    });
    await listen("gossip-peer", (e: any) => {
      const id = e.payload.id as string;
      const name = e.payload.name as string;
      const groupId = e.payload.group_id as string;
      const existing = groupMembers.value.find(m => m.id === id);
      if (existing) {
        existing.name = name;
      } else {
        groupMembers.value.push({ id, name, online: true });
        // Add join system message
        const groupConv = conversations.value.find(c => c.id === groupId);
        if (groupConv) {
          groupConv.msgs.push({ from: "system", text: name + " 加入群", mine: false });
        }
      }
      // Persist chat nickname for this peer_id (independent of group membership)
      chatNicknames.value = { ...chatNicknames.value, [id]: name };
      // Sync friend name and chat_nickname
      for (const f of friends.value) {
        if (f.peer_id !== id) continue;
        const nodeCode = f.ticket.slice(-8);
        if (f.name === nodeCode || f.name === "") {
          f.name = name;
          invoke("update_friend", { ticket: f.ticket, name, remark: f.remark }).catch(() => {});
        }
        if (f.chat_nickname !== name) {
          f.chat_nickname = name;
        }
      }
    });
    await listen("gossip-peer-online", (e: any) => {
      const id = e.payload.id as string;
      const online = e.payload.online as boolean;
      const groupId = e.payload.group_id as string;
      const m = groupMembers.value.find(m => m.id === id);
      if (m) {
        if (m.online !== online) {
          m.online = online;
          // Add leave/join system message only if we know the name
          if (m.name) {
            const groupConv = conversations.value.find(c => c.id === groupId);
            if (groupConv) {
              groupConv.msgs.push({ from: "system", text: m.name + (online ? " 上线" : " 离线"), mine: false });
            }
          }
        }
      }
    });
    await listen("friend-online", (e: any) => {
      const t = e.payload.ticket as string;
      const online = e.payload.online as boolean;
      const f = friends.value.find(f => f.ticket === t);
      if (f) f.online = online;
    });
    await listen("friend-updated", (e: any) => {
      const oldTicket = e.payload.old_ticket as string;
      const newTicket = e.payload.new_ticket as string;
      const f = friends.value.find(f => f.ticket === oldTicket);
      if (f) f.ticket = newTicket;
      const conv = conversations.value.find(c => !c.isGroup && (c.id === oldTicket || c.ticket === oldTicket));
      if (conv) {
        conv.id = newTicket;
        conv.ticket = newTicket;
      }
    });

    setInterval(async () => {
      try {
        const logs = await invoke<string[]>("poll_logs");
        if (logs.length > 0) {
          systemLogs.value.push(...logs);
          if (systemLogs.value.length > 200) {
            systemLogs.value = systemLogs.value.slice(-200);
          }
        }
      } catch {}
    }, 300);
  });
}
