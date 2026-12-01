<script setup lang="ts">
import { ticket, outdir, status, peerTicket, pingResult, peers, sharedDir, isSharing, conversations, nickname, kickedFromGroups } from "../state";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";

async function pickOutdir() {
  const sel = await open({ directory: true, multiple: false, title: "选择接收目录" });
  if (sel) { outdir.value = sel as string; await invoke("save_config_cmd", { outdir: outdir.value }); }
}
async function startNode() {
  try {
    status.value = "启动中…";
    ticket.value = await invoke<string>("start_node", { outdir: outdir.value });
    // Set nickname on the node so direct messages include it
    if (nickname.value.trim()) {
      try { await invoke("set_nickname", { nickname: nickname.value.trim() }); } catch {}
    }
    if (sharedDir.value && isSharing.value) {
      try {
        await invoke("set_shared_dir", { path: sharedDir.value });
      } catch (e) {
        console.warn("restore shared dir failed:", e);
      }
    }
    // Re-join all existing group conversations after restart
    const groupConvs = conversations.value.filter(c => c.isGroup);
    for (const conv of groupConvs) {
      const passphrase = conv.id.startsWith("group:") ? conv.id.slice(6) : "";
      if (!passphrase) continue;
      if (kickedFromGroups.value.has(conv.id)) continue;
      try {
        await invoke("join_group_chat", { passphrase, bootstrapTickets: [] });
        if (nickname.value) {
          await invoke("announce_group", { nickname: nickname.value });
        }
      } catch (e) { console.warn("re-join group failed:", conv.id, e); }
    }
    status.value = "已启动 (P2P 在线)";
  } catch (e) { status.value = "错误: " + e; }
}
async function stopNode() {
  try { await invoke("stop_node"); ticket.value = ""; status.value = "已停止"; peers.value = []; }
  catch (e) { status.value = "停止失败: " + e; }
}
async function regenerateTicket() {
  try {
    await invoke("regenerate_ticket");
    status.value = "已重新生成密钥，请停止后重新启动节点";
  } catch (e) { status.value = "重新生成失败: " + e; }
}
async function copyTicket() { if (ticket.value) await navigator.clipboard.writeText(ticket.value); }
async function doPing() {
  try {
    pingResult.value = "连接中…";
    const rtt = await invoke<number>("ping", { ticket: peerTicket.value });
    pingResult.value = `✓ RTT ${rtt} ms`;
    const id = await invoke<string>("peer_id", { ticket: peerTicket.value });
    const ex = peers.value.find(p => p.ticket === peerTicket.value);
    if (ex) ex.connected = true; else peers.value.push({ ticket: peerTicket.value, id, connected: true });
  } catch (e) { pingResult.value = "✗ " + e; }
}
</script>

<template>
  <div class="page">
    <div class="section">
      <label>接收目录</label>
      <div class="row">
        <input v-model="outdir" placeholder="选择接收目录" />
        <button class="btn-sm" @click="pickOutdir">浏览…</button>
      </div>
      <div class="row">
        <button class="primary" @click="startNode" :disabled="!outdir || status.includes('已启动')">启动节点</button>
        <button class="danger" @click="stopNode" :disabled="!status.includes('已启动')">停止节点</button>
        <button class="btn-sm" @click="regenerateTicket" :disabled="status.includes('已启动')">重新生成 Ticket</button>
      </div>
      <span class="status" :class="{ online: status.includes('已启动') }">{{ status }}</span>
    </div>
    <div class="section" v-if="ticket">
      <label>本机 Ticket</label>
      <textarea :value="ticket" rows="2" readonly></textarea>
      <button class="btn-sm" @click="copyTicket">复制</button>
    </div>
    <div class="section">
      <label>对端 Ticket</label>
      <textarea v-model="peerTicket" rows="2" placeholder="粘贴对端 ticket"></textarea>
      <div class="row">
        <button @click="doPing" :disabled="!peerTicket">测试连接</button>
        <span v-if="pingResult" class="result">{{ pingResult }}</span>
      </div>
    </div>
  </div>
</template>

<style scoped>
.page { display: flex; flex-direction: column; gap: 14px; }
.section { display: flex; flex-direction: column; gap: 8px; padding: 14px; border: 1px solid #e0e0e0; border-radius: 10px; background: #fff; }
label { font-weight: 600; font-size: 13px; color: #333; }
input, textarea { padding: 7px 9px; border: 1px solid #ccc; border-radius: 6px; font-family: inherit; font-size: 13px; }
.row { display: flex; gap: 8px; align-items: center; }
button { padding: 7px 16px; border: none; border-radius: 6px; background: #396cd8; color: #fff; cursor: pointer; font-size: 13px; }
button:hover:not(:disabled) { background: #2b56b0; }
button:disabled { opacity: .45; cursor: not-allowed; }
.primary { background: #2a7; } .primary:hover:not(:disabled) { background: #1d8c63; }
.danger { background: #d63; } .danger:hover:not(:disabled) { background: #b22; }
.btn-sm { padding: 7px 12px; background: #eee; color: #333; } .btn-sm:hover:not(:disabled) { background: #ddd; }
.status { font-size: 13px; color: #888; padding: 2px 10px; border-radius: 12px; background: #eee; align-self: flex-start; }
.status.online { color: #fff; background: #2a7; }
.result { color: #555; font-size: 13px; }
</style>
