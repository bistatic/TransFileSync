<script setup lang="ts">
import { friends, avatarColor, selectedFriendTicket, getOrCreateConversation, activeConversationId, peerTicket, transferTargetTicket, transferTargetName } from "../state";
import { invoke } from "@tauri-apps/api/core";
import { computed, ref } from "vue";

const friend = computed(() => friends.value.find(f => f.ticket === selectedFriendTicket.value));
const editing = ref(false);
const editName = ref("");
const editRemark = ref("");
const copied = ref(false);

const nodeCode = computed(() => {
  if (!friend.value) return "";
  return friend.value.ticket.slice(-8);
});

const chatNickname = computed(() => {
  const f = friend.value;
  if (!f) return "";
  return f.chat_nickname || "";
});

function goBack() {
  selectedFriendTicket.value = null;
}

async function copyTicket() {
  if (friend.value) {
    await navigator.clipboard.writeText(friend.value.ticket);
    copied.value = true;
    setTimeout(() => (copied.value = false), 2000);
  }
}

function startEdit() {
  if (friend.value) {
    editName.value = friend.value.name;
    editRemark.value = friend.value.remark || "";
    editing.value = true;
  }
}

async function saveEdit() {
  if (!friend.value) return;
  try {
    await invoke("update_friend", {
      ticket: friend.value.ticket,
      name: editName.value.trim(),
      remark: editRemark.value.trim(),
    });
    friend.value.name = editName.value.trim();
    friend.value.remark = editRemark.value.trim();
    editing.value = false;
  } catch (e) { alert("保存失败: " + e); }
}

function sendMessage() {
  if (!friend.value) return;
  const conv = getOrCreateConversation(friend.value);
  activeConversationId.value = conv.id;
  peerTicket.value = friend.value.ticket;
  selectedFriendTicket.value = null;
  window.dispatchEvent(new CustomEvent("navigate", { detail: "chat" }));
}

function sendFile() {
  if (!friend.value) return;
  transferTargetTicket.value = friend.value.ticket;
  transferTargetName.value = friend.value.name;
  selectedFriendTicket.value = null;
  window.dispatchEvent(new CustomEvent("navigate", { detail: "transfer" }));
}
</script>

<template>
  <div class="page" v-if="friend">
    <div class="header">
      <button class="btn-sm back" @click="goBack">← 返回</button>
    </div>

    <div class="profile-section">
      <div class="avatar-large" :class="{ offline: !friend.online }" :style="{ background: friend.online ? avatarColor(friend.name) : '#aaa' }">
        {{ friend.name.charAt(0).toUpperCase() }}
      </div>
      <div class="profile-info">
        <div class="profile-name-row">
          <span class="profile-name">{{ friend.name }}</span>
          <span class="node-code">{{ nodeCode }}</span>
        </div>
        <div v-if="chatNickname && chatNickname !== friend.name" class="chat-nickname">聊天昵称: {{ chatNickname }}</div>
        <div class="profile-status">
          <span class="dot" :class="{ online: friend.online }"></span>
          {{ friend.online ? "在线" : "离线" }}
        </div>
      </div>
    </div>

    <div class="info-section">
      <div class="info-row">
        <label>昵称</label>
        <template v-if="editing">
          <input v-model="editName" placeholder="好友昵称" />
        </template>
        <template v-else>
          <span class="info-value">{{ friend.name }}</span>
          <button class="btn-sm edit-btn" @click="startEdit">修改</button>
        </template>
      </div>

      <div class="info-row">
        <label>聊天昵称</label>
        <span class="info-value chat-nick-info">{{ chatNickname || "未设置" }}</span>
      </div>

      <div class="info-row">
        <label>备注</label>
        <template v-if="editing">
          <input v-model="editRemark" placeholder="添加备注（可选）" />
        </template>
        <template v-else>
          <span class="info-value">{{ friend.remark || "未设置" }}</span>
        </template>
      </div>

      <div class="info-row">
        <label>Ticket</label>
        <div class="ticket-row">
          <span class="ticket-text">{{ friend.ticket.slice(0, 40) }}...</span>
          <button class="btn-sm" @click="copyTicket">{{ copied ? "已复制" : "复制" }}</button>
        </div>
      </div>

      <div v-if="editing" class="edit-actions">
        <button class="primary" @click="saveEdit">保存</button>
        <button class="btn-sm" @click="editing = false">取消</button>
      </div>
    </div>

    <div class="actions">
      <button class="action-btn primary" @click="sendMessage">
        <span class="action-icon">💬</span>
        <span>发送消息</span>
      </button>
      <button class="action-btn" @click="sendFile">
        <span class="action-icon">📁</span>
        <span>文件传输</span>
      </button>
    </div>
  </div>
</template>

<style scoped>
.page { display: flex; flex-direction: column; gap: 16px; }
.header { display: flex; align-items: center; }
.back { padding: 6px 14px; }
.profile-section { display: flex; align-items: center; gap: 16px; padding: 20px; background: #fff; border: 1px solid #e0e0e0; border-radius: 10px; }
.avatar-large { width: 64px; height: 64px; border-radius: 50%; display: flex; align-items: center; justify-content: center; color: #fff; font-size: 28px; font-weight: 700; flex-shrink: 0; }
.avatar-large.offline { filter: grayscale(1); opacity: .5; }
.profile-info { display: flex; flex-direction: column; gap: 4px; }
.profile-name-row { display: flex; align-items: center; gap: 8px; }
.profile-name { font-size: 18px; font-weight: 600; }
.node-code { font-size: 12px; color: #999; font-family: monospace; }
.chat-nickname { font-size: 12px; color: #888; }
.profile-status { display: flex; align-items: center; gap: 6px; font-size: 13px; color: #888; }
.dot { width: 8px; height: 8px; border-radius: 50%; background: #ccc; }
.dot.online { background: #2a7; box-shadow: 0 0 6px #2a7; }
.info-section { display: flex; flex-direction: column; gap: 0; background: #fff; border: 1px solid #e0e0e0; border-radius: 10px; overflow: hidden; }
.info-row { display: flex; align-items: center; gap: 12px; padding: 12px 16px; border-bottom: 1px solid #f0f0f0; }
.info-row:last-child { border-bottom: none; }
.info-row label { width: 60px; font-weight: 600; font-size: 13px; color: #666; flex-shrink: 0; }
.info-value { flex: 1; font-size: 14px; color: #333; }
.edit-btn { margin-left: auto; }
.chat-nick-info { color: #888; }
.ticket-row { flex: 1; display: flex; gap: 8px; align-items: center; }
.ticket-text { flex: 1; font-size: 12px; color: #999; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-family: monospace; }
input { flex: 1; padding: 6px 10px; border: 1px solid #ccc; border-radius: 6px; font-size: 13px; }
.edit-actions { display: flex; gap: 8px; padding: 12px 16px; justify-content: flex-end; }
.actions { display: flex; gap: 12px; }
.action-btn { flex: 1; display: flex; align-items: center; justify-content: center; gap: 8px; padding: 14px; border: none; border-radius: 10px; background: #396cd8; color: #fff; cursor: pointer; font-size: 14px; font-weight: 500; transition: background .15s; }
.action-btn:hover { background: #2b56b0; }
.action-btn.primary { background: #2a7; }
.action-btn.primary:hover { background: #1d8c63; }
.action-icon { font-size: 18px; }
button { padding: 7px 16px; border: none; border-radius: 6px; background: #396cd8; color: #fff; cursor: pointer; font-size: 13px; }
button:hover:not(:disabled) { background: #2b56b0; }
.btn-sm { background: #eee; color: #333; } .btn-sm:hover:not(:disabled) { background: #ddd; }
.primary { background: #2a7; }
</style>
