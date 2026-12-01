<script setup lang="ts">
import { ref, watch, onMounted } from "vue";
import SideBar from "./components/SideBar.vue";
import ConnectPage from "./pages/ConnectPage.vue";
import FriendsPage from "./pages/FriendsPage.vue";
import FriendDetailPage from "./pages/FriendDetailPage.vue";
import TransferPage from "./pages/TransferPage.vue";
import ChatPage from "./pages/ChatPage.vue";
import SettingsPage from "./pages/SettingsPage.vue";
import RemoteBrowsePage from "./pages/RemoteBrowsePage.vue";
import { initApp, unreadRecv, unreadChat, selectedFriendTicket } from "./state";

initApp();

const currentPage = ref("connect");

watch(currentPage, (page) => {
  if (page === "transfer") unreadRecv.value = 0;
  if (page === "chat") unreadChat.value = 0;
  if (page !== "friends") selectedFriendTicket.value = null;
});

onMounted(() => {
  window.addEventListener("navigate", (e: Event) => {
    const detail = (e as CustomEvent).detail;
    if (detail) currentPage.value = detail;
  });
});
</script>

<template>
  <div class="app-layout">
    <SideBar :current="currentPage" @navigate="currentPage = $event" />
    <main class="content">
      <ConnectPage v-if="currentPage === 'connect'" />
      <template v-else-if="currentPage === 'friends'">
        <FriendDetailPage v-if="selectedFriendTicket" />
        <FriendsPage v-else />
      </template>
      <TransferPage v-else-if="currentPage === 'transfer'" />
      <ChatPage v-else-if="currentPage === 'chat'" />
      <RemoteBrowsePage v-else-if="currentPage === 'remote-browse'" />
      <SettingsPage v-else-if="currentPage === 'settings'" />
    </main>
  </div>
</template>

<style>
:root {
  font-family: Inter, Avenir, Helvetica, Arial, sans-serif;
  font-size: 14px;
  color: #1e2a3a;
  background-color: #f6f7f9;
}
* { box-sizing: border-box; margin: 0; padding: 0; }
.app-layout { display: flex; height: 100vh; }
.content { flex: 1; padding: 16px; overflow-y: auto; }
</style>
