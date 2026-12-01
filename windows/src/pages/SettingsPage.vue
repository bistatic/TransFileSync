<script setup lang="ts">
import { outdir, nickname, systemLogs, sharedDir, isSharing, status } from "../state";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { ref, computed } from "vue";

const shareStatus = ref("");
const recentLogs = computed(() => [...systemLogs.value].reverse());

async function pickOutdir() {
  const sel = await open({ directory: true, multiple: false, title: "选择接收目录" });
  if (sel) { outdir.value = sel as string; await invoke("save_config_cmd", { outdir: outdir.value }); }
}
async function saveNickname() {
  await invoke("save_config_cmd", { nickname: nickname.value });
  // Update nickname on the node so direct messages include it
  if (nickname.value.trim()) {
    try { await invoke("set_nickname", { nickname: nickname.value.trim() }); } catch {}
    // Also re-announce to group if in a group
    try { await invoke("announce_group", { nickname: nickname.value.trim() }); } catch {}
  }
}
async function openOutdir() {
  if (outdir.value) await invoke("open_path", { path: outdir.value });
}

async function pickSharedDir() {
  const sel = await open({ directory: true, multiple: false, title: "选择共享目录" });
  if (!sel) return;
  try {
    await invoke("set_shared_dir", { path: sel as string });
    sharedDir.value = sel as string;
    isSharing.value = true;
    await invoke("save_config_cmd", { sharedDir: sharedDir.value, isSharing: true });
    shareStatus.value = "共享目录已启用";
  } catch (e) { shareStatus.value = "设置失败: " + e; }
}

async function toggleSharing() {
  if (isSharing.value) {
    try {
      await invoke("clear_shared_dir");
      isSharing.value = false;
      await invoke("save_config_cmd", { isSharing: false });
      shareStatus.value = "共享目录已关闭";
    } catch (e) { shareStatus.value = "关闭失败: " + e; }
  } else if (sharedDir.value) {
    try {
      await invoke("set_shared_dir", { path: sharedDir.value });
      isSharing.value = true;
      await invoke("save_config_cmd", { isSharing: true });
      shareStatus.value = "共享目录已启用";
    } catch (e) { shareStatus.value = "开启失败: " + e; }
  } else {
    await pickSharedDir();
  }
}

async function openSharedDir() {
  if (sharedDir.value) await invoke("open_path", { path: sharedDir.value });
}

async function browseSharedDir() {
  const sel = await open({ directory: true, multiple: false, title: "选择共享目录" });
  if (!sel) return;
  sharedDir.value = sel as string;
  await invoke("save_config_cmd", { sharedDir: sharedDir.value });
  if (!isSharing.value) {
    shareStatus.value = "已选择共享目录（未开启共享）";
  } else {
    try {
      await invoke("set_shared_dir", { path: sharedDir.value });
      shareStatus.value = "共享目录已更新";
    } catch (e) { shareStatus.value = "更新失败: " + e; }
  }
}

</script>

<template>
  <div class="page">
    <div class="section">
      <label>接收目录</label>
      <div class="row">
        <input v-model="outdir" placeholder="选择接收目录" />
        <button class="btn-sm" @click="pickOutdir">浏览…</button>
        <button class="btn-sm" @click="openOutdir" :disabled="!outdir">打开</button>
      </div>
    </div>
    <div class="section">
      <label>聊天昵称</label>
      <div class="row">
        <input v-model="nickname" placeholder="输入昵称" @blur="saveNickname" />
      </div>
    </div>
    <div class="section highlight">
      <label class="new-badge">v1.2.2 共享目录</label>
      <div class="row">
        <span class="status-tag" :class="{ active: isSharing }">{{ isSharing ? "共享中" : "未共享" }}</span>
      </div>
      <div class="row">
        <input :value="sharedDir" placeholder="未设置共享目录" readonly />
        <button class="btn-sm" @click="browseSharedDir" :disabled="!status.includes('已启动')">浏览</button>
        <button class="btn-sm" @click="openSharedDir" :disabled="!sharedDir">打开</button>
        <button class="btn-sm" :class="{ danger: isSharing }" @click="toggleSharing" :disabled="!status.includes('已启动')">{{ isSharing ? "关闭共享" : sharedDir ? "开启共享" : "设置共享目录" }}</button>
      </div>
      <p class="hint">开启后，好友可以浏览和下载此目录中的文件</p>
      <p v-if="shareStatus" class="result">{{ shareStatus }}</p>
    </div>
    <div class="section">
      <label>系统日志</label>
      <div class="logs">
        <div v-if="recentLogs.length === 0" class="empty">暂无日志</div>
        <div v-for="(log, i) in recentLogs" :key="i" class="log-line">{{ log }}</div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.page { display: flex; flex-direction: column; gap: 14px; }
.section { display: flex; flex-direction: column; gap: 8px; padding: 14px; border: 1px solid #e0e0e0; border-radius: 10px; background: #fff; }
.section.highlight { border-color: #396cd8; background: #f8faff; }
label { font-weight: 600; font-size: 13px; }
.new-badge::after { content: " NEW"; color: #fff; background: #396cd8; font-size: 10px; padding: 1px 5px; border-radius: 4px; margin-left: 6px; }
input { padding: 7px 9px; border: 1px solid #ccc; border-radius: 6px; font-family: inherit; font-size: 13px; flex: 1; }
.row { display: flex; gap: 8px; align-items: center; }
.status-tag { font-size: 12px; padding: 2px 10px; border-radius: 12px; background: #eee; color: #888; }
.status-tag.active { background: #2a7; color: #fff; }
.hint { font-size: 12px; color: #888; margin: 0; }
.result { font-size: 13px; color: #555; margin: 0; }
.logs { max-height: 200px; overflow-y: auto; background: #1e1e1e; border-radius: 6px; padding: 8px; }
.empty { color: #666; font-size: 13px; }
.log-line { color: #4ec9b0; font-size: 12px; font-family: monospace; line-height: 1.4; }
.btn-sm { padding: 7px 12px; background: #eee; color: #333; border: none; border-radius: 6px; cursor: pointer; font-size: 13px; }
.btn-sm:hover:not(:disabled) { background: #ddd; }
.btn-sm.danger { background: #d63; color: #fff; }
.btn-sm.danger:hover:not(:disabled) { background: #b22; }
button:disabled { opacity: .45; }
</style>
