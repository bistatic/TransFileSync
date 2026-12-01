<script setup lang="ts">
import { computed } from "vue";
import { status, unreadRecv, unreadChat } from "../state";

defineProps<{ current: string }>();
const emit = defineEmits<{ (e: "navigate", page: string): void }>();

const items = computed(() => [
  { id: "connect", label: "启动连接", icon: "🔗", badge: 0 },
  { id: "friends", label: "好友列表", icon: "👥", badge: 0 },
  { id: "chat", label: "聊天对话", icon: "💬", badge: unreadChat.value },
  { id: "transfer", label: "文件传输", icon: "📁", badge: unreadRecv.value },
  { id: "remote-browse", label: "共享浏览", icon: "🌐", badge: 0 },
  { id: "settings", label: "系统设置", icon: "⚙️", badge: 0 },
]);

const statusOnline = computed(() => status.value.includes("已启动"));
</script>

<template>
  <nav class="sidebar">
    <div class="logo">TransFileSync v1.2.2</div>
    <button
      v-for="item in items"
      :key="item.id"
      class="nav-item"
      :class="{ active: current === item.id }"
      @click="emit('navigate', item.id)"
    >
      <span class="nav-icon">{{ item.icon }}</span>
      <span class="nav-label">{{ item.label }}</span>
      <span v-if="item.badge > 0" class="badge">{{ item.badge > 99 ? '99+' : item.badge }}</span>
    </button>
    <div class="spacer"></div>
    <div class="status-bar">
      <span class="dot" :class="{ online: statusOnline }"></span>
      <span class="status-text">{{ status }}</span>
    </div>
  </nav>
</template>

<style scoped>
.sidebar {
  width: 180px;
  min-height: 100vh;
  background: #1e2a3a;
  display: flex;
  flex-direction: column;
  padding: 0;
  flex-shrink: 0;
}
.logo {
  color: #fff;
  font-size: 16px;
  font-weight: 700;
  padding: 20px 16px;
  border-bottom: 1px solid #2d3f55;
}
.nav-item {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 12px 16px;
  border: none;
  background: transparent;
  color: #a0b4c8;
  cursor: pointer;
  text-align: left;
  font-size: 14px;
  transition: all 0.15s;
  position: relative;
}
.nav-item:hover { background: #2d3f55; color: #fff; }
.nav-item.active { background: #396cd8; color: #fff; }
.nav-icon { font-size: 18px; }
.badge {
  margin-left: auto;
  background: #e53e3e;
  color: #fff;
  font-size: 11px;
  font-weight: 700;
  min-width: 18px;
  height: 18px;
  border-radius: 9px;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 0 5px;
}
.spacer { flex: 1; }
.status-bar {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 12px 16px;
  border-top: 1px solid #2d3f55;
  color: #a0b4c8;
  font-size: 12px;
}
.dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: #888;
  flex-shrink: 0;
}
.dot.online { background: #2a7; box-shadow: 0 0 6px #2a7; }
.status-text { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
</style>
