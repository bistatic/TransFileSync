<script setup lang="ts">
import { conversations, activeConversationId, friends, chatInput, peerTicket, nickname, avatarColor, getOrCreateConversation, groupMembers, ownedGroups, kickedFromGroups, selectedFriendTicket } from "../state";
import { invoke } from "@tauri-apps/api/core";
import { ref, watch, nextTick, computed } from "vue";

const chatBox = ref<HTMLElement | null>(null);
const showNewChat = ref(false);
const groupPassphrase = ref("");
const groupJoined = ref(false);
const selectedFriends = ref<Set<string>>(new Set());
const showMembers = ref(false);
const showAddMember = ref(false);
const addMemberSelected = ref<Set<string>>(new Set());
const showGroupSettings = ref(false);
const editingGroupName = ref("");
const kickMemberSelected = ref<Set<string>>(new Set());

async function loadGroupMembers() {
  try {
    const members = await invoke<any[]>("get_group_members");
    for (const m of members) {
      const existing = groupMembers.value.find(g => g.id === m.id);
      if (existing) {
        existing.name = m.name;
        existing.online = m.online;
      } else {
        groupMembers.value.push({ id: m.id, name: m.name, online: m.online });
      }
    }
  } catch {}
}

const activeConv = computed(() => conversations.value.find(c => c.id === activeConversationId.value));

const isGroupOwner = computed(() => {
  const id = activeConversationId.value;
  return id !== null && ownedGroups.value.has(id);
});

const isKicked = computed(() => {
  const id = activeConversationId.value;
  return id !== null && kickedFromGroups.value.has(id);
});

const selfPeerId = ref("");
watch(activeConversationId, async (id) => {
  if (id && id.startsWith("group:")) {
    loadGroupMembers();
    try { selfPeerId.value = await invoke<string>("get_self_peer_id"); } catch {}
  } else {
    selfPeerId.value = "";
  }
  showGroupSettings.value = false;
  showAddMember.value = false;
  kickMemberSelected.value.clear();
});

const sortedGroupMembers = computed(() => {
  const members = [...groupMembers.value];
  members.sort((a, b) => {
    // Owner first
    const aIsOwner = isGroupOwner.value && a.id === "self";
    const bIsOwner = isGroupOwner.value && b.id === "self";
    if (aIsOwner && !bIsOwner) return -1;
    if (!aIsOwner && bIsOwner) return 1;
    // Self second
    const aIsMe = a.id === selfPeerId.value || a.id === "self";
    const bIsMe = b.id === selfPeerId.value || b.id === "self";
    if (aIsMe && !bIsMe) return -1;
    if (!aIsMe && bIsMe) return 1;
    // Online first, then by name
    if (a.online !== b.online) return a.online ? -1 : 1;
    return a.name.localeCompare(b.name);
  });
  return members;
});

function memberRole(m: any): string {
  if (isGroupOwner.value && (m.id === "self" || m.id === selfPeerId.value)) return "群主";
  if (m.id === selfPeerId.value || m.id === "self") return "本机";
  return "";
}

function onMemberClick(m: any) {
  // Skip self
  if (m.id === "self" || m.id === selfPeerId.value) return;
  // Try to find the friend by matching peer_id (fmt_short)
  const friend = friends.value.find(f => f.peer_id === m.id);
  if (friend) {
    selectedFriendTicket.value = friend.ticket;
    window.dispatchEvent(new CustomEvent("navigate", { detail: "friends" }));
  }
}

const groupPassphraseDisplay = computed(() => {
  const id = activeConversationId.value || "";
  return id.startsWith("group:") ? id.slice(6) : "";
});

watch(
  () => activeConv.value?.msgs.length,
  async () => {
    await nextTick();
    if (chatBox.value) chatBox.value.scrollTop = chatBox.value.scrollHeight;
  },
);

function selectConversation(id: string) {
  activeConversationId.value = id;
}

function startChatWithFriend(friend: typeof friends.value[0]) {
  const conv = getOrCreateConversation(friend);
  activeConversationId.value = conv.id;
  peerTicket.value = friend.ticket;
  showNewChat.value = false;
}

async function startGroupChat() {
  if (!groupPassphrase.value.trim()) return;
  try {
    const selected = friends.value.filter(f => selectedFriends.value.has(f.ticket));
    const bootstrap = selected.map(f => f.ticket);
    if (peerTicket.value) bootstrap.push(peerTicket.value);
    await invoke("join_group_chat", { passphrase: groupPassphrase.value, bootstrapTickets: bootstrap });
    const groupId = "group:" + groupPassphrase.value;
    const conv = { id: groupId, title: "群聊: " + groupPassphrase.value, ticket: "", msgs: [] as any[], isGroup: true };
    if (!conversations.value.find(c => c.id === conv.id)) conversations.value.unshift(conv);
    activeConversationId.value = groupId;
    ownedGroups.value.add(groupId);
    kickedFromGroups.value.delete(groupId);
    groupJoined.value = true;
    if (nickname.value) await invoke("announce_group", { nickname: nickname.value });
    showNewChat.value = false;
    groupPassphrase.value = "";
    selectedFriends.value.clear();
  } catch (e) { alert("创建群聊失败: " + e); }
}

async function sendMsg() {
  if (!chatInput.value.trim() || !activeConv.value) return;
  const rawText = chatInput.value;
  chatInput.value = "";
  let sendText = rawText;
  // Owner prefixes group name with every message so offline members sync on next message
  if (activeConv.value.isGroup && isGroupOwner.value) {
    sendText = `__GROUP_NAME__:${activeConv.value.title}\n${rawText}`;
  }
  activeConv.value.msgs.push({ from: "me", text: rawText, mine: true });
  try {
    if (activeConv.value.isGroup) {
      await invoke("send_group_msg", { text: sendText });
    } else {
      const ticket = activeConv.value.ticket || peerTicket.value;
      if (!ticket) throw "no ticket for this conversation";
      await invoke("send_msg", { ticket, text: rawText });
    }
  } catch (e) { activeConv.value.msgs.push({ from: "system", text: "发送失败: " + e, mine: false }); }
}

function toggleFriendSelection(ticket: string) {
  if (selectedFriends.value.has(ticket)) selectedFriends.value.delete(ticket);
  else selectedFriends.value.add(ticket);
}

function toggleAddMember(ticket: string) {
  if (addMemberSelected.value.has(ticket)) addMemberSelected.value.delete(ticket);
  else addMemberSelected.value.add(ticket);
}

function toggleKickMember(id: string) {
  if (kickMemberSelected.value.has(id)) kickMemberSelected.value.delete(id);
  else kickMemberSelected.value.add(id);
}

function groupPassphraseFromId(id: string): string {
  return id.startsWith("group:") ? id.slice(6) : "";
}

async function addGroupMembers() {
  const passphrase = groupPassphraseFromId(activeConversationId.value || "");
  if (!passphrase) return;
  const tickets = friends.value.filter(f => addMemberSelected.value.has(f.ticket)).map(f => f.ticket);
  if (tickets.length === 0) return;
  try {
    const inviteText = "__GROUP_INVITE__:" + passphrase;
    for (const t of tickets) {
      try { await invoke("send_msg", { ticket: t, text: inviteText }); } catch {}
    }
    addMemberSelected.value.clear();
    showAddMember.value = false;
  } catch (e) { alert("添加成员失败: " + e); }
}

async function saveGroupName() {
  if (!activeConv.value || !editingGroupName.value.trim()) return;
  const newName = editingGroupName.value.trim();
  activeConv.value.title = newName;
  editingGroupName.value = "";
  showGroupSettings.value = false;
  try { await invoke("send_group_msg", { text: "__GROUP_NAME__:" + newName }); } catch {}
}

async function kickMembers() {
  if (kickMemberSelected.value.size === 0) return;
  const names = groupMembers.value.filter(m => kickMemberSelected.value.has(m.id)).map(m => m.name).join("、");
  if (!confirm(`确认将 ${names} 移出群聊吗？`)) return;
  const kickedIds: string[] = [];
  for (const id of kickMemberSelected.value) {
    kickedIds.push(id);
    groupMembers.value = groupMembers.value.filter(m => m.id !== id);
  }
  // Broadcast kick to all group members
  for (const id of kickedIds) {
    try { await invoke("send_group_msg", { text: "__GROUP_KICK__:" + id }); } catch {}
  }
  kickMemberSelected.value.clear();
}

function backToConvList() {
  activeConversationId.value = null;
}
</script>

<template>
  <div class="page">
    <!-- Conversation list view -->
    <div v-if="!activeConv" class="conv-list-section">
      <div class="row between">
        <label>聊天对话</label>
        <button class="btn-sm add-btn" @click="showNewChat = !showNewChat">＋</button>
      </div>
      <!-- New chat panel -->
      <div v-if="showNewChat" class="new-chat-panel">
        <div class="new-chat-section">
          <label>发起单聊</label>
          <div v-if="friends.length === 0" class="empty">暂无好友，请先在好友列表中添加</div>
          <ul class="friend-pick-list">
            <li v-for="f in friends" :key="f.ticket" class="friend-pick" @click="startChatWithFriend(f)">
              <div class="avatar sm" :class="{ offline: !f.online }" :style="{ background: f.online ? avatarColor(f.name) : '#aaa' }">{{ f.name.charAt(0).toUpperCase() }}</div>
              <span>{{ f.name }}</span>
              <span class="status-tag" :class="{ online: f.online }">{{ f.online ? "在线" : "离线" }}</span>
            </li>
          </ul>
        </div>
        <div class="new-chat-section">
          <label>发起群聊</label>
          <input v-model="groupPassphrase" placeholder="群聊口令" />
          <div class="friend-check-list">
            <label v-for="f in friends" :key="f.ticket" class="friend-check">
              <span>{{ f.name }}</span>
              <input type="checkbox" :checked="selectedFriends.has(f.ticket)" @change="toggleFriendSelection(f.ticket)" />
            </label>
          </div>
          <button class="primary" @click="startGroupChat" :disabled="!groupPassphrase.trim()">创建群聊</button>
        </div>
      </div>
      <!-- Conversation list -->
      <ul class="conv-list">
        <li v-for="conv in conversations" :key="conv.id" class="conv-item" @click="selectConversation(conv.id)">
          <div class="avatar" :style="{ background: avatarColor(conv.title) }">{{ conv.title.charAt(0).toUpperCase() }}</div>
          <div class="conv-info">
            <span class="conv-title">{{ conv.title }}</span>
            <span class="conv-last">{{ conv.msgs.length > 0 ? conv.msgs[conv.msgs.length - 1].text : "暂无消息" }}</span>
          </div>
          <span v-if="conv.isGroup" class="group-tag">群</span>
        </li>
      </ul>
      <div v-if="conversations.length === 0" class="empty">点击右上角 ＋ 发起新对话</div>
    </div>

    <!-- Conversation detail view -->
    <div v-else class="conv-detail">
      <div class="conv-header">
        <button class="btn-sm back-btn" @click="backToConvList">
          <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="#333" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><polyline points="15 18 9 12 15 6"/></svg>
        </button>
        <span class="conv-header-title">{{ activeConv.title }}</span>
        <span v-if="activeConv.isGroup" class="group-tag">群聊</span>
        <button v-if="activeConv.isGroup" class="btn-sm members-btn" @click="showMembers = !showMembers; if (showMembers) loadGroupMembers()">{{ showMembers ? '隐藏' : '成员' }}</button>
        <button v-if="activeConv.isGroup" class="btn-sm add-member-btn" @click="showAddMember = !showAddMember; if (showAddMember) addMemberSelected.clear(); showGroupSettings = false">＋</button>
        <button v-if="activeConv.isGroup && isGroupOwner" class="btn-sm settings-btn" @click="showGroupSettings = !showGroupSettings; if (showGroupSettings) { editingGroupName = activeConv.title; showAddMember = false; }">⚙</button>
      </div>
      <!-- Group settings panel (owner only) -->
      <div v-if="showGroupSettings && activeConv.isGroup && isGroupOwner" class="group-settings-panel">
        <div class="gs-row">
          <label class="gs-label">群聊名称</label>
          <input v-model="editingGroupName" class="gs-input" placeholder="群聊名称" />
          <button class="primary btn-sm" @click="saveGroupName">保存</button>
        </div>
        <div class="gs-row">
          <label class="gs-label">群聊口令</label>
          <code class="gs-passphrase">{{ groupPassphraseDisplay }}</code>
        </div>
      </div>
      <div v-if="showAddMember && activeConv.isGroup" class="add-member-panel">
        <div class="add-member-title">邀请好友加入群聊</div>
        <div class="friend-check-list add-member-list">
          <label v-for="f in friends" :key="f.ticket" class="friend-check">
            <span>{{ f.name }}</span>
            <input type="checkbox" :checked="addMemberSelected.has(f.ticket)" @change="toggleAddMember(f.ticket)" />
          </label>
        </div>
        <div class="add-member-actions">
          <button class="btn-sm" @click="showAddMember = false">取消</button>
          <button class="primary" @click="addGroupMembers" :disabled="addMemberSelected.size === 0">邀请</button>
        </div>
      </div>
      <div class="conv-body" :class="{ 'with-members': showMembers && activeConv.isGroup }">
        <div class="chat-box" ref="chatBox">
          <div v-if="activeConv.msgs.length === 0" class="empty">暂无消息</div>
          <div v-for="(m, i) in activeConv.msgs" :key="i" class="msg-row" :class="{ 'msg-out': m.mine, 'msg-in': !m.mine, 'msg-system': m.from === 'system' }">
            <div v-if="m.from === 'system'" class="system-msg">{{ m.text }}</div>
            <div v-else class="bubble">
              <div v-if="!m.mine" class="from">{{ m.from }}</div>
              <div class="text">{{ m.text }}</div>
            </div>
          </div>
        </div>
        <div v-if="showMembers && activeConv.isGroup" class="members-panel">
          <div class="members-title">群成员 ({{ groupMembers.length }})</div>
          <div v-for="m in sortedGroupMembers" :key="m.id" class="member-item" @click="onMemberClick(m)">
            <div class="avatar member-avatar" :style="{ background: m.online ? avatarColor(m.name) : '#aaa' }">{{ m.name.charAt(0).toUpperCase() }}</div>
            <span class="member-name">{{ m.name }}</span>
            <span v-if="memberRole(m)" class="member-role">{{ memberRole(m) }}</span>
            <span class="member-status" :class="{ online: m.online }">{{ m.online ? '在线' : '离线' }}</span>
            <input v-if="isGroupOwner && m.id !== 'self' && m.id !== selfPeerId" type="checkbox" :checked="kickMemberSelected.has(m.id)" @change.stop="toggleKickMember(m.id)" class="kick-check" />
          </div>
          <div v-if="groupMembers.length === 0" class="empty">暂无成员</div>
          <button v-if="isGroupOwner && kickMemberSelected.size > 0" class="kick-btn" @click="kickMembers">删除选中成员 ({{ kickMemberSelected.size }})</button>
        </div>
      </div>
      <div v-if="isKicked && activeConv.isGroup" class="kicked-banner">你已被移出该群聊</div>
      <div class="input-row">
        <input v-model="chatInput" :placeholder="activeConv.isGroup ? '群聊消息…' : '输入消息…'" @keyup.enter="sendMsg" :disabled="isKicked" />
        <button @click="sendMsg" :disabled="!chatInput.trim() || isKicked">发送</button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.page { display: flex; flex-direction: column; height: 100%; }
.conv-list-section { display: flex; flex-direction: column; gap: 10px; flex: 1; }
.row { display: flex; gap: 8px; align-items: center; }
.row.between { justify-content: space-between; }
label { font-weight: 600; font-size: 13px; }
.add-btn { font-size: 18px; padding: 4px 12px; }
.new-chat-panel { display: flex; gap: 12px; padding: 12px; border: 1px solid #d0e3ff; border-radius: 8px; background: #f8faff; }
.new-chat-section { flex: 1; display: flex; flex-direction: column; gap: 6px; }
.new-chat-section label { font-size: 12px; color: #666; }
.friend-pick-list { list-style: none; margin: 0; padding: 0; max-height: 120px; overflow-y: auto; }
.friend-pick { display: flex; align-items: center; gap: 8px; padding: 4px; border-radius: 6px; cursor: pointer; font-size: 13px; }
.friend-pick:hover { background: #e8f0fe; }
.friend-check-list { display: flex; flex-direction: column; gap: 4px; max-height: 100px; overflow-y: auto; }
.friend-check { display: flex; align-items: center; gap: 8px; font-size: 13px; cursor: pointer; padding: 2px 0; }
.friend-check span { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.conv-list { list-style: none; margin: 0; padding: 0; flex: 1; overflow-y: auto; }
.conv-item { display: flex; align-items: center; gap: 12px; padding: 10px 8px; border-radius: 8px; cursor: pointer; transition: background .15s; }
.conv-item:hover { background: #f0f5ff; }
.avatar { width: 40px; height: 40px; border-radius: 50%; display: flex; align-items: center; justify-content: center; color: #fff; font-size: 16px; font-weight: 700; flex-shrink: 0; }
.avatar.sm { width: 28px; height: 28px; font-size: 12px; }
.avatar.offline { filter: grayscale(1); opacity: .5; }
.conv-info { flex: 1; display: flex; flex-direction: column; gap: 2px; overflow: hidden; }
.conv-title { font-size: 14px; font-weight: 500; }
.conv-last { font-size: 12px; color: #999; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.group-tag { font-size: 10px; background: #396cd8; color: #fff; padding: 1px 6px; border-radius: 4px; }
.members-btn { font-size: 12px; padding: 2px 10px; margin-left: auto; }
.conv-body { display: flex; flex: 1; gap: 8px; overflow: hidden; }
.conv-body.with-members .chat-box { flex: 1; }
.members-panel { width: 180px; flex-shrink: 0; display: flex; flex-direction: column; gap: 6px; padding: 8px; border: 1px solid #ddd; border-radius: 8px; background: #fafafa; overflow-y: auto; }
.members-title { font-size: 12px; font-weight: 600; color: #666; text-align: center; padding-bottom: 4px; border-bottom: 1px solid #eee; }
.member-item { display: flex; align-items: center; gap: 6px; padding: 4px; border-radius: 6px; font-size: 12px; cursor: pointer; }
.member-item:hover { background: #f0f5ff; }
.member-avatar { width: 24px; height: 24px; min-width: 24px; font-size: 11px; }
.member-name { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.member-status { font-size: 10px; color: #999; }
.member-status.online { color: #2a7; }
.member-role { font-size: 10px; background: #396cd8; color: #fff; padding: 1px 5px; border-radius: 3px; }
.status-tag { font-size: 11px; color: #999; margin-left: auto; }
.status-tag.online { color: #2a7; }
.conv-detail { display: flex; flex-direction: column; gap: 10px; height: 100%; }
.conv-header { display: flex; align-items: center; gap: 8px; padding-bottom: 8px; border-bottom: 1px solid #e0e0e0; }
.conv-header-title { font-size: 15px; font-weight: 600; }
.back-btn { padding: 4px 8px; display: flex; align-items: center; justify-content: center; }
.chat-box { flex: 1; overflow-y: auto; border: 1px solid #ddd; border-radius: 10px; padding: 10px; display: flex; flex-direction: column; gap: 8px; background: #fafafa; min-height: 200px; }
.empty { color: #aaa; text-align: center; padding: 20px; font-size: 13px; }
.msg-row { display: flex; max-width: 80%; }
.msg-out { align-self: flex-end; justify-content: flex-end; }
.msg-in { align-self: flex-start; justify-content: flex-start; }
.bubble { display: flex; flex-direction: column; gap: 2px; padding: 8px 12px; font-size: 13px; word-break: break-word; }
.msg-out .bubble { background: #95ec69; border-radius: 12px 4px 12px 12px; }
.msg-in .bubble { background: #f0f5ff; border-radius: 4px 12px 12px 12px; }
.from { font-size: 11px; color: #666; margin-bottom: 1px; }
.text { color: #222; line-height: 1.4; }
.msg-system { align-self: center; max-width: 100%; }
.system-msg { font-size: 12px; color: #999; background: #f0f0f0; padding: 2px 10px; border-radius: 10px; text-align: center; }
.add-member-btn { font-size: 16px; padding: 2px 8px; margin-left: 4px; line-height: 1; }
.settings-btn { font-size: 14px; padding: 2px 8px; line-height: 1; }
.group-settings-panel { display: flex; flex-direction: column; gap: 8px; padding: 10px; border: 1px solid #d0e3ff; border-radius: 8px; background: #f8faff; }
.gs-row { display: flex; gap: 8px; align-items: center; }
.gs-label { font-size: 12px; color: #666; min-width: 70px; }
.gs-input { flex: 1; padding: 6px 10px; border: 1px solid #ccc; border-radius: 6px; font-size: 13px; }
.gs-passphrase { font-size: 13px; color: #396cd8; background: #eef4ff; padding: 4px 10px; border-radius: 4px; flex: 1; }
.kick-check { width: 14px; height: 14px; }
.kick-btn { margin-top: 4px; padding: 4px 10px; background: #d63; color: #fff; border: none; border-radius: 6px; font-size: 12px; cursor: pointer; }
.kick-btn:hover { background: #b22; }
.kicked-banner { text-align: center; padding: 8px; background: #fff3cd; color: #856404; border-radius: 6px; font-size: 13px; }
.input-row input:disabled { background: #f0f0f0; }
.add-member-panel { display: flex; flex-direction: column; gap: 8px; padding: 10px; border: 1px solid #d0e3ff; border-radius: 8px; background: #f8faff; }
.add-member-title { font-size: 13px; font-weight: 600; color: #333; }
.add-member-list { max-height: 150px; }
.add-member-actions { display: flex; gap: 8px; justify-content: flex-end; }
.input-row { display: flex; gap: 8px; }
input { flex: 1; padding: 8px 10px; border: 1px solid #ccc; border-radius: 6px; font-size: 13px; }
button { padding: 8px 18px; border: none; border-radius: 6px; background: #396cd8; color: #fff; cursor: pointer; font-size: 13px; }
button:hover:not(:disabled) { background: #2b56b0; }
button:disabled { opacity: .45; }
.primary { background: #2a7; } .btn-sm { background: #eee; color: #333; } .btn-sm:hover:not(:disabled) { background: #ddd; }
</style>
