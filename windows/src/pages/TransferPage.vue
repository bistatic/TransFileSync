<script setup lang="ts">
import { sendItems, sendResult, sendProgress, dirSendInfo, recvLog, recvProgress, peerTicket, outdir, transferTargetTicket, transferTargetName, friends, fmtSize } from "../state";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { computed } from "vue";

const targetDisplay = computed(() => {
  if (transferTargetName.value) return transferTargetName.value;
  if (transferTargetTicket.value) {
    const f = friends.value.find(f => f.ticket === transferTargetTicket.value);
    if (f) return f.name;
    return transferTargetTicket.value.slice(-8);
  }
  if (peerTicket.value) {
    const f = friends.value.find(f => f.ticket === peerTicket.value);
    if (f) return f.name;
    return peerTicket.value.slice(-8);
  }
  return "未选择";
});

const effectiveTicket = computed(() => transferTargetTicket.value || peerTicket.value);

async function pickFiles() {
  const sel = await open({ multiple: true, title: "选择文件" });
  if (!sel) return;
  const items = Array.isArray(sel) ? sel : [sel];
  for (const p of items) {
    try {
      const stat = await invoke<{ isDir: boolean; size: number; name: string }>("stat_path", { path: p });
      sendItems.value.push({ path: p, name: stat.name, isDir: stat.isDir, size: stat.size });
    } catch {}
  }
}
async function pickDir() {
  const sel = await open({ directory: true, multiple: false, title: "选择文件夹" });
  if (!sel) return;
  try {
    const stat = await invoke<{ isDir: boolean; size: number; name: string }>("stat_path", { path: sel as string });
    sendItems.value.push({ path: sel as string, name: stat.name, isDir: stat.isDir, size: stat.size });
  } catch {}
}
async function doSendAll() {
  if (sendItems.value.length === 0 || !effectiveTicket.value) return;
  const ticket = effectiveTicket.value;
  sendResult.value = "发送中…";
  let totalFiles = 0, totalBytes = 0;
  try {
    for (const item of sendItems.value) {
      if (item.isDir) {
        dirSendInfo.value = { current: "", done: 0, total: 0 };
        const r = await invoke<{ files: number; bytes: number }>("send_dir", { ticket, path: item.path });
        totalFiles += r.files; totalBytes += r.bytes;
      } else {
        sendProgress.value = { sent: 0, total: item.size };
        const r = await invoke<{ bytes: number; mbps: number }>("send_file", { ticket, path: item.path });
        totalFiles += 1; totalBytes += r.bytes;
      }
    }
    sendResult.value = `✓ ${totalFiles} 文件 / ${(totalBytes / 1048576).toFixed(1)} MB`;
    sendItems.value = [];
  } catch (e) { sendResult.value = "✗ " + e; }
  sendProgress.value = null; dirSendInfo.value = null;
}
function openRecv(path?: string) { if (path) invoke("open_path", { path }); }
function openRecvDir() { if (outdir.value) invoke("open_path", { path: outdir.value }); }
</script>

<template>
  <div class="page">
    <div class="target-bar">
      <span class="target-label">传送给：</span>
      <span class="target-name">{{ targetDisplay }}</span>
    </div>
    <div class="section">
      <div class="row between">
        <label>发送列表</label>
        <div class="row">
          <button class="btn-sm" @click="pickFiles">+ 添加文件</button>
          <button class="btn-sm" @click="pickDir">+ 添加文件夹</button>
        </div>
      </div>
      <div v-if="sendItems.length === 0" class="empty">点击上方按钮添加要发送的文件或文件夹</div>
      <ul class="list">
        <li v-for="(item, i) in sendItems" :key="i" class="list-item">
          <span class="icon">{{ item.isDir ? "📁" : "📄" }}</span>
          <span class="name">{{ item.name }}</span>
          <span class="meta">{{ item.isDir ? "文件夹" : fmtSize(item.size) }}</span>
          <button class="remove" @click="sendItems.splice(i, 1)">✕</button>
        </li>
      </ul>
      <div v-if="sendProgress" class="progress">
        <div class="bar"><div class="fill" :style="{ width: (sendProgress.sent / sendProgress.total * 100) + '%' }"></div></div>
        <span>{{ fmtSize(sendProgress.sent) }} / {{ fmtSize(sendProgress.total) }}</span>
      </div>
      <div v-if="dirSendInfo" class="progress"><span>文件夹: {{ dirSendInfo.done }}/{{ dirSendInfo.total }} - {{ dirSendInfo.current }}</span></div>
      <button class="primary" @click="doSendAll" :disabled="sendItems.length === 0 || !effectiveTicket">发送全部</button>
      <p class="result">{{ sendResult }}</p>
    </div>
    <div class="section">
      <div class="row between">
        <label>接收列表</label>
        <button class="btn-sm" @click="openRecvDir" :disabled="!outdir">打开接收目录</button>
      </div>
      <div v-if="recvProgress" class="progress">
        <div class="bar"><div class="fill" :style="{ width: (recvProgress.received / recvProgress.total * 100) + '%' }"></div></div>
        <span>{{ recvProgress.name }}: {{ fmtSize(recvProgress.received) }} / {{ fmtSize(recvProgress.total) }}</span>
      </div>
      <div v-if="recvLog.length === 0 && !recvProgress" class="empty">暂无接收文件</div>
      <ul class="list recv-list">
        <li v-for="(l, i) in recvLog" :key="i" class="list-item clickable" @click="openRecv(l.path)">
          <span class="icon">📄</span>
          <span class="name">{{ l.name }}</span>
          <span class="meta">{{ fmtSize(l.size) }}</span>
        </li>
      </ul>
    </div>
  </div>
</template>

<style scoped>
.page { display: flex; flex-direction: column; gap: 14px; }
.target-bar { display: flex; align-items: center; gap: 8px; padding: 10px 14px; background: #fff; border: 1px solid #d0e3ff; border-radius: 10px; }
.target-label { font-size: 13px; color: #888; font-weight: 600; }
.target-name { font-size: 14px; color: #396cd8; font-weight: 600; }
.section { display: flex; flex-direction: column; gap: 8px; padding: 14px; border: 1px solid #e0e0e0; border-radius: 10px; background: #fff; }
label { font-weight: 600; font-size: 13px; }
.row { display: flex; gap: 8px; align-items: center; }
.row.between { justify-content: space-between; }
.empty { color: #aaa; font-size: 13px; padding: 8px; }
.list { list-style: none; margin: 0; padding: 0; max-height: 160px; overflow: auto; }
.recv-list { max-height: 400px; }
.list-item { display: flex; align-items: center; gap: 8px; padding: 6px 8px; border-radius: 6px; font-size: 13px; }
.list-item:hover { background: #f5f5f5; }
.clickable { cursor: pointer; }
.icon { flex-shrink: 0; }
.name { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.meta { color: #999; font-size: 12px; }
.remove { background: none; border: none; color: #c33; cursor: pointer; padding: 2px 6px; }
.progress { display: flex; flex-direction: column; gap: 4px; font-size: 12px; color: #666; }
.bar { height: 8px; background: #eee; border-radius: 4px; overflow: hidden; }
.fill { height: 100%; background: linear-gradient(90deg, #396cd8, #2a7); transition: width .15s; }
button { padding: 7px 16px; border: none; border-radius: 6px; background: #396cd8; color: #fff; cursor: pointer; font-size: 13px; }
button:hover:not(:disabled) { background: #2b56b0; }
button:disabled { opacity: .45; }
.primary { background: #2a7; } .btn-sm { background: #eee; color: #333; } .btn-sm:hover:not(:disabled) { background: #ddd; }
.result { color: #555; font-size: 13px; margin: 0; }
</style>
