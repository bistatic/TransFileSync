package com.cospace.filetrans.p2p

import android.util.Log

object P2PNative {
    private const val TAG = "P2PNative"
    private var loaded = false

    init {
        try {
            System.loadLibrary("transfile_p2p")
            loaded = true
            Log.d(TAG, "native library loaded")
        } catch (e: UnsatisfiedLinkError) {
            Log.e(TAG, "load library failed: ${e.message}")
        }
    }

    fun isAvailable(): Boolean = loaded

    external fun startNode(context: android.content.Context, outdir: String, callback: RecvCallback): String
    external fun getTicket(): String
    external fun ping(ticket: String): Long
    external fun sendFile(ticket: String, path: String): Boolean
    external fun sendMsg(ticket: String, text: String): Boolean
    external fun stop()
    external fun pollLogs(): Array<String>
    external fun regenerateTicket()
    external fun joinGroupChat(passphrase: String, bootstrapTickets: Array<String>): Boolean
    external fun sendGroupMsg(text: String): Boolean
    external fun announceGroup(nickname: String): Boolean
    external fun setNickname(nickname: String)
    external fun getSelfPeerId(): String
    external fun addFriend(name: String, ticket: String): Boolean
    external fun removeFriend(ticket: String): Boolean
    external fun getFriends(): Array<String>
    external fun updateFriend(ticket: String, name: String, remark: String): Boolean
    external fun checkFriendsOnline()

    // v1.2.1 shared directory
    external fun setSharedDir(path: String): Boolean
    external fun clearSharedDir()
    external fun isSharing(): Boolean
    external fun getSharedDir(): String
    external fun listRemoteDir(ticket: String, path: String): String
    external fun downloadFromRemote(ticket: String, path: String): Boolean
    external fun downloadDirFromRemote(ticket: String, path: String): String
}

interface RecvCallback {
    fun onRecvStart(name: String, size: Long)
    fun onRecvProgress(name: String, received: Long, total: Long)
    fun onRecvDone(name: String, size: Long, savedPath: String)
    fun onChatMessage(fromId: String, text: String, fromTicket: String, fromName: String, fromNickname: String)
    fun onPeerTicket(ticket: String)
    fun onFriendUpdated(oldTicket: String, newTicket: String)
    fun onGossipPeer(id: String, name: String)
    fun onGossipMessage(fromId: String, fromName: String, text: String, groupId: String)
    fun onGossipPeerOnline(id: String, online: Boolean)
    fun onFriendOnline(ticket: String, online: Boolean)
}
