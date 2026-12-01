<script setup lang="ts">
import { friends, avatarColor, selectedFriendTicket, groupMembers } from "../state";
import { invoke } from "@tauri-apps/api/core";
import { onMounted, ref } from "vue";

const addName = ref("");
const addTicket = ref("");
const showAdd = ref(false);

onMounted(async () => {
  try {
    const list = await invoke<{ name: string; ticket: string; remark?: string; peer_id?: string; chat_nickname?: string }[]>("get_friends");
    friends.value = list.map(f => ({ ...f, online: false, remark: f.remark || "", peer_id: f.peer_id || "", chat_nickname: f.chat_nickname || "" }));
    invoke("check_friends_online").catch(() => {});
  } catch {}
});

async function doAddFriend() {
  if (!addTicket.value.trim()) return;
  const ticket = addTicket.value.trim();
  const nodeCode = ticket.slice(-8);
  let name = addName.value.trim();
  if (!name) {
    // Try to find chat nickname from group members by parsing peer ID
    const peerId = await invoke<string>("peer_fmt_short", { ticket }).catch(() => "");
    if (peerId) {
      const member = groupMembers.value.find(m => m.id === peerId);
      if (member) name = member.name;
    }
    if (!name) name = nodeCode;
  }
  try {
    await invoke("add_friend", { name, ticket });
    friends.value.push({ name, ticket, online: false, remark: "", peer_id: "" });
    addName.value = "";
    addTicket.value = "";
    showAdd.value = false;
  } catch (e) { alert("添加失败: " + e); }
}

async function removeFriend(ticket: string, name: string) {
  if (!confirm(`确认删除好友「${name}」吗？`)) return;
  try {
    await invoke("remove_friend", { ticket });
    friends.value = friends.value.filter(f => f.ticket !== ticket);
  } catch {}
}

async function checkOnline() {
  await invoke("check_friends_online");
}

function openDetail(friend: typeof friends.value[0]) {
  selectedFriendTicket.value = friend.ticket;
}
</script>

<template>
  <div class="page">
    <div class="section">
      <div class="row between">
        <label>好友列表</label>
        <div class="row">
          <button class="btn-sm" @click="checkOnline" :disabled="!friends.length">检测在线</button>
          <button class="btn-sm" @click="showAdd = !showAdd">{{ showAdd ? "取消" : "+ 添加好友" }}</button>
        </div>
      </div>
      <div v-if="showAdd" class="add-form">
          <input v-model="addName" placeholder="好友昵称（可选，留空自动获取）" />
          <textarea v-model="addTicket" rows="2" placeholder="粘贴好友 Ticket"></textarea>
          <button class="primary" @click="doAddFriend" :disabled="!addTicket.trim()">确认添加</button>
      </div>
      <div v-if="friends.length === 0 && !showAdd" class="empty">暂无好友，点击右上角添加</div>
      <ul class="friend-list">
        <li v-for="f in friends" :key="f.ticket" class="friend-item" @click="openDetail(f)">
          <div class="avatar" :class="{ offline: !f.online }" :style="{ background: f.online ? avatarColor(f.name) : '#aaa' }">
            {{ f.name.charAt(0).toUpperCase() }}
          </div>
          <div class="friend-info">
            <span class="friend-name">{{ f.name }}</span>
            <span class="friend-status" :class="{ online: f.online }">{{ f.online ? "在线" : "离线" }}</span>
          </div>
          <span class="dot" :class="{ online: f.online }"></span>
          <button class="remove-btn" @click.stop="removeFriend(f.ticket, f.name)">✕</button>
        </li>
      </ul>
    </div>
  </div>
</template>

<style scoped>
.page { display: flex; flex-direction: column; gap: 14px; }
.section { display: flex; flex-direction: column; gap: 8px; padding: 14px; border: 1px solid #e0e0e0; border-radius: 10px; background: #fff; }
label { font-weight: 600; font-size: 13px; }
.row { display: flex; gap: 8px; align-items: center; }
.row.between { justify-content: space-between; }
.empty { color: #aaa; font-size: 13px; padding: 16px; text-align: center; }
.add-form { display: flex; flex-direction: column; gap: 8px; padding: 10px; background: #f9f9f9; border-radius: 8px; }
.add-form input, .add-form textarea { padding: 7px 9px; border: 1px solid #ccc; border-radius: 6px; font-size: 13px; }
.friend-list { list-style: none; margin: 0; padding: 0; }
.friend-item { display: flex; align-items: center; gap: 12px; padding: 10px 8px; border-radius: 8px; cursor: pointer; transition: background .15s; }
.friend-item:hover { background: #f0f5ff; }
.avatar { width: 40px; height: 40px; border-radius: 50%; display: flex; align-items: center; justify-content: center; color: #fff; font-size: 16px; font-weight: 700; flex-shrink: 0; }
.avatar.offline { filter: grayscale(1); opacity: .5; }
.friend-info { flex: 1; display: flex; flex-direction: column; gap: 2px; }
.friend-name { font-size: 14px; font-weight: 500; }
.friend-status { font-size: 11px; color: #999; }
.friend-status.online { color: #2a7; }
.dot { width: 8px; height: 8px; border-radius: 50%; background: #ccc; flex-shrink: 0; }
.dot.online { background: #2a7; box-shadow: 0 0 6px #2a7; }
.remove-btn { background: none; border: none; color: #c33; cursor: pointer; padding: 4px 8px; font-size: 14px; opacity: .5; }
.remove-btn:hover { opacity: 1; }
button { padding: 7px 16px; border: none; border-radius: 6px; background: #396cd8; color: #fff; cursor: pointer; font-size: 13px; }
button:hover:not(:disabled) { background: #2b56b0; }
button:disabled { opacity: .45; }
.primary { background: #2a7; } .btn-sm { background: #eee; color: #333; } .btn-sm:hover:not(:disabled) { background: #ddd; }
</style>
