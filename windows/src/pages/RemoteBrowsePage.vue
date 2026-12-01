<script setup lang="ts">
import { ref, computed, onMounted, onUnmounted } from "vue";
import {
  remoteBrowseTicket, remoteDirEntries, remoteBrowseError,
  remoteBrowseLoading, remoteDownloadResult, remoteDirStack, friends, fmtSize, peerTicket
} from "../state";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

const currentPath = ref("");
const downloadProgress = ref<{ current: string; total: number; done: number } | null>(null);
const dirDownloadResult = ref("");

const targetTicket = computed(() => remoteBrowseTicket.value || peerTicket.value);
const canBrowse = computed(() => !!targetTicket.value);

let unlistenStart: (() => void) | null = null;
let unlistenDone: (() => void) | null = null;

onMounted(async () => {
  unlistenStart = await listen("dir-download-start", (e: any) => {
    dirDownloadResult.value = "正在下载: " + e.payload.name;
  });
  unlistenDone = await listen("dir-download-done", (e: any) => {
    dirDownloadResult.value = "已完成: " + e.payload.name;
  });
});

onUnmounted(() => {
  unlistenStart?.();
  unlistenDone?.();
});

async function doListDir(path: string) {
  if (!targetTicket.value) return;
  remoteBrowseLoading.value = true;
  remoteBrowseError.value = "";
  try {
    const resp = await invoke<{ entries: { name: string; is_dir: boolean; size: number; modified: number }[]; error?: string }>(
      "list_remote_dir",
      { ticket: targetTicket.value, path }
    );
    if (resp.error) {
      remoteBrowseError.value = resp.error;
      remoteDirEntries.value = [];
    } else {
      remoteDirEntries.value = resp.entries;
      currentPath.value = path;
    }
  } catch (e) {
    remoteBrowseError.value = "获取列表失败: " + e;
    remoteDirEntries.value = [];
  } finally {
    remoteBrowseLoading.value = false;
  }
}

function enterDir(name: string) {
  remoteDirStack.value.push(currentPath.value);
  const newPath = currentPath.value ? currentPath.value + "/" + name : name;
  doListDir(newPath);
}

function goBack() {
  const prev = remoteDirStack.value.pop();
  if (prev !== undefined) {
    doListDir(prev);
  }
}

function goRoot() {
  remoteDirStack.value = [];
  doListDir("");
}

async function downloadFile(name: string) {
  if (!targetTicket.value) return;
  const filePath = currentPath.value ? currentPath.value + "/" + name : name;
  downloadProgress.value = { current: name, total: 0, done: 0 };
  remoteDownloadResult.value = "";
  try {
    const result = await invoke<{ bytes: number; elapsed_ms: number; mbps: number }>(
      "download_from_remote",
      { ticket: targetTicket.value, path: filePath }
    );
    remoteDownloadResult.value = `✓ ${name} 下载完成 (${fmtSize(result.bytes)}, ${result.mbps.toFixed(1)} Mbps)`;
  } catch (e) {
    remoteDownloadResult.value = "✗ 下载失败: " + e;
  } finally {
    downloadProgress.value = null;
  }
}

async function downloadDir(name: string) {
  if (!targetTicket.value) return;
  const dirPath = currentPath.value ? currentPath.value + "/" + name : name;
  dirDownloadResult.value = "正在下载目录: " + name;
  try {
    const result = await invoke<{ files: number; bytes: number; elapsed_ms: number; mbps: number }>(
      "download_dir_from_remote",
      { ticket: targetTicket.value, path: dirPath }
    );
    dirDownloadResult.value = `✓ 目录 ${name} 下载完成 (${result.files} 个文件, ${fmtSize(result.bytes)}, ${result.mbps.toFixed(1)} Mbps)`;
  } catch (e) {
    dirDownloadResult.value = "✗ 目录下载失败: " + e;
  }
}

async function downloadCurrentDir() {
  if (!targetTicket.value) return;
  const label = currentPath.value || "根目录";
  dirDownloadResult.value = "正在下载目录: " + label;
  try {
    const result = await invoke<{ files: number; bytes: number; elapsed_ms: number; mbps: number }>(
      "download_dir_from_remote",
      { ticket: targetTicket.value, path: currentPath.value }
    );
    dirDownloadResult.value = `✓ ${label} 下载完成 (${result.files} 个文件, ${fmtSize(result.bytes)}, ${result.mbps.toFixed(1)} Mbps)`;
  } catch (e) {
    dirDownloadResult.value = "✗ 目录下载失败: " + e;
  }
}

function fmtTime(unix: number): string {
  const d = new Date(unix * 1000);
  return d.toLocaleDateString() + " " + d.toLocaleTimeString();
}
</script>

<template>
  <div class="page">
    <div class="section">
      <label>远程共享浏览</label>
      <div class="row">
        <select v-model="remoteBrowseTicket" class="friend-select" @change="goRoot">
          <option value="">-- 选择好友 --</option>
          <option v-for="f in friends" :key="f.ticket" :value="f.ticket" :disabled="!f.online">
            {{ f.name }} {{ f.online ? "(在线)" : "(离线)" }}
          </option>
          <option v-if="peerTicket" :value="peerTicket">手动连接 (peer)</option>
        </select>
        <button class="btn-sm" @click="goRoot" :disabled="!canBrowse">刷新根目录</button>
      </div>
    </div>

    <div class="section" v-if="canBrowse">
      <div class="nav-bar">
        <button class="btn-sm" @click="goBack" :disabled="remoteDirStack.length === 0">← 上级</button>
        <button class="btn-sm" @click="goRoot">根目录</button>
        <button class="btn-sm primary" @click="downloadCurrentDir" :disabled="!canBrowse">下载当前目录</button>
        <span class="path-display">/{{ currentPath }}</span>
      </div>

      <div v-if="remoteBrowseLoading" class="loading">加载中…</div>
      <div v-else-if="remoteBrowseError" class="error">{{ remoteBrowseError }}</div>
      <div v-else-if="remoteDirEntries.length === 0" class="empty">该目录为空</div>
      <ul v-else class="entry-list">
        <li v-for="entry in remoteDirEntries" :key="entry.name" class="entry-item">
          <span class="entry-icon">{{ entry.is_dir ? "📁" : "📄" }}</span>
          <span class="entry-name">{{ entry.name }}</span>
          <span class="entry-meta">
            {{ entry.is_dir ? "文件夹" : fmtSize(entry.size) }}
          </span>
          <span class="entry-time">{{ fmtTime(entry.modified) }}</span>
          <button v-if="entry.is_dir" class="btn-sm" @click="enterDir(entry.name)">打开</button>
          <button v-if="entry.is_dir" class="btn-sm primary" @click="downloadDir(entry.name)">下载</button>
          <button v-else class="btn-sm primary" @click="downloadFile(entry.name)">下载</button>
        </li>
      </ul>
    </div>

    <div v-if="downloadProgress" class="section">
      <label>下载中</label>
      <p>{{ downloadProgress.current }}</p>
    </div>

    <div v-if="remoteDownloadResult" class="section">
      <label>下载结果</label>
      <p class="result">{{ remoteDownloadResult }}</p>
    </div>

    <div v-if="dirDownloadResult" class="section">
      <label>目录下载</label>
      <p class="result">{{ dirDownloadResult }}</p>
    </div>

    <div class="hint-box" v-if="!canBrowse">
      <p>请在好友列表中选择一位在线好友，或在连接页面输入对端 Ticket，然后浏览其共享目录。</p>
      <p>对方需要在设置中启用共享目录功能。</p>
    </div>
  </div>
</template>

<style scoped>
.page { display: flex; flex-direction: column; gap: 14px; }
.section { display: flex; flex-direction: column; gap: 8px; padding: 14px; border: 1px solid #e0e0e0; border-radius: 10px; background: #fff; }
label { font-weight: 600; font-size: 13px; }
.row { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
.friend-select { flex: 1; padding: 7px 9px; border: 1px solid #ccc; border-radius: 6px; font-size: 13px; }
.nav-bar { display: flex; gap: 8px; align-items: center; padding: 6px 0; }
.path-display { font-size: 12px; color: #888; font-family: monospace; flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.loading, .empty, .error { padding: 12px; text-align: center; font-size: 13px; }
.loading { color: #888; }
.error { color: #d63; }
.empty { color: #aaa; }
.entry-list { list-style: none; margin: 0; padding: 0; max-height: 360px; overflow-y: auto; }
.entry-item { display: flex; align-items: center; gap: 8px; padding: 6px 8px; border-radius: 6px; font-size: 13px; }
.entry-item:hover { background: #f5f5f5; }
.entry-icon { flex-shrink: 0; }
.entry-name { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-weight: 500; }
.entry-meta { color: #999; font-size: 12px; min-width: 60px; text-align: right; }
.entry-time { color: #bbb; font-size: 11px; min-width: 120px; }
.result { color: #555; font-size: 13px; margin: 0; }
.hint-box { padding: 14px; background: #f8faff; border: 1px solid #d0e3ff; border-radius: 10px; font-size: 13px; color: #666; line-height: 1.6; }
.hint-box p { margin: 0; }
.btn-sm { padding: 5px 10px; background: #eee; color: #333; border: none; border-radius: 5px; cursor: pointer; font-size: 12px; }
.btn-sm:hover:not(:disabled) { background: #ddd; }
.btn-sm.primary { background: #396cd8; color: #fff; }
.btn-sm.primary:hover:not(:disabled) { background: #2b56b0; }
button:disabled { opacity: .45; }
</style>
