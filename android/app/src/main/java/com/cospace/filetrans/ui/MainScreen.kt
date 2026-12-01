package com.cospace.filetrans.ui

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.DocumentsContract
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.ArrowBack
import androidx.compose.material.icons.filled.Chat
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Folder
import androidx.compose.material.icons.filled.Hub
import androidx.compose.material.icons.filled.InsertDriveFile
import androidx.compose.material.icons.filled.People
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.SwapVert
import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.TextButton
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Checkbox
import androidx.compose.material3.TextButton
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.Divider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.cospace.filetrans.NodeService
import com.cospace.filetrans.p2p.P2PNative
import com.cospace.filetrans.p2p.RecvCallback
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject
import org.json.JSONArray
import java.io.File

data class ChatMsg(val from: String, val text: String, val mine: Boolean)
data class SendItem(val path: String, val name: String, val isDir: Boolean)
data class RecvItem(val name: String, val size: Long, val path: String)
data class FriendInfo(var name: String, var ticket: String, var online: Boolean, var remark: String, var peerId: String = "", var chatNickname: String = "")
data class ConversationInfo(var id: String, var title: String, var ticket: String, val msgs: MutableList<ChatMsg>, val isGroup: Boolean)
data class GossipMemberInfo(val id: String, var name: String, var online: Boolean)
data class DirEntry(val name: String, val is_dir: Boolean, val size: Long, val modified: Long)

private fun parseDirEntries(json: String): Pair<List<DirEntry>, String> {
    if (json.isBlank()) return Pair(emptyList(), "获取列表失败")
    return try {
        val obj = org.json.JSONObject(json)
        if (obj.has("error") && !obj.isNull("error")) {
            Pair(emptyList(), obj.getString("error"))
        } else {
            val arr = obj.getJSONArray("entries")
            val entries = mutableListOf<DirEntry>()
            for (i in 0 until arr.length()) {
                val e = arr.getJSONObject(i)
                entries.add(DirEntry(e.getString("name"), e.getBoolean("is_dir"), e.getLong("size"), e.getLong("modified")))
            }
            Pair(entries, "")
        }
    } catch (e: Exception) {
        Pair(emptyList(), "解析失败: ${e.message}")
    }
}

// ---------- helpers ----------
private fun treeUriToFsPath(context: Context, uri: Uri): String? {
    val docId = DocumentsContract.getTreeDocumentId(uri)
    if (docId.startsWith("primary:")) {
        val sub = docId.substringAfter("primary:")
        val base = Environment.getExternalStorageDirectory().absolutePath
        return if (sub.isBlank()) base else "$base/$sub"
    }
    return null
}

/// Resolve a single-document URI (from OpenMultipleDocuments) to a real
/// filesystem path, avoiding an expensive full-file copy to cache.
private fun documentUriToFsPath(context: Context, uri: Uri): String? {
    val docId = try {
        DocumentsContract.getDocumentId(uri)
    } catch (_: Exception) {
        return null
    }
    if (docId.startsWith("primary:")) {
        val sub = docId.substringAfter("primary:")
        val base = Environment.getExternalStorageDirectory().absolutePath
        return if (sub.isBlank()) base else "$base/$sub"
    }
    return null
}

private fun copyUriToTemp(context: Context, uri: Uri): String? {
    return try {
        val input = context.contentResolver.openInputStream(uri) ?: return null
        val name = context.contentResolver.query(uri, null, null, null, null)?.use { c ->
            val idx = c.getColumnIndex("_display_name")
            if (idx >= 0 && c.moveToFirst()) c.getString(idx) else null
        } ?: "temp"
        val temp = File(context.cacheDir, "send_${System.currentTimeMillis()}_$name")
        temp.outputStream().use { out -> input.copyTo(out) }
        input.close()
        temp.absolutePath
    } catch (e: Exception) { null }
}

/// Resolve a file URI to a sendable path: try the real filesystem path
/// first (instant), fall back to copying to cache (slow, only for
/// non-local content providers like cloud drives).
private fun resolveSendPath(context: Context, uri: Uri): String? {
    documentUriToFsPath(context, uri)?.let { return it }
    return copyUriToTemp(context, uri)
}

private fun hasAllFilesAccess(): Boolean {
    return Build.VERSION.SDK_INT < Build.VERSION_CODES.R || Environment.isExternalStorageManager()
}

private fun prefs(context: Context) = context.getSharedPreferences("filetrans_prefs", Context.MODE_PRIVATE)

// Public external storage survives app uninstall (requires MANAGE_EXTERNAL_STORAGE)
private fun pubConfigFile(): File {
    val pubDir = File(Environment.getExternalStorageDirectory(), "TransFileSync")
    if (!pubDir.exists()) pubDir.mkdirs()
    return File(pubDir, "config.txt")
}

private fun canAccessPubStorage(): Boolean {
    return Build.VERSION.SDK_INT < Build.VERSION_CODES.R || Environment.isExternalStorageManager()
}

// Read a config value: try SharedPreferences first, then public storage
private fun loadConfigValue(context: Context, key: String, default: String): String {
    // 1. Try SharedPreferences (always available)
    val sp = prefs(context).getString(key, null)
    if (sp != null) return sp
    // 2. Try public external storage (survives reinstall, but needs permission)
    if (canAccessPubStorage()) {
        val f = pubConfigFile()
        if (f.exists()) {
            for (line in f.readLines()) {
                val eq = line.indexOf('=')
                if (eq > 0 && line.substring(0, eq).trim() == key) {
                    val value = line.substring(eq + 1).trim()
                    if (value.isNotEmpty()) {
                        // Cache in SharedPreferences
                        prefs(context).edit().putString(key, value).apply()
                        return value
                    }
                }
            }
        }
    }
    return default
}

// Save config to BOTH SharedPreferences and public external storage
private fun saveConfig(context: Context, key: String, value: String) {
    // 1. Always save to SharedPreferences
    prefs(context).edit().putString(key, value).apply()
    // 2. Also save to public external storage (if permission granted)
    if (canAccessPubStorage()) {
        val f = pubConfigFile()
        val lines = if (f.exists()) f.readLines().toMutableList() else mutableListOf()
        var found = false
        for (i in lines.indices) {
            val eq = lines[i].indexOf('=')
            if (eq > 0 && lines[i].substring(0, eq).trim() == key) {
                lines[i] = "$key=$value"
                found = true
                break
            }
        }
        if (!found) lines.add("$key=$value")
        f.writeText(lines.joinToString("\n"))
    }
}

// Reload all config from public storage into SharedPreferences (after permission granted)
private fun reloadConfigFromPubStorage(context: Context) {
    if (!canAccessPubStorage()) return
    val f = pubConfigFile()
    if (!f.exists()) return
    val editor = prefs(context).edit()
    for (line in f.readLines()) {
        val eq = line.indexOf('=')
        if (eq > 0) {
            val key = line.substring(0, eq).trim()
            val value = line.substring(eq + 1).trim()
            if (key.isNotEmpty() && value.isNotEmpty()) {
                editor.putString(key, value)
            }
        }
    }
    editor.apply()
}

private fun loadOutdir(context: Context): String {
    val default = context.getExternalFilesDir(null)?.absolutePath ?: context.filesDir.absolutePath
    return loadConfigValue(context, "outdir", default)
}

private fun loadNickname(context: Context): String = loadConfigValue(context, "nickname", "")

private fun loadChatNicknames(context: Context): Map<String, String> {
    val json = loadConfigValue(context, "chatNicknames", "")
    if (json.isBlank()) return emptyMap()
    return try {
        val obj = org.json.JSONObject(json)
        val map = mutableMapOf<String, String>()
        for (key in obj.keys()) {
            map[key] = obj.getString(key)
        }
        map
    } catch (e: Exception) { emptyMap() }
}

private fun saveChatNicknames(context: Context, nicknames: Map<String, String>) {
    val obj = org.json.JSONObject()
    for ((k, v) in nicknames) {
        obj.put(k, v)
    }
    saveConfig(context, "chatNicknames", obj.toString())
}

private fun loadSharedDir(context: Context): String = loadConfigValue(context, "sharedDir", "")
private fun loadIsSharing(context: Context): Boolean = loadConfigValue(context, "isSharing", "false") == "true"

// ---------- tabs ----------
private enum class Tab(val label: String, val icon: ImageVector) {
    Connect("连接", Icons.Default.Hub),
    Friends("好友", Icons.Default.People),
    Chat("聊天", Icons.Default.Chat),
    Transfer("传输", Icons.Default.SwapVert),
    Browse("浏览", Icons.Default.Folder),
    Settings("设置", Icons.Default.Settings),
}

// ---------- main screen ----------
@OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)
@Composable
fun MainScreen() {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()

    var outdir by remember { mutableStateOf(loadOutdir(context)) }
    var nickname by remember { mutableStateOf(loadNickname(context)) }
    var nodeTicket by remember { mutableStateOf("") }
    var peerTicket by remember { mutableStateOf("") }
    var rttText by remember { mutableStateOf("") }
    var sendResult by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    val logs = remember { mutableStateListOf<String>() }
    val recvLog = remember { mutableStateListOf<RecvItem>() }
    var recvProgress by remember { mutableStateOf<Triple<String, Long, Long>?>(null) }
    var chatInput by remember { mutableStateOf("") }

    val sendItems = remember { mutableStateListOf<SendItem>() }
    var sending by remember { mutableStateOf(false) }
    var pickingFiles by remember { mutableStateOf(false) }
    val allFilesGranted = remember { mutableStateOf(hasAllFilesAccess()) }
    var unreadRecv by remember { mutableStateOf(0) }
    var unreadChat by remember { mutableStateOf(0) }
    val knownTickets = remember { mutableStateListOf<String>() }
    val savedPeers = remember { mutableStateListOf<String>() }
    val nodeOnline = remember { derivedStateOf { nodeTicket.isNotEmpty() && !nodeTicket.startsWith("ERROR:") } }
    var currentTab by remember { mutableStateOf(Tab.Connect) }
    var groupPassphrase by remember { mutableStateOf("") }
    var groupJoined by remember { mutableStateOf(false) }
    val groupMembers = remember { mutableStateListOf<GossipMemberInfo>() }
    val chatNicknames = remember { mutableStateMapOf<String, String>().also { it.putAll(loadChatNicknames(context)) } }
    val ownedGroupIds = remember { mutableStateListOf<String>() }
    val kickedGroupIds = remember { mutableStateListOf<String>() }
    val friendsList = remember { mutableStateListOf<FriendInfo>() }
    val conversations = remember { mutableStateListOf<ConversationInfo>() }
    var activeConvId by remember { mutableStateOf<String?>(null) }
    var selectedFriendTicket by remember { mutableStateOf<String?>(null) }
    var transferTargetTicket by remember { mutableStateOf("") }
    var transferTargetName by remember { mutableStateOf("") }

    // v1.2.1 shared directory state
    var sharedDir by remember { mutableStateOf(loadSharedDir(context)) }
    var isSharing by remember { mutableStateOf(loadIsSharing(context)) }
    var remoteBrowseTicket by remember { mutableStateOf("") }
    var remoteBrowsePath by remember { mutableStateOf("") }
    var remoteDirEntries by remember { mutableStateOf<List<DirEntry>>(emptyList()) }
    var remoteBrowseError by remember { mutableStateOf("") }
    var remoteBrowseLoading by remember { mutableStateOf(false) }
    var remoteBrowseStack by remember { mutableStateOf<List<String>>(emptyList()) }
    var remoteDownloadResult by remember { mutableStateOf("") }
    var dirDownloadResult by remember { mutableStateOf("") }

    val callback = remember {
        object : RecvCallback {
            override fun onRecvStart(name: String, size: Long) {
                recvProgress = Triple(name, 0L, size)
            }
            override fun onRecvProgress(name: String, received: Long, total: Long) {
                recvProgress = Triple(name, received, total)
            }
            override fun onRecvDone(name: String, size: Long, savedPath: String) {
                recvLog.add(0, RecvItem(name, size, savedPath))
                recvProgress = null
                logs.add(0, "接收完成: $name -> $savedPath")
                if (currentTab != Tab.Transfer) unreadRecv++
            }
            override fun onChatMessage(fromId: String, text: String, fromTicket: String, fromName: String, fromNickname: String) {
                // Store sender's chat nickname (from direct message, independent of group)
                if (fromNickname.isNotBlank()) {
                    chatNicknames[fromId] = fromNickname
                    saveChatNicknames(context, chatNicknames.toMap())
                    // Also update the friend's chatNickname for immediate UI refresh
                    val idx = friendsList.indexOfFirst { it.peerId == fromId }
                    if (idx >= 0 && friendsList[idx].chatNickname != fromNickname) {
                        friendsList[idx] = friendsList[idx].copy(chatNickname = fromNickname)
                    }
                }
                // Intercept group invite messages
                if (text.startsWith("__GROUP_INVITE__:")) {
                    val passphrase = text.removePrefix("__GROUP_INVITE__:")
                    val bootstrap = if (fromTicket.isNotBlank()) arrayOf(fromTicket) else emptyArray()
                    scope.launch {
                        val ok = withContext(Dispatchers.IO) {
                            runCatching { P2PNative.joinGroupChat(passphrase, bootstrap) }.getOrElse { false }
                        }
                        if (ok) {
                            groupJoined = true
                            groupMembers.clear()
                            if (nickname.isNotBlank()) {
                                groupMembers.add(GossipMemberInfo("self", nickname, true))
                            }
                            val convId = "group:$passphrase"
                            kickedGroupIds.remove(convId)
                            if (conversations.find { it.id == convId } == null) {
                                conversations.add(0, ConversationInfo(convId, "群聊: $passphrase", "", mutableStateListOf(), true))
                            }
                            activeConvId = convId
                            if (nickname.isNotBlank()) {
                                withContext(Dispatchers.IO) { runCatching { P2PNative.announceGroup(nickname) } }
                            }
                            logs.add(0, "收到群聊邀请: $passphrase")
                        }
                    }
                    return
                }

                val displayName = fromName.ifBlank { fromId.take(8) }
                if (currentTab != Tab.Chat) unreadChat++
                if (fromTicket.isNotBlank() && !knownTickets.contains(fromTicket)) {
                    knownTickets.add(fromTicket)
                }

                // Match or create a conversation using the sender's full public key / ticket.
                var matchedConv: ConversationInfo? = null

                // 1) If we have the sender's ticket, match by it directly
                if (fromTicket.isNotBlank()) {
                    matchedConv = conversations.find { it.id == fromTicket }
                    // 1b) If fromTicket doesn't match any conversation id, check if this
                    //     ticket belongs to a known friend whose ticket may have changed.
                    if (matchedConv == null) {
                        // Check if fromTicket matches a known friend
                        val friendMatch = friendsList.find { it.ticket == fromTicket }
                        if (friendMatch != null) {
                            matchedConv = conversations.find { !it.isGroup && it.id == friendMatch.ticket }
                        }
                        // If not found by friend list, iterate knownTickets to find which
                        // known peer this fromTicket maps to (ticket may have changed).
                        if (matchedConv == null) {
                            for (kt in knownTickets) {
                                if (kt == fromTicket) continue
                                val conv = conversations.find { !it.isGroup && it.id == kt }
                                if (conv != null && knownTickets.contains(fromTicket)) {
                                    conv.id = fromTicket
                                    conv.ticket = fromTicket
                                    matchedConv = conv
                                    break
                                }
                            }
                        }
                        // Migrate conversation to new ticket if matched
                        if (matchedConv != null && matchedConv.id != fromTicket) {
                            matchedConv.id = fromTicket
                            matchedConv.ticket = fromTicket
                        }
                    }
                    if (matchedConv == null) {
                        val newConv = ConversationInfo(
                            fromTicket,
                            displayName,
                            fromTicket,
                            mutableStateListOf(),
                            false,
                        )
                        conversations.add(0, newConv)
                        matchedConv = newConv
                    } else if (matchedConv.title != displayName) {
                        matchedConv.title = displayName
                    }
                }

                // 2) Match by the sender's public key stored in conversation id
                if (matchedConv == null) {
                    val oldConv = conversations.find { !it.isGroup && it.id == fromId }
                    if (oldConv != null) {
                        if (fromTicket.isNotBlank()) {
                            oldConv.id = fromTicket
                            oldConv.ticket = fromTicket
                        }
                        if (displayName.isNotBlank()) oldConv.title = displayName
                        matchedConv = oldConv
                    }
                }

                // 3) Fallback: create a new conversation keyed by the public key
                if (matchedConv == null) {
                    val newConv = ConversationInfo(
                        fromTicket.ifBlank { fromId },
                        displayName,
                        fromTicket,
                        mutableStateListOf(),
                        false,
                    )
                    conversations.add(0, newConv)
                    matchedConv = newConv
                }

                matchedConv.msgs.add(ChatMsg(displayName, text, false))
            }
            override fun onPeerTicket(ticket: String) {
                logs.add(0, "收到对端 ticket 同步: ${ticket.takeLast(8)}")
                if (!knownTickets.contains(ticket)) {
                    knownTickets.add(ticket)
                    savedPeers.add(ticket)
                }
            }
            override fun onFriendUpdated(oldTicket: String, newTicket: String) {
                val idx = friendsList.indexOfFirst { it.ticket == oldTicket }
                if (idx >= 0) {
                    friendsList[idx] = friendsList[idx].copy(ticket = newTicket)
                }
                // Migrate conversation keyed by old ticket
                val conv = conversations.find { !it.isGroup && (it.id == oldTicket || it.ticket == oldTicket) }
                if (conv != null) {
                    conv.id = newTicket
                    conv.ticket = newTicket
                }
            }
            override fun onGossipPeer(id: String, name: String) {
                logs.add(0, "群聊成员: $name ($id)")
                val existing = groupMembers.find { it.id == id }
                if (existing != null) {
                    existing.name = name
                } else {
                    groupMembers.add(GossipMemberInfo(id, name, true))
                    // Add join system message
                    val gid = "group:${groupPassphrase.trim()}"
                    val conv = conversations.find { it.id == gid && it.isGroup }
                    conv?.msgs?.add(ChatMsg("system", "$name 加入群", false))
                }
                // Persist chat nickname for this peer_id (independent of group membership)
                chatNicknames[id] = name
                saveChatNicknames(context, chatNicknames.toMap())
                // Sync friend name and chatNickname
                val fIdx = friendsList.indexOfFirst { it.peerId == id }
                if (fIdx >= 0) {
                    val f = friendsList[fIdx]
                    val nodeCode = f.ticket.takeLast(8)
                    if (f.name == nodeCode || f.name.isBlank()) {
                        f.name = name
                        scope.launch { withContext(Dispatchers.IO) { runCatching { P2PNative.updateFriend(f.ticket, name, f.remark) } } }
                    }
                    if (f.chatNickname != name) {
                        friendsList[fIdx] = f.copy(chatNickname = name)
                    }
                }
            }
            override fun onGossipPeerOnline(id: String, online: Boolean) {
                logs.add(0, "群聊成员 $id ${if (online) "上线" else "离线"}")
                val m = groupMembers.find { it.id == id }
                if (m != null && m.online != online) {
                    m.online = online
                    if (m.name.isNotBlank()) {
                        val gid = "group:${groupPassphrase.trim()}"
                        val conv = conversations.find { it.id == gid && it.isGroup }
                        conv?.msgs?.add(ChatMsg("system", "${m.name} ${if (online) "上线" else "离线"}", false))
                    }
                }
            }
            override fun onGossipMessage(fromId: String, fromName: String, text: String, groupId: String) {
                val gid = groupId.ifBlank { "group:default" }

                // Intercept group name change
                if (text.startsWith("__GROUP_NAME__:")) {
                    val rest = text.removePrefix("__GROUP_NAME__:")
                    val newlineIdx = rest.indexOf("\n")
                    val newName = if (newlineIdx >= 0) rest.substring(0, newlineIdx) else rest
                    val conv = conversations.find { it.id == gid }
                    if (conv != null) conv.title = newName
                    // If there's actual message content after the newline, show it
                    if (newlineIdx >= 0) {
                        val actualText = rest.substring(newlineIdx + 1)
                        if (currentTab != Tab.Chat) unreadChat++
                        var groupConv = conversations.find { it.id == gid }
                        if (groupConv == null) {
                            groupConv = ConversationInfo(gid, "群聊", "", mutableStateListOf(), true)
                            conversations.add(0, groupConv)
                        }
                        groupConv.msgs.add(ChatMsg(fromName, actualText, false))
                    }
                    return
                }

                // Intercept group kick
                if (text.startsWith("__GROUP_KICK__:")) {
                    val kickedId = text.removePrefix("__GROUP_KICK__:")
                    groupMembers.removeAll { m -> m.id == kickedId }
                    // Check if we are the kicked member
                    scope.launch {
                        val myId = withContext(Dispatchers.IO) {
                            runCatching { P2PNative.getSelfPeerId() }.getOrElse { "" }
                        }
                        if (myId == kickedId) {
                            kickedGroupIds.add(gid)
                        }
                    }
                    return
                }

                if (currentTab != Tab.Chat) unreadChat++
                var groupConv = conversations.find { it.id == gid }
                if (groupConv == null) {
                    groupConv = ConversationInfo(gid, "群聊", "", mutableStateListOf(), true)
                    conversations.add(0, groupConv)
                }
                groupConv.msgs.add(ChatMsg(fromName, text, false))
            }
            override fun onFriendOnline(ticket: String, online: Boolean) {
                val idx = friendsList.indexOfFirst { it.ticket == ticket }
                if (idx >= 0) {
                    friendsList[idx] = friendsList[idx].copy(online = online)
                }
                logs.add(0, "好友 ${ticket.takeLast(8)} ${if (online) "上线" else "离线"}")
            }
        }
    }

    LaunchedEffect(Unit) {
        while (true) {
            delay(300)
            val newLogs = withContext(Dispatchers.IO) {
                runCatching { P2PNative.pollLogs() }.getOrElse { emptyArray() }
            }
            newLogs.reversed().forEach { line -> logs.add(0, line) }
        }
    }

    val pickOutdir = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
        if (uri != null) {
            context.contentResolver.takePersistableUriPermission(uri, android.content.Intent.FLAG_GRANT_READ_URI_PERMISSION or android.content.Intent.FLAG_GRANT_WRITE_URI_PERMISSION)
            val path = treeUriToFsPath(context, uri)
            if (path != null && (allFilesGranted.value || java.io.File(path).canWrite())) {
                outdir = path
                saveConfig(context, "outdir", path)
                logs.add(0, "接收目录: $path")
            } else if (path != null) {
                logs.add(0, "提示: 需要授权「所有文件访问权限」才能使用此目录")
            } else {
                logs.add(0, "ERROR: 无法获取目录路径")
            }
        }
    }

    val allFilesLauncher = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) {
        allFilesGranted.value = hasAllFilesAccess()
        if (allFilesGranted.value) {
            logs.add(0, "✓ 已获得所有文件访问权限")
            // Reload config from public storage (survives reinstall)
            reloadConfigFromPubStorage(context)
            nickname = loadNickname(context)
            sharedDir = loadSharedDir(context)
            isSharing = loadIsSharing(context)
        }
    }

    val pickFiles = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        if (uris.isNotEmpty()) {
            pickingFiles = true
            scope.launch {
                uris.forEach { uri ->
                    val path = withContext(Dispatchers.IO) { resolveSendPath(context, uri) }
                    if (path != null) {
                        val name = File(path).name
                        sendItems.add(SendItem(path, name, false))
                    }
                }
                pickingFiles = false
            }
        }
    }

    val pickDir = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
        if (uri != null) {
            scope.launch {
                val path = withContext(Dispatchers.IO) { treeUriToFsPath(context, uri) }
                if (path != null) {
                    val name = File(path).name
                    sendItems.add(SendItem(path, name, true))
                } else {
                    logs.add(0, "ERROR: 无法获取文件夹路径")
                }
            }
        }
    }

    val pickSharedDir = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
        if (uri != null) {
            context.contentResolver.takePersistableUriPermission(uri, android.content.Intent.FLAG_GRANT_READ_URI_PERMISSION)
            scope.launch {
                val path = withContext(Dispatchers.IO) { treeUriToFsPath(context, uri) }
                if (path != null) {
                    sharedDir = path
                    saveConfig(context, "sharedDir", path)
                    if (isSharing) {
                        withContext(Dispatchers.IO) { runCatching { P2PNative.setSharedDir(path) } }
                    }
                    logs.add(0, "共享目录: $path")
                }
            }
        }
    }

    LaunchedEffect(Unit) {
        // Load friends from native on startup
        val entries = withContext(Dispatchers.IO) {
            runCatching { P2PNative.getFriends() }.getOrElse { emptyArray() }
        }
        entries.forEach { e ->
            val parts = e.split("\t", limit = 5)
            if (parts.size >= 2) {
                friendsList.add(FriendInfo(parts[0], parts[1], false, if (parts.size > 2) parts[2] else "", if (parts.size > 3) parts[3] else "", if (parts.size > 4) parts[4] else ""))
            }
        }
    }

    LaunchedEffect(currentTab) {
        // Load friends when entering the Friends tab (node should be started by then)
        if (currentTab == Tab.Friends && friendsList.isEmpty()) {
            val entries = withContext(Dispatchers.IO) {
                runCatching { P2PNative.getFriends() }.getOrElse { emptyArray() }
            }
            entries.forEach { e ->
                val parts = e.split("\t", limit = 5)
                if (parts.size >= 2 && !friendsList.any { it.ticket == parts[1] }) {
                    friendsList.add(FriendInfo(parts[0], parts[1], false, if (parts.size > 2) parts[2] else "", if (parts.size > 3) parts[3] else "", if (parts.size > 4) parts[4] else ""))
                }
            }
        }
        when (currentTab) {
            Tab.Transfer -> unreadRecv = 0
            Tab.Chat -> unreadChat = 0
            else -> {}
        }
    }

    Scaffold(
        bottomBar = {
            NavigationBar {
                Tab.entries.forEach { tab ->
                    val badge = when (tab) {
                        Tab.Transfer -> unreadRecv
                        Tab.Chat -> unreadChat
                        else -> 0
                    }
                    NavigationBarItem(
                        selected = currentTab == tab,
                        onClick = { currentTab = tab },
                        icon = {
                            if (badge > 0) {
                                BadgedBox(badge = { Badge { Text(if (badge > 99) "99+" else badge.toString()) } }) {
                                    Icon(tab.icon, contentDescription = tab.label)
                                }
                            } else {
                                Icon(tab.icon, contentDescription = tab.label)
                            }
                        },
                        label = { Text(tab.label) },
                    )
                }
            }
        },
    ) { padding ->
        Box(modifier = Modifier.fillMaxSize().padding(padding)) {
            when (currentTab) {
                Tab.Connect -> ConnectScreen(
                    outdir = outdir,
                    nodeTicket = nodeTicket,
                    peerTicket = peerTicket,
                    rttText = rttText,
                    busy = busy,
                    allFilesGranted = allFilesGranted.value,
                    onPickOutdir = { pickOutdir.launch(null) },
                    onRequestAllFiles = {
                        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                            allFilesLauncher.launch(Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION).apply {
                                data = Uri.parse("package:${context.packageName}")
                            })
                        }
                    },
                    onOutdirChange = { outdir = it },
                    onStartNode = {
                        if (!busy) {
                            busy = true
                            saveConfig(context, "outdir", outdir)
                            nodeTicket = "正在启动..."
                            scope.launch {
                                NodeService.start(context)
                                val ticket = withContext(Dispatchers.IO) {
                                    runCatching { P2PNative.startNode(context, outdir, callback) }
                                        .getOrElse { "ERROR: ${it.message}" }
                                }
                                nodeTicket = ticket
                                busy = false
                                // Restore shared directory if previously enabled
                                if (sharedDir.isNotBlank() && isSharing) {
                                    withContext(Dispatchers.IO) {
                                        runCatching { P2PNative.setSharedDir(sharedDir) }
                                    }
                                }
                                // Re-join all existing group conversations after restart
                                if (!ticket.startsWith("ERROR")) {
                                    // Set nickname on node so direct messages include it
                                    if (nickname.isNotBlank()) {
                                        withContext(Dispatchers.IO) { runCatching { P2PNative.setNickname(nickname) } }
                                    }
                                    for (conv in conversations) {
                                        if (!conv.isGroup) continue
                                        if (conv.id in kickedGroupIds) continue
                                        val passphrase = if (conv.id.startsWith("group:")) conv.id.removePrefix("group:") else ""
                                        if (passphrase.isBlank()) continue
                                        withContext(Dispatchers.IO) {
                                            runCatching { P2PNative.joinGroupChat(passphrase, emptyArray()) }
                                        }
                                        if (nickname.isNotBlank()) {
                                            withContext(Dispatchers.IO) {
                                                runCatching { P2PNative.announceGroup(nickname) }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    },
                    onStopNode = {
                        scope.launch {
                            withContext(Dispatchers.IO) { runCatching { P2PNative.stop() } }
                            NodeService.stop(context)
                            nodeTicket = ""
                            rttText = ""
                            logs.add(0, "节点已停止")
                        }
                    },
                    onPeerTicketChange = { peerTicket = it },
                    onPing = {
                        scope.launch {
                            val rtt = withContext(Dispatchers.IO) {
                                runCatching { P2PNative.ping(peerTicket.trim()) }.getOrElse { -1L }
                            }
                            rttText = if (rtt >= 0) "✓ RTT: ${rtt}ms" else "✗ 连接失败"
                        }
                    },
                    onCopyTicket = {
                        val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as android.content.ClipboardManager
                        cm.setPrimaryClip(android.content.ClipData.newPlainText("ticket", nodeTicket))
                        logs.add(0, "✓ Ticket 已复制")
                    },
                    onRegenerateTicket = {
                        scope.launch {
                            withContext(Dispatchers.IO) { runCatching { P2PNative.regenerateTicket() } }
                            logs.add(0, "已重新生成密钥，请停止后重新启动节点")
                        }
                    },
                )
                Tab.Friends -> {
                    val selectedFriend = friendsList.find { it.ticket == selectedFriendTicket }
                    if (selectedFriend != null) {
                        FriendDetailScreen(
                            friend = selectedFriend,
                            onBack = { selectedFriendTicket = null },
                            onSaveEdit = { name, remark ->
                                scope.launch {
                                    val ok = withContext(Dispatchers.IO) {
                                        runCatching { P2PNative.updateFriend(selectedFriend.ticket, name, remark) }.getOrElse { false }
                                    }
                                    if (ok) {
                                        val idx = friendsList.indexOfFirst { it.ticket == selectedFriend.ticket }
                                        if (idx >= 0) {
                                            val old = friendsList[idx]
                                            friendsList[idx] = FriendInfo(name, old.ticket, old.online, remark, old.peerId, old.chatNickname)
                                        }
                                    }
                                }
                            },
                            onSendMessage = {
                                val conv = conversations.find { it.id == selectedFriend.ticket }
                                if (conv == null) {
                                    val newConv = ConversationInfo(selectedFriend.ticket, selectedFriend.name, selectedFriend.ticket, mutableStateListOf(), false)
                                    conversations.add(0, newConv)
                                    activeConvId = newConv.id
                                } else {
                                    activeConvId = conv.id
                                }
                                peerTicket = selectedFriend.ticket
                                selectedFriendTicket = null
                                currentTab = Tab.Chat
                            },
                            onSendFile = {
                                transferTargetTicket = selectedFriend.ticket
                                transferTargetName = selectedFriend.name
                                selectedFriendTicket = null
                                currentTab = Tab.Transfer
                            },
                        )
                    } else {
                        FriendsScreen(
                            friends = friendsList,
                            onAddFriend = { name, ticket ->
                                val finalName = if (name.isBlank()) ticket.takeLast(8) else name
                                scope.launch {
                                    val ok = withContext(Dispatchers.IO) {
                                        runCatching { P2PNative.addFriend(finalName, ticket) }.getOrElse { false }
                                    }
                                    if (ok) {
                                        friendsList.add(FriendInfo(finalName, ticket, false, ""))
                                        logs.add(0, "已添加好友: $finalName")
                                    }
                                }
                            },
                            onRemoveFriend = { ticket ->
                                scope.launch {
                                    withContext(Dispatchers.IO) { runCatching { P2PNative.removeFriend(ticket) } }
                                    friendsList.removeAll { it.ticket == ticket }
                                }
                            },
                            onCheckOnline = {
                                scope.launch {
                                    withContext(Dispatchers.IO) { runCatching { P2PNative.checkFriendsOnline() } }
                                }
                            },
                            onOpenChat = { friend ->
                                selectedFriendTicket = friend.ticket
                            },
                        )
                    }
                }
                Tab.Transfer -> TransferScreen(
                    sendItems = sendItems,
                    sendResult = sendResult,
                    sending = sending,
                    pickingFiles = pickingFiles,
                    recvLog = recvLog,
                    recvProgress = recvProgress,
                    peerTicket = peerTicket,
                    targetName = transferTargetName.ifBlank { 
                        friendsList.find { it.ticket == (transferTargetTicket.ifBlank { peerTicket }) }?.name ?: ""
                    },
                    targetTicket = transferTargetTicket.ifBlank { peerTicket },
                    onPickFiles = { pickFiles.launch(arrayOf("*/*")) },
                    onPickDir = { pickDir.launch(null) },
                    onRemoveItem = { idx -> sendItems.removeAt(idx) },
                    onSendAll = {
                        if (!sending && sendItems.isNotEmpty()) {
                            sending = true
                            sendResult = "发送中..."
                            scope.launch {
                                var totalFiles = 0
                                var ok = true
                                for (item in sendItems) {
                                    val r = withContext(Dispatchers.IO) {
                                        runCatching { P2PNative.sendFile(peerTicket.trim(), item.path) }.getOrElse { false }
                                    }
                                    if (r) totalFiles++ else ok = false
                                }
                                sendResult = if (ok) "✓ 已发送 $totalFiles 项" else "✗ 部分发送失败 ($totalFiles/${sendItems.size})"
                                if (ok) sendItems.clear()
                                sending = false
                            }
                        }
                    },
                    onOpenRecv = { path ->
                        runCatching {
                            context.startActivity(Intent(Intent.ACTION_VIEW).apply {
                                val uri = Uri.parse(path)
                                setDataAndType(uri, "*/*")
                                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                            })
                        }
                    },
                )
                Tab.Chat -> ChatScreen(
                    chatInput = chatInput,
                    peerTicket = peerTicket,
                    nickname = nickname,
                    conversations = conversations,
                    activeConvId = activeConvId,
                    friends = friendsList,
                    groupMembers = groupMembers,
                    ownedGroupIds = ownedGroupIds.toSet(),
                    kickedGroupIds = kickedGroupIds.toSet(),
                    groupPassphrase = groupPassphrase,
                    groupJoined = groupJoined,
                    onActiveConvChange = { activeConvId = it },
                    onGroupPassphraseChange = { groupPassphrase = it },
                    onJoinGroup = {
                        if (groupPassphrase.isNotBlank()) {
                            scope.launch {
                                val bootstrap = savedPeers.toTypedArray()
                                if (peerTicket.isNotBlank()) savedPeers.add(peerTicket.trim())
                                val ok = withContext(Dispatchers.IO) {
                                    runCatching {
                                        P2PNative.joinGroupChat(groupPassphrase.trim(), savedPeers.toTypedArray())
                                    }.getOrElse { false }
                                }
                                if (ok) {
                                    groupJoined = true
                                    groupMembers.clear()
                                    if (nickname.isNotBlank()) {
                                        groupMembers.add(GossipMemberInfo("self", nickname, true))
                                    }
                                    val convId = "group:${groupPassphrase.trim()}"
                                    ownedGroupIds.add(convId)
                                    kickedGroupIds.remove(convId)
                                    if (conversations.find { it.id == convId } == null) {
                                        conversations.add(0, ConversationInfo(convId, "群聊: ${groupPassphrase.trim()}", "", mutableStateListOf(), true))
                                    }
                                    activeConvId = convId
                                    if (nickname.isNotBlank()) {
                                        withContext(Dispatchers.IO) {
                                            runCatching { P2PNative.announceGroup(nickname) }
                                        }
                                    }
                                    logs.add(0, "已加入群聊: ${groupPassphrase.trim()}")
                                } else {
                                    logs.add(0, "加入群聊失败")
                                }
                            }
                        }
                    },
                    onChatInputChange = { chatInput = it },
                    onSend = {
                        if (chatInput.isBlank()) return@ChatScreen
                        val rawText = chatInput
                        chatInput = ""
                        val conv = conversations.find { it.id == activeConvId }
                        val isOwner = conv?.isGroup == true && conv.id in ownedGroupIds
                        val sendText = if (isOwner) "__GROUP_NAME__:${conv?.title}\n$rawText" else rawText
                        val sendTicket = conv?.ticket?.takeIf { it.isNotBlank() } ?: peerTicket.takeIf { it.isNotBlank() }
                        scope.launch {
                            conv?.msgs?.add(ChatMsg("me", rawText, true))
                            if (conv?.isGroup == true) {
                                withContext(Dispatchers.IO) { runCatching { P2PNative.sendGroupMsg(sendText) } }
                            } else if (!sendTicket.isNullOrBlank()) {
                                withContext(Dispatchers.IO) { runCatching { P2PNative.sendMsg(sendTicket.trim(), sendText) } }
                            }
                        }
                    },
                    onStartFriendChat = { friend ->
                        val conv = conversations.find { it.id == friend.ticket }
                        if (conv == null) {
                            val newConv = ConversationInfo(friend.ticket, friend.name, friend.ticket, mutableStateListOf(), false)
                            conversations.add(0, newConv)
                            activeConvId = newConv.id
                        } else {
                            activeConvId = conv.id
                        }
                        peerTicket = friend.ticket
                    },
                    onInviteMembers = { selectedFriends ->
                        val passphrase = groupPassphrase.trim()
                        if (passphrase.isBlank()) return@ChatScreen
                        val inviteText = "__GROUP_INVITE__:$passphrase"
                        scope.launch {
                            withContext(Dispatchers.IO) {
                                for (f in selectedFriends) {
                                    if (f.ticket.isNotBlank()) {
                                        runCatching { P2PNative.sendMsg(f.ticket, inviteText) }
                                    }
                                }
                            }
                        }
                    },
                    onRenameGroup = { groupId, newName ->
                        val conv = conversations.find { it.id == groupId }
                        if (conv != null && newName.isNotBlank()) {
                            conv.title = newName
                            scope.launch {
                                withContext(Dispatchers.IO) {
                                    runCatching { P2PNative.sendGroupMsg("__GROUP_NAME__:$newName") }
                                }
                            }
                        }
                    },
                    onKickMembers = { ids ->
                        scope.launch {
                            withContext(Dispatchers.IO) {
                                for (id in ids) {
                                    runCatching { P2PNative.sendGroupMsg("__GROUP_KICK__:$id") }
                                }
                            }
                        }
                    },
                    onMemberClick = { memberId ->
                        val friend = friendsList.find { it.peerId == memberId }
                        if (friend != null) {
                            selectedFriendTicket = friend.ticket
                            currentTab = Tab.Friends
                        }
                    },
                )
                Tab.Browse -> BrowseScreen(
                    friends = friendsList,
                    nodeOnline = nodeOnline.value,
                    remoteBrowseTicket = remoteBrowseTicket,
                    onSelectFriend = { remoteBrowseTicket = it; remoteBrowseStack = emptyList() },
                    remoteBrowseLoading = remoteBrowseLoading,
                    remoteBrowseError = remoteBrowseError,
                    remoteDirEntries = remoteDirEntries,
                    remoteBrowsePath = remoteBrowsePath,
                    remoteBrowseStack = remoteBrowseStack,
                    remoteDownloadResult = remoteDownloadResult,
                    dirDownloadResult = dirDownloadResult,
                    onListDir = { path ->
                        if (remoteBrowseTicket.isNotBlank()) {
                            remoteBrowseLoading = true
                            remoteBrowseError = ""
                            scope.launch {
                                val json = withContext(Dispatchers.IO) {
                                    runCatching { P2PNative.listRemoteDir(remoteBrowseTicket.trim(), path) }.getOrElse { "" }
                                }
                                val (entries, err) = parseDirEntries(json)
                                remoteDirEntries = entries
                                remoteBrowseError = err
                                if (err.isBlank()) remoteBrowsePath = path
                                remoteBrowseLoading = false
                            }
                        }
                    },
                    onEnterDir = { name ->
                        val newPath = if (remoteBrowsePath.isBlank()) name else "${remoteBrowsePath}/$name"
                        remoteBrowseStack = remoteBrowseStack + remoteBrowsePath
                        // Trigger fresh list
                        scope.launch {
                            remoteBrowseLoading = true
                            remoteBrowseError = ""
                            val json = withContext(Dispatchers.IO) {
                                runCatching { P2PNative.listRemoteDir(remoteBrowseTicket.trim(), newPath) }.getOrElse { "" }
                            }
                            val (entries, err) = parseDirEntries(json)
                            remoteDirEntries = entries
                            remoteBrowseError = err
                            if (err.isBlank()) remoteBrowsePath = newPath
                            remoteBrowseLoading = false
                        }
                    },
                    onGoBack = {
                        val prev = remoteBrowseStack.lastOrNull() ?: return@BrowseScreen
                        remoteBrowseStack = remoteBrowseStack.dropLast(1)
                        scope.launch {
                            remoteBrowseLoading = true
                            remoteBrowseError = ""
                            val json = withContext(Dispatchers.IO) {
                                runCatching { P2PNative.listRemoteDir(remoteBrowseTicket.trim(), prev) }.getOrElse { "" }
                            }
                            val (entries, err) = parseDirEntries(json)
                            remoteDirEntries = entries
                            remoteBrowseError = err
                            if (err.isBlank()) remoteBrowsePath = prev
                            remoteBrowseLoading = false
                        }
                    },
                    onGoRoot = {
                        remoteBrowseStack = emptyList()
                        scope.launch {
                            remoteBrowseLoading = true
                            remoteBrowseError = ""
                            val json = withContext(Dispatchers.IO) {
                                runCatching { P2PNative.listRemoteDir(remoteBrowseTicket.trim(), "") }.getOrElse { "" }
                            }
                            val (entries, err) = parseDirEntries(json)
                            remoteDirEntries = entries
                            remoteBrowseError = err
                            if (err.isBlank()) remoteBrowsePath = ""
                            remoteBrowseLoading = false
                        }
                    },
                    onDownloadFile = { name ->
                        if (remoteBrowseTicket.isNotBlank()) {
                            val filePath = if (remoteBrowsePath.isBlank()) name else "${remoteBrowsePath}/$name"
                            remoteDownloadResult = "正在下载: $name"
                            scope.launch {
                                val ok = withContext(Dispatchers.IO) {
                                    runCatching { P2PNative.downloadFromRemote(remoteBrowseTicket.trim(), filePath) }.getOrElse { false }
                                }
                                remoteDownloadResult = if (ok) "✓ $name 下载完成" else "✗ $name 下载失败"
                            }
                        }
                    },
                    onDownloadDir = { name ->
                        if (remoteBrowseTicket.isNotBlank()) {
                            val dirPath = if (remoteBrowsePath.isBlank()) name else "${remoteBrowsePath}/$name"
                            dirDownloadResult = "正在下载目录: $name"
                            scope.launch {
                                val json = withContext(Dispatchers.IO) {
                                    runCatching { P2PNative.downloadDirFromRemote(remoteBrowseTicket.trim(), dirPath) }.getOrElse { "" }
                                }
                                if (json.isNotBlank()) {
                                    try {
                                        val obj = org.json.JSONObject(json)
                                        if (obj.has("error")) {
                                            dirDownloadResult = "✗ 下载失败: ${obj.getString("error")}"
                                        } else {
                                            val files = obj.getInt("files")
                                            val bytes = obj.getLong("bytes")
                                            dirDownloadResult = "✓ $name 下载完成 ($files 个文件)"
                                        }
                                    } catch (e: Exception) {
                                        dirDownloadResult = "✗ 解析失败: ${e.message}"
                                    }
                                } else {
                                    dirDownloadResult = "✗ 下载失败"
                                }
                            }
                        }
                    },
                    onDownloadCurrentDir = {
                        if (remoteBrowseTicket.isNotBlank()) {
                            val label = remoteBrowsePath.ifBlank { "根目录" }
                            dirDownloadResult = "正在下载: $label"
                            scope.launch {
                                val json = withContext(Dispatchers.IO) {
                                    runCatching { P2PNative.downloadDirFromRemote(remoteBrowseTicket.trim(), remoteBrowsePath) }.getOrElse { "" }
                                }
                                if (json.isNotBlank()) {
                                    try {
                                        val obj = org.json.JSONObject(json)
                                        if (obj.has("error")) {
                                            dirDownloadResult = "✗ 下载失败: ${obj.getString("error")}"
                                        } else {
                                            val files = obj.getInt("files")
                                            dirDownloadResult = "✓ $label 下载完成 ($files 个文件)"
                                        }
                                    } catch (e: Exception) {
                                        dirDownloadResult = "✗ 解析失败: ${e.message}"
                                    }
                                } else {
                                    dirDownloadResult = "✗ 下载失败"
                                }
                            }
                        }
                    },
                )
                Tab.Settings -> SettingsScreen(
                    outdir = outdir,
                    nickname = nickname,
                    logs = logs,
                    sharedDir = sharedDir,
                    isSharing = isSharing,
                    onPickOutdir = { pickOutdir.launch(null) },
                    onOutdirChange = {
                        outdir = it
                        saveConfig(context, "outdir", it)
                    },
                    onOpenOutdir = {
                        try {
                            val dir = java.io.File(outdir)
                            if (!dir.exists()) dir.mkdirs()
                            // Launch system file manager to browse the directory
                            val uri = androidx.core.content.FileProvider.getUriForFile(context, "${context.packageName}.fileprovider", dir)
                            val intent = Intent(Intent.ACTION_VIEW).apply {
                                setDataAndType(uri, DocumentsContract.Document.MIME_TYPE_DIR)
                                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                            }
                            // Use chooser to ensure file manager opens
                            val chooser = Intent.createChooser(intent, "打开目录").apply {
                                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                            }
                            context.startActivity(chooser)
                        } catch (e: Exception) {
                            logs.add(0, "无法打开目录: ${e.message}")
                        }
                    },
                    onNicknameChange = {
                        nickname = it
                        saveConfig(context, "nickname", it)
                        // Update nickname on the node so direct messages include it
                        if (it.isNotBlank()) {
                            scope.launch {
                                withContext(Dispatchers.IO) { runCatching { P2PNative.setNickname(it) } }
                                // Also re-announce to group
                                withContext(Dispatchers.IO) { runCatching { P2PNative.announceGroup(it) } }
                            }
                        }
                    },
                    onPickSharedDir = { pickSharedDir.launch(null) },
                    onToggleSharing = {
                        if (isSharing) {
                            scope.launch {
                                withContext(Dispatchers.IO) { runCatching { P2PNative.clearSharedDir() } }
                                isSharing = false
                                saveConfig(context, "isSharing", "false")
                                logs.add(0, "共享目录已关闭")
                            }
                        } else if (sharedDir.isNotBlank()) {
                            scope.launch {
                                val ok = withContext(Dispatchers.IO) {
                                    runCatching { P2PNative.setSharedDir(sharedDir) }.getOrElse { false }
                                }
                                if (ok) {
                                    isSharing = true
                                    saveConfig(context, "isSharing", "true")
                                    logs.add(0, "共享目录已启用")
                                } else {
                                    logs.add(0, "启用共享目录失败")
                                }
                            }
                        } else {
                            pickSharedDir.launch(null)
                        }
                    },
                )
            }
        }
    }
}

// ---------- connect tab ----------
@Composable
private fun ConnectScreen(
    outdir: String,
    nodeTicket: String,
    peerTicket: String,
    rttText: String,
    busy: Boolean,
    allFilesGranted: Boolean,
    onPickOutdir: () -> Unit,
    onRequestAllFiles: () -> Unit,
    onOutdirChange: (String) -> Unit,
    onStartNode: () -> Unit,
    onStopNode: () -> Unit,
    onPeerTicketChange: (String) -> Unit,
    onPing: () -> Unit,
    onCopyTicket: () -> Unit,
    onRegenerateTicket: () -> Unit,
) {
    val scroll = rememberScrollState()
    Column(
        modifier = Modifier.fillMaxSize().padding(16.dp).verticalScroll(scroll),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text("TransFileSync", style = MaterialTheme.typography.headlineSmall)
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Box(modifier = Modifier.size(8.dp).clip(CircleShape).background(if (nodeTicket.isNotEmpty() && !nodeTicket.startsWith("ERROR:")) Color(0xFF2A7) else Color(0xFFCCCCCC)))
            Text(
                if (nodeTicket.isNotEmpty() && !nodeTicket.startsWith("ERROR:")) "P2P 在线" else "P2P 库可用: ${P2PNative.isAvailable()}",
                style = MaterialTheme.typography.bodySmall,
            )
        }

        if (!allFilesGranted) {
            Surface(color = Color(0xFFFFF3E0), shape = RoundedCornerShape(8.dp), modifier = Modifier.fillMaxWidth()) {
                Column(modifier = Modifier.padding(8.dp)) {
                    Text("需要「所有文件访问权限」才能使用任意接收目录", style = MaterialTheme.typography.bodySmall, color = Color(0xFFE65100))
                    Button(
                        onClick = onRequestAllFiles,
                        colors = ButtonDefaults.buttonColors(containerColor = Color(0xFFFF9800)),
                        modifier = Modifier.padding(top = 4.dp),
                    ) { Text("去授权") }
                }
            }
        }

        Text("接收目录", style = MaterialTheme.typography.titleMedium)
        Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            OutlinedTextField(
                value = outdir,
                onValueChange = onOutdirChange,
                label = { Text("接收目录") },
                modifier = Modifier.weight(1f),
                textStyle = MaterialTheme.typography.bodySmall,
            )
            Button(onClick = onPickOutdir) { Text("浏览") }
        }

        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(
                onClick = onStartNode,
                enabled = !busy && (nodeTicket.isEmpty() || nodeTicket.startsWith("ERROR:")),
                colors = ButtonDefaults.buttonColors(containerColor = MaterialTheme.colorScheme.primary),
            ) { Text("启动节点") }
            Button(
                onClick = onStopNode,
                enabled = nodeTicket.isNotEmpty() && !nodeTicket.startsWith("ERROR:"),
                colors = ButtonDefaults.buttonColors(containerColor = Color(0xFFDD6B4C)),
            ) { Text("停止节点") }
        }

        if (nodeTicket.isNotEmpty()) {
            Text("本机 Ticket:", style = MaterialTheme.typography.labelLarge)
            if (nodeTicket.startsWith("ERROR:")) {
                Text(nodeTicket, style = MaterialTheme.typography.bodySmall, color = Color.Red)
            } else {
                Text(nodeTicket, style = MaterialTheme.typography.bodySmall, maxLines = 2, overflow = TextOverflow.Ellipsis)
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Button(
                        onClick = onCopyTicket,
                        colors = ButtonDefaults.buttonColors(containerColor = MaterialTheme.colorScheme.secondary),
                    ) { Text("复制 Ticket") }
                    Button(
                        onClick = onRegenerateTicket,
                        colors = ButtonDefaults.buttonColors(containerColor = Color(0xFF888888)),
                    ) { Text("重新生成") }
                }
            }
        }

        Divider()

        Text("对端", style = MaterialTheme.typography.titleMedium)
        OutlinedTextField(
            value = peerTicket,
            onValueChange = onPeerTicketChange,
            label = { Text("对端 Ticket") },
            modifier = Modifier.fillMaxWidth(),
            textStyle = MaterialTheme.typography.bodySmall,
            maxLines = 2,
        )
        Button(onClick = onPing, enabled = peerTicket.isNotBlank()) { Text("测试连接") }
        if (rttText.isNotEmpty()) Text(rttText, style = MaterialTheme.typography.bodySmall)
    }
}

// ---------- friends tab ----------
@Composable
private fun FriendsScreen(
    friends: List<FriendInfo>,
    onAddFriend: (String, String) -> Unit,
    onRemoveFriend: (String) -> Unit,
    onCheckOnline: () -> Unit,
    onOpenChat: (FriendInfo) -> Unit,
) {
    val scroll = rememberScrollState()
    var showAdd by remember { mutableStateOf(false) }
    var addName by remember { mutableStateOf("") }
    var addTicket by remember { mutableStateOf("") }
    var deleteTarget by remember { mutableStateOf<FriendInfo?>(null) }
    Column(
        modifier = Modifier.fillMaxSize().padding(16.dp).verticalScroll(scroll),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
            Text("好友列表", style = MaterialTheme.typography.titleMedium)
            Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                Button(onClick = onCheckOnline, enabled = friends.isNotEmpty(), modifier = Modifier.padding(horizontal = 2.dp)) { Text("检测在线") }
                Button(onClick = { showAdd = !showAdd }, modifier = Modifier.padding(horizontal = 2.dp)) { Text(if (showAdd) "取消" else "+ 添加") }
            }
        }
        if (showAdd) {
            Surface(color = Color(0xFFF5F5F5), shape = RoundedCornerShape(8.dp), modifier = Modifier.fillMaxWidth()) {
                Column(modifier = Modifier.padding(8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    OutlinedTextField(value = addName, onValueChange = { addName = it }, label = { Text("好友昵称（可选）") }, modifier = Modifier.fillMaxWidth(), textStyle = MaterialTheme.typography.bodySmall)
                    OutlinedTextField(value = addTicket, onValueChange = { addTicket = it }, label = { Text("好友 Ticket") }, modifier = Modifier.fillMaxWidth(), textStyle = MaterialTheme.typography.bodySmall, maxLines = 2)
                    Button(
                        onClick = { onAddFriend(addName.trim(), addTicket.trim()); addName = ""; addTicket = ""; showAdd = false },
                        enabled = addTicket.isNotBlank(),
                        colors = ButtonDefaults.buttonColors(containerColor = MaterialTheme.colorScheme.primary),
                    ) { Text("确认添加") }
                }
            }
        }
        if (friends.isEmpty() && !showAdd) {
            Text("暂无好友，点击右上角添加", style = MaterialTheme.typography.bodySmall, color = Color.Gray)
        }
        friends.forEach { f ->
            Card(
                modifier = Modifier.fillMaxWidth().clickable { onOpenChat(f) },
                colors = CardDefaults.cardColors(containerColor = Color(0xFFFAFAFA)),
            ) {
                Row(
                    modifier = Modifier.fillMaxWidth().padding(10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    Box(
                        contentAlignment = Alignment.Center,
                        modifier = Modifier
                            .size(40.dp)
                            .clip(CircleShape)
                            .background(if (f.online) avatarColor(f.name) else Color(0xFFAAAAAA)),
                    ) {
                        Text(f.name.take(1).uppercase(), color = Color.White, style = MaterialTheme.typography.titleMedium)
                    }
                    Column(modifier = Modifier.weight(1f)) {
                        Text(f.name, style = MaterialTheme.typography.bodyMedium)
                        Text(if (f.online) "在线" else "离线", style = MaterialTheme.typography.labelSmall, color = if (f.online) Color(0xFF2A7) else Color.Gray)
                    }
                    Box(modifier = Modifier.size(8.dp).clip(CircleShape).background(if (f.online) Color(0xFF22CC77) else Color(0xFFCCCCCC)).shadow(if (f.online) 4.dp else 0.dp, CircleShape, ambientColor = Color(0xFF22CC77), spotColor = Color(0xFF22CC77)))
                    IconButton(onClick = { deleteTarget = f }) {
                        Icon(Icons.Default.Close, contentDescription = "删除", tint = Color.Red, modifier = Modifier.size(16.dp))
                    }
                }
            }
        }
    }
    deleteTarget?.let { f ->
        AlertDialog(
            onDismissRequest = { deleteTarget = null },
            title = { Text("删除好友") },
            text = { Text("确认删除好友「${f.name}」吗？") },
            confirmButton = {
                TextButton(onClick = { onRemoveFriend(f.ticket); deleteTarget = null }) { Text("删除") }
            },
            dismissButton = {
                TextButton(onClick = { deleteTarget = null }) { Text("取消") }
            },
        )
    }
}

private fun avatarColor(name: String): Color {
    val colors = listOf(Color(0xFFE74C3C), Color(0xFF3498DB), Color(0xFF2ECC71), Color(0xFFF39C12), Color(0xFF9B59B6), Color(0xFF1ABC9C))
    var hash = 0
    for (c in name) hash = c.code + ((hash shl 5) - hash)
    return colors[kotlin.math.abs(hash) % colors.size]
}

// ---------- friend detail ----------
@Composable
private fun FriendDetailScreen(
    friend: FriendInfo,
    onBack: () -> Unit,
    onSaveEdit: (String, String) -> Unit,
    onSendMessage: () -> Unit,
    onSendFile: () -> Unit,
) {
    val scroll = rememberScrollState()
    var editing by remember { mutableStateOf(false) }
    var editName by remember { mutableStateOf(friend.name) }
    var editRemark by remember { mutableStateOf(friend.remark) }
    val context = LocalContext.current

    Column(
        modifier = Modifier.fillMaxSize().padding(16.dp).verticalScroll(scroll),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            IconButton(onClick = onBack) {
                Icon(
                    Icons.Filled.ArrowBack,
                    contentDescription = "返回",
                    tint = Color(0xFF333333),
                )
            }
        }

        // Profile header
        Surface(color = Color(0xFFFAFAFA), shape = RoundedCornerShape(12.dp), modifier = Modifier.fillMaxWidth()) {
            Row(modifier = Modifier.padding(20.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                Box(contentAlignment = Alignment.Center, modifier = Modifier.size(64.dp).clip(CircleShape).background(if (friend.online) avatarColor(friend.name) else Color(0xFFAAAAAA))) {
                    Text(friend.name.take(1).uppercase(), color = Color.White, style = MaterialTheme.typography.headlineSmall)
                }
                Column {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Text(friend.name, style = MaterialTheme.typography.titleLarge)
                        Text(friend.ticket.takeLast(8), style = MaterialTheme.typography.labelSmall, color = Color.Gray)
                    }
                    // Chat nickname from friend's stored chat_nickname
                    val chatNick = friend.chatNickname
                    if (chatNick.isNotEmpty() && chatNick != friend.name) {
                        Text("聊天昵称: $chatNick", style = MaterialTheme.typography.labelSmall, color = Color(0xFF888888))
                    }
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                        Box(modifier = Modifier.size(8.dp).clip(CircleShape).background(if (friend.online) Color(0xFF22CC77) else Color(0xFFCCCCCC)).shadow(if (friend.online) 4.dp else 0.dp, CircleShape, ambientColor = Color(0xFF22CC77), spotColor = Color(0xFF22CC77)))
                        Text(if (friend.online) "在线" else "离线", style = MaterialTheme.typography.bodySmall, color = if (friend.online) Color(0xFF2A7) else Color.Gray)
                    }
                }
            }
        }

        // Info section
        Surface(color = Color(0xFFFAFAFA), shape = RoundedCornerShape(12.dp), modifier = Modifier.fillMaxWidth()) {
            Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                // Name
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text("昵称", style = MaterialTheme.typography.labelMedium, color = Color.Gray, modifier = Modifier.width(50.dp))
                    if (editing) {
                        OutlinedTextField(value = editName, onValueChange = { editName = it }, modifier = Modifier.weight(1f), textStyle = MaterialTheme.typography.bodySmall)
                    } else {
                        Text(friend.name, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
                        Button(onClick = { editing = true; editName = friend.name; editRemark = friend.remark }, colors = ButtonDefaults.buttonColors(containerColor = Color(0xFFEEEEEE))) {
                            Text("修改", color = Color(0xFF333333), style = MaterialTheme.typography.labelSmall)
                        }
                    }
                }
                Divider()
                // Chat nickname
                val chatNickInfo = friend.chatNickname
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text("聊天昵称", style = MaterialTheme.typography.labelMedium, color = Color.Gray, modifier = Modifier.width(50.dp))
                    Text(chatNickInfo.ifEmpty { "未设置" }, style = MaterialTheme.typography.bodyMedium, color = if (chatNickInfo.isEmpty()) Color.Gray else Color.Unspecified, modifier = Modifier.weight(1f))
                }
                Divider()
                // Remark
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text("备注", style = MaterialTheme.typography.labelMedium, color = Color.Gray, modifier = Modifier.width(50.dp))
                    if (editing) {
                        OutlinedTextField(value = editRemark, onValueChange = { editRemark = it }, modifier = Modifier.weight(1f), textStyle = MaterialTheme.typography.bodySmall)
                    } else {
                        Text(if (friend.remark.isBlank()) "未设置" else friend.remark, style = MaterialTheme.typography.bodyMedium, color = if (friend.remark.isBlank()) Color.Gray else Color.Unspecified, modifier = Modifier.weight(1f))
                    }
                }
                Divider()
                // Ticket
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text("Ticket", style = MaterialTheme.typography.labelMedium, color = Color.Gray, modifier = Modifier.width(50.dp))
                    Text(friend.ticket.take(40) + "...", style = MaterialTheme.typography.labelSmall, color = Color.Gray, modifier = Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Button(onClick = {
                        val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as android.content.ClipboardManager
                        cm.setPrimaryClip(android.content.ClipData.newPlainText("ticket", friend.ticket))
                    }, colors = ButtonDefaults.buttonColors(containerColor = Color(0xFFEEEEEE))) {
                        Text("复制", color = Color(0xFF333333), style = MaterialTheme.typography.labelSmall)
                    }
                }
                if (editing) {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.padding(top = 4.dp)) {
                        Button(onClick = { onSaveEdit(editName.trim(), editRemark.trim()); editing = false }, colors = ButtonDefaults.buttonColors(containerColor = MaterialTheme.colorScheme.primary)) { Text("保存") }
                        Button(onClick = { editing = false }, colors = ButtonDefaults.buttonColors(containerColor = Color(0xFFEEEEEE))) { Text("取消", color = Color(0xFF333333)) }
                    }
                }
            }
        }

        // Action buttons
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), modifier = Modifier.fillMaxWidth()) {
            Button(
                onClick = onSendMessage,
                colors = ButtonDefaults.buttonColors(containerColor = Color(0xFF22AA77)),
                contentPadding = androidx.compose.foundation.layout.PaddingValues(horizontal = 8.dp, vertical = 12.dp),
                modifier = Modifier.weight(1f),
            ) {
                Text("💬 发送消息", color = Color.White, maxLines = 1)
            }
            Button(
                onClick = onSendFile,
                colors = ButtonDefaults.buttonColors(containerColor = Color(0xFF396CD8)),
                contentPadding = androidx.compose.foundation.layout.PaddingValues(horizontal = 8.dp, vertical = 12.dp),
                modifier = Modifier.weight(1f),
            ) {
                Text("📁 文件传输", color = Color.White, maxLines = 1)
            }
        }
    }
}

// ---------- transfer tab ----------
@Composable
private fun TransferScreen(
    sendItems: List<SendItem>,
    sendResult: String,
    sending: Boolean,
    pickingFiles: Boolean,
    recvLog: List<RecvItem>,
    recvProgress: Triple<String, Long, Long>?,
    peerTicket: String,
    targetName: String,
    targetTicket: String,
    onPickFiles: () -> Unit,
    onPickDir: () -> Unit,
    onRemoveItem: (Int) -> Unit,
    onSendAll: () -> Unit,
    onOpenRecv: (String) -> Unit,
) {
    val scroll = rememberScrollState()
    val targetDisplay = if (targetName.isNotBlank()) targetName
        else if (targetTicket.isNotBlank()) targetTicket.takeLast(8)
        else "未选择"
    Column(
        modifier = Modifier.fillMaxSize().padding(16.dp).verticalScroll(scroll),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        // Target bar
        Surface(color = Color(0xFFF0F5FF), shape = RoundedCornerShape(8.dp), modifier = Modifier.fillMaxWidth()) {
            Row(modifier = Modifier.padding(10.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("传送给：", style = MaterialTheme.typography.labelMedium, color = Color.Gray)
                Text(targetDisplay, style = MaterialTheme.typography.bodyMedium, color = Color(0xFF396CD8))
            }
        }
        // --- send section ---
        Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
            Text("发送列表", style = MaterialTheme.typography.titleMedium)
            Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                Button(onClick = onPickFiles, enabled = !pickingFiles, modifier = Modifier.padding(horizontal = 2.dp)) { Text("+文件") }
                Button(onClick = onPickDir, enabled = !pickingFiles, modifier = Modifier.padding(horizontal = 2.dp)) { Text("+文件夹") }
            }
        }
        if (pickingFiles) {
            Surface(color = Color(0xFFFFF3E0), shape = RoundedCornerShape(8.dp), modifier = Modifier.fillMaxWidth()) {
                Text("正在处理文件…", style = MaterialTheme.typography.bodySmall, color = Color(0xFFE65100), modifier = Modifier.padding(8.dp))
            }
        }
        if (sendItems.isEmpty() && !pickingFiles) {
            Text("点击上方按钮添加文件或文件夹", style = MaterialTheme.typography.bodySmall, color = Color.Gray)
        }
        sendItems.forEachIndexed { idx, item ->
            Card(
                modifier = Modifier.fillMaxWidth(),
                colors = CardDefaults.cardColors(containerColor = Color(0xFFF5F5F5)),
            ) {
                Row(
                    modifier = Modifier.fillMaxWidth().padding(8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Icon(
                        if (item.isDir) Icons.Default.Folder else Icons.Default.InsertDriveFile,
                        contentDescription = null,
                        tint = if (item.isDir) Color(0xFFFFA000) else Color(0xFF3949AB),
                        modifier = Modifier.padding(4.dp),
                    )
                    Text(item.name, modifier = Modifier.weight(1f), style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(if (item.isDir) "文件夹" else "文件", style = MaterialTheme.typography.labelSmall, color = Color.Gray)
                    IconButton(onClick = { onRemoveItem(idx) }) {
                        Icon(Icons.Default.Close, contentDescription = "移除", tint = Color.Red, modifier = Modifier.padding(4.dp))
                    }
                }
            }
        }
        if (sendResult.isNotEmpty()) Text(sendResult, style = MaterialTheme.typography.bodySmall)
        Button(
            onClick = onSendAll,
            enabled = sendItems.isNotEmpty() && peerTicket.isNotBlank() && !sending,
            colors = ButtonDefaults.buttonColors(containerColor = MaterialTheme.colorScheme.primary),
            modifier = Modifier.fillMaxWidth(),
        ) { Text("发送全部") }

        Divider()

        // --- receive section ---
        Text("接收列表", style = MaterialTheme.typography.titleMedium)
        if (recvProgress != null) {
            val (name, received, total) = recvProgress
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text("$name: $received / $total", style = MaterialTheme.typography.bodySmall)
                LinearProgressIndicator(
                    progress = if (total > 0) received.toFloat() / total else 0f,
                    modifier = Modifier.fillMaxWidth(),
                )
            }
        }
        if (recvLog.isEmpty() && recvProgress == null) {
            Text("暂无接收文件", style = MaterialTheme.typography.bodySmall, color = Color.Gray)
        }
        recvLog.forEach { item ->
            Card(
                modifier = Modifier.fillMaxWidth().clickable { onOpenRecv(item.path) },
                colors = CardDefaults.cardColors(containerColor = Color(0xFFFAFAFA)),
            ) {
                Row(
                    modifier = Modifier.fillMaxWidth().padding(8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Icon(Icons.Default.InsertDriveFile, contentDescription = null, tint = Color(0xFF3949AB))
                    Column(modifier = Modifier.weight(1f)) {
                        Text(item.name, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Text(item.path, style = MaterialTheme.typography.labelSmall, color = Color.Gray, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
        }
    }
}

// ---------- chat tab ----------
@Composable
private fun ChatScreen(
    chatInput: String,
    peerTicket: String,
    nickname: String,
    conversations: List<ConversationInfo>,
    activeConvId: String?,
    friends: List<FriendInfo>,
    groupMembers: MutableList<GossipMemberInfo>,
    ownedGroupIds: Set<String>,
    kickedGroupIds: Set<String>,
    groupPassphrase: String,
    groupJoined: Boolean,
    onActiveConvChange: (String?) -> Unit,
    onGroupPassphraseChange: (String) -> Unit,
    onJoinGroup: () -> Unit,
    onChatInputChange: (String) -> Unit,
    onSend: () -> Unit,
    onStartFriendChat: (FriendInfo) -> Unit,
    onInviteMembers: (List<FriendInfo>) -> Unit,
    onRenameGroup: (String, String) -> Unit,
    onKickMembers: (List<String>) -> Unit,
    onMemberClick: (String) -> Unit,
) {
    val scroll = rememberScrollState()
    val activeConv = conversations.find { it.id == activeConvId }
    var showNewChat by remember { mutableStateOf(false) }
    var showMembers by remember { mutableStateOf(false) }
    var showInviteMember by remember { mutableStateOf(false) }
    var showGroupSettings by remember { mutableStateOf(false) }
    var editingGroupName by remember { mutableStateOf("") }
    val kickSelected = remember { mutableStateListOf<String>() }
    var showKickConfirm by remember { mutableStateOf(false) }
    var selfPeerId by remember { mutableStateOf("") }

    val isGroupOwner = activeConvId != null && activeConvId in ownedGroupIds
    val isKicked = activeConvId != null && activeConvId in kickedGroupIds
    val groupPassphraseDisplay = if (activeConvId?.startsWith("group:") == true) activeConvId.removePrefix("group:") else ""

    // Load self peer ID when entering a group
    LaunchedEffect(activeConvId) {
        if (activeConvId?.startsWith("group:") == true) {
            selfPeerId = withContext(Dispatchers.IO) { runCatching { P2PNative.getSelfPeerId() }.getOrElse { "" } }
        } else {
            selfPeerId = ""
        }
    }

    val sortedGroupMembers = remember(groupMembers, selfPeerId, isGroupOwner) {
        val members = groupMembers.toMutableList()
        members.sortWith(compareBy(
            { !(isGroupOwner && (it.id == "self" || it.id == selfPeerId)) },
            { !(it.id == selfPeerId || it.id == "self") },
            { !it.online },
            { it.name }
        ))
        members
    }

    fun memberRole(m: GossipMemberInfo): String {
        if (isGroupOwner && (m.id == "self" || m.id == selfPeerId)) return "群主"
        if (m.id == selfPeerId || m.id == "self") return "本机"
        return ""
    }

    Column(
        modifier = Modifier.fillMaxSize().padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        if (activeConv == null) {
            // Conversation list view
            Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                Text("聊天对话", style = MaterialTheme.typography.titleMedium)
                Box(
                    modifier = Modifier.size(36.dp).clip(CircleShape).background(Color(0xFFEEEEEE)).clickable { showNewChat = !showNewChat },
                    contentAlignment = Alignment.Center,
                ) {
                    Text("＋", color = Color(0xFF333333), style = MaterialTheme.typography.titleLarge)
                }
            }
            if (showNewChat) {
                Surface(color = Color(0xFFF0F5FF), shape = RoundedCornerShape(8.dp), modifier = Modifier.fillMaxWidth()) {
                    Column(modifier = Modifier.padding(8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        Text("发起聊天", style = MaterialTheme.typography.labelMedium, color = Color(0xFF3949AB))
                        if (friends.isEmpty()) {
                            Text("暂无好友，请先在好友页面添加", style = MaterialTheme.typography.bodySmall, color = Color.Gray)
                        }
                        friends.forEach { f ->
                            Row(
                                modifier = Modifier.fillMaxWidth().clickable { onStartFriendChat(f); showNewChat = false }.padding(4.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                Box(
                                    contentAlignment = Alignment.Center,
                                    modifier = Modifier.size(28.dp).clip(CircleShape).background(if (f.online) avatarColor(f.name) else Color(0xFFAAAAAA)),
                                ) { Text(f.name.take(1).uppercase(), color = Color.White, style = MaterialTheme.typography.labelSmall) }
                                Text(f.name, style = MaterialTheme.typography.bodySmall)
                                Text(if (f.online) "在线" else "离线", style = MaterialTheme.typography.labelSmall, color = if (f.online) Color(0xFF2A7) else Color.Gray, modifier = Modifier.weight(1f))
                            }
                        }
                        Divider()
                        OutlinedTextField(value = groupPassphrase, onValueChange = onGroupPassphraseChange, label = { Text("群聊口令") }, modifier = Modifier.fillMaxWidth(), textStyle = MaterialTheme.typography.bodySmall)
                        Button(onClick = onJoinGroup, enabled = groupPassphrase.isNotBlank(), modifier = Modifier.fillMaxWidth()) { Text("创建群聊") }
                    }
                }
            }
            Column(modifier = Modifier.fillMaxWidth().weight(1f).verticalScroll(scroll), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                if (conversations.isEmpty()) {
                    Text("点击右上角 ＋ 发起新对话", style = MaterialTheme.typography.bodySmall, color = Color.Gray, modifier = Modifier.padding(16.dp))
                }
                conversations.forEach { conv ->
                    Card(modifier = Modifier.fillMaxWidth().clickable { onActiveConvChange(conv.id) }, colors = CardDefaults.cardColors(containerColor = Color(0xFFFAFAFA))) {
                        Row(modifier = Modifier.fillMaxWidth().padding(10.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                            Box(contentAlignment = Alignment.Center, modifier = Modifier.size(36.dp).clip(CircleShape).background(avatarColor(conv.title))) {
                                Text(conv.title.take(1).uppercase(), color = Color.White, style = MaterialTheme.typography.bodyMedium)
                            }
                            Column(modifier = Modifier.weight(1f)) {
                                Text(conv.title, style = MaterialTheme.typography.bodyMedium)
                                Text(conv.msgs.lastOrNull()?.text ?: "暂无消息", style = MaterialTheme.typography.labelSmall, color = Color.Gray, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            }
                            if (conv.isGroup) {
                                Surface(color = Color(0xFF396CD8), shape = RoundedCornerShape(4.dp)) {
                                    Text("群", color = Color.White, style = MaterialTheme.typography.labelSmall, modifier = Modifier.padding(horizontal = 4.dp, vertical = 1.dp))
                                }
                            }
                        }
                    }
                }
            }
        } else {
            // Conversation detail view
            val listState = rememberLazyListState()
            // Auto-scroll to latest when new messages arrive
            LaunchedEffect(activeConv.msgs.size) {
                if (activeConv.msgs.isNotEmpty()) {
                    listState.animateScrollToItem(activeConv.msgs.size - 1)
                }
            }
            // Title bar
            Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                IconButton(onClick = { onActiveConvChange(null) }, modifier = Modifier.size(36.dp)) {
                    Icon(Icons.Filled.ArrowBack, contentDescription = "返回", tint = Color(0xFF333333))
                }
                Text(activeConv.title, style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f))
                if (activeConv.isGroup) {
                    Surface(color = Color(0xFF396CD8), shape = RoundedCornerShape(4.dp)) { Text("群聊", color = Color.White, style = MaterialTheme.typography.labelSmall, modifier = Modifier.padding(horizontal = 6.dp, vertical = 2.dp)) }
                    Box(modifier = Modifier.size(36.dp).clip(CircleShape).background(Color(0xFFEEEEEE)).clickable { showMembers = !showMembers }, contentAlignment = Alignment.Center) {
                        Text("人", color = Color(0xFF333333), style = MaterialTheme.typography.labelSmall)
                    }
                    Box(modifier = Modifier.size(36.dp).clip(CircleShape).background(Color(0xFFEEEEEE)).clickable { showInviteMember = !showInviteMember; showMembers = false; showGroupSettings = false }, contentAlignment = Alignment.Center) {
                        Text("＋", color = Color(0xFF333333), style = MaterialTheme.typography.titleLarge)
                    }
                    if (isGroupOwner) {
                        Box(modifier = Modifier.size(36.dp).clip(CircleShape).background(Color(0xFFEEEEEE)).clickable { showGroupSettings = !showGroupSettings; if (showGroupSettings) { editingGroupName = activeConv.title; showInviteMember = false } }, contentAlignment = Alignment.Center) {
                            Text("⚙", color = Color(0xFF333333), style = MaterialTheme.typography.titleMedium)
                        }
                    }
                }
            }
            // Group settings panel (owner only)
            if (showGroupSettings && activeConv.isGroup && isGroupOwner) {
                Surface(color = Color(0xFFF0F5FF), shape = RoundedCornerShape(8.dp), modifier = Modifier.fillMaxWidth()) {
                    Column(modifier = Modifier.padding(8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        Text("群聊设置", style = MaterialTheme.typography.labelMedium, color = Color(0xFF3949AB))
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            Text("名称", style = MaterialTheme.typography.labelSmall, color = Color.Gray)
                            OutlinedTextField(value = editingGroupName, onValueChange = { editingGroupName = it }, modifier = Modifier.weight(1f), textStyle = MaterialTheme.typography.bodySmall, singleLine = true)
                            Button(onClick = { onRenameGroup(activeConv.id, editingGroupName.trim()); showGroupSettings = false }) { Text("保存") }
                        }
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Text("口令", style = MaterialTheme.typography.labelSmall, color = Color.Gray)
                            Spacer(Modifier.width(8.dp))
                            Text(groupPassphraseDisplay, style = MaterialTheme.typography.bodySmall, color = Color(0xFF396CD8))
                        }
                    }
                }
            }
            // Member panel
            if (showMembers && activeConv.isGroup) {
                Surface(color = Color(0xFFFAFAFA), shape = RoundedCornerShape(8.dp), modifier = Modifier.fillMaxWidth().heightIn(max = 150.dp)) {
                    Column(modifier = Modifier.padding(8.dp).verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        Text("群成员 (${groupMembers.size})", style = MaterialTheme.typography.labelMedium, color = Color(0xFF666666))
                        if (groupMembers.isEmpty()) {
                            Text("暂无成员", style = MaterialTheme.typography.bodySmall, color = Color.Gray)
                        }
                        sortedGroupMembers.forEach { m ->
                            val role = memberRole(m)
                            Row(
                                modifier = Modifier.fillMaxWidth().clickable {
                                    if (m.id != "self" && m.id != selfPeerId) onMemberClick(m.id)
                                }.padding(vertical = 2.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(6.dp),
                            ) {
                                Box(contentAlignment = Alignment.Center, modifier = Modifier.size(24.dp).clip(CircleShape).background(if (m.online) avatarColor(m.name) else Color(0xFFAAAAAA))) {
                                    Text(m.name.take(1).uppercase(), color = Color.White, style = MaterialTheme.typography.labelSmall)
                                }
                                Text(m.name, style = MaterialTheme.typography.bodySmall, modifier = Modifier.weight(1f))
                                if (role.isNotEmpty()) {
                                    Surface(color = if (role == "群主") Color(0xFF396CD8) else Color(0xFF888888), shape = RoundedCornerShape(3.dp)) {
                                        Text(role, color = Color.White, style = MaterialTheme.typography.labelSmall, fontSize = 9.sp, modifier = Modifier.padding(horizontal = 3.dp, vertical = 1.dp))
                                    }
                                }
                                Text(if (m.online) "在线" else "离线", style = MaterialTheme.typography.labelSmall, color = if (m.online) Color(0xFF2A7) else Color.Gray)
                                if (isGroupOwner && m.id != "self" && m.id != selfPeerId) {
                                    Checkbox(checked = kickSelected.contains(m.id), onCheckedChange = { if (it) kickSelected.add(m.id) else kickSelected.remove(m.id) })
                                }
                            }
                        }
                        if (isGroupOwner && kickSelected.isNotEmpty()) {
                            Button(onClick = { showKickConfirm = true }, colors = ButtonDefaults.buttonColors(containerColor = Color(0xFFD63333))) {
                                Text("删除选中成员 (${kickSelected.size})")
                            }
                        }
                    }
                }
            }
            // Invite member panel
            if (showInviteMember && activeConv.isGroup) {
                val invited = remember { mutableStateListOf<String>() }
                Surface(color = Color(0xFFF0F5FF), shape = RoundedCornerShape(8.dp), modifier = Modifier.fillMaxWidth().heightIn(max = 200.dp)) {
                    Column(modifier = Modifier.padding(8.dp).verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        Text("邀请好友加入群聊", style = MaterialTheme.typography.labelMedium, color = Color(0xFF3949AB))
                        if (friends.isEmpty()) {
                            Text("暂无好友", style = MaterialTheme.typography.bodySmall, color = Color.Gray)
                        }
                        friends.forEach { f ->
                            Row(modifier = Modifier.fillMaxWidth().clickable { if (invited.contains(f.ticket)) invited.remove(f.ticket) else invited.add(f.ticket) }.padding(vertical = 2.dp), verticalAlignment = Alignment.CenterVertically) {
                                Text(f.name, style = MaterialTheme.typography.bodySmall, modifier = Modifier.weight(1f))
                                Checkbox(checked = invited.contains(f.ticket), onCheckedChange = { if (it) invited.add(f.ticket) else invited.remove(f.ticket) })
                            }
                        }
                        Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End, verticalAlignment = Alignment.CenterVertically) {
                            TextButton(onClick = { showInviteMember = false }) { Text("取消") }
                            Spacer(Modifier.width(8.dp))
                            Button(onClick = { onInviteMembers(friends.filter { invited.contains(it.ticket) }); showInviteMember = false }, enabled = invited.isNotEmpty()) { Text("邀请") }
                        }
                    }
                }
            }
            // Messages list
            LazyColumn(
                state = listState,
                modifier = Modifier.fillMaxWidth().weight(1f),
                verticalArrangement = Arrangement.spacedBy(6.dp),
                contentPadding = PaddingValues(vertical = 4.dp),
            ) {
                if (activeConv.msgs.isEmpty()) {
                    item { Text("暂无消息", style = MaterialTheme.typography.bodySmall, color = Color.Gray, modifier = Modifier.padding(16.dp)) }
                }
                items(activeConv.msgs) { msg ->
                    if (msg.from == "system") {
                        Box(modifier = Modifier.fillMaxWidth().padding(vertical = 2.dp), contentAlignment = Alignment.Center) {
                            Surface(color = Color(0xFFF0F0F0), shape = RoundedCornerShape(10.dp)) {
                                Text(msg.text, style = MaterialTheme.typography.labelSmall, color = Color.Gray, modifier = Modifier.padding(horizontal = 10.dp, vertical = 2.dp))
                            }
                        }
                    } else {
                        val align = if (msg.mine) Alignment.End else Alignment.Start
                        val bgColor = if (msg.mine) Color(0xFF95EC69) else Color(0xFFF0F5FF)
                        val shape = if (msg.mine) RoundedCornerShape(12.dp, 4.dp, 12.dp, 12.dp) else RoundedCornerShape(4.dp, 12.dp, 12.dp, 12.dp)
                        Column(modifier = Modifier.fillMaxWidth().padding(horizontal = 48.dp), horizontalAlignment = align) {
                            Surface(color = bgColor, shape = shape) {
                                Column(modifier = Modifier.padding(10.dp)) {
                                    if (!msg.mine) {
                                        Text(msg.from, style = MaterialTheme.typography.labelSmall, color = Color.Gray, fontSize = 10.sp)
                                    }
                                    Text(msg.text, style = MaterialTheme.typography.bodySmall)
                                }
                            }
                        }
                    }
                }
            }
            // Kicked banner
            if (isKicked && activeConv.isGroup) {
                Surface(color = Color(0xFFFFF3CD), shape = RoundedCornerShape(6.dp), modifier = Modifier.fillMaxWidth()) {
                    Text("你已被移出该群聊", color = Color(0xFF856404), style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(8.dp).fillMaxWidth(), textAlign = androidx.compose.ui.text.style.TextAlign.Center)
                }
            }
            // Input row
            Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(value = chatInput, onValueChange = onChatInputChange, label = { Text(if (activeConv.isGroup) "群聊消息" else "输入消息") }, modifier = Modifier.weight(1f), textStyle = MaterialTheme.typography.bodySmall, enabled = !isKicked)
                Button(onClick = onSend, enabled = chatInput.isNotBlank() && !isKicked) { Text("发送") }
            }
        }
    }
    // Kick confirmation dialog
    if (showKickConfirm) {
        val kickNames = groupMembers.filter { it.id in kickSelected }.joinToString("、") { it.name }
        AlertDialog(
            onDismissRequest = { showKickConfirm = false },
            title = { Text("移出群聊") },
            text = { Text("确认将 $kickNames 移出群聊吗？") },
            confirmButton = {
                TextButton(onClick = {
                    val idsToRemove = kickSelected.toList()
                    var i = groupMembers.size - 1
                    while (i >= 0) {
                        if (groupMembers[i].id in idsToRemove) {
                            groupMembers.removeAt(i)
                        }
                        i--
                    }
                    onKickMembers(idsToRemove)
                    kickSelected.clear()
                    showKickConfirm = false
                }) { Text("确认", color = Color.Red) }
            },
            dismissButton = {
                TextButton(onClick = { showKickConfirm = false }) { Text("取消") }
            },
        )
    }
}

// ---------- settings tab ----------
@Composable
private fun SettingsScreen(
    outdir: String,
    nickname: String,
    logs: List<String>,
    sharedDir: String,
    isSharing: Boolean,
    onPickOutdir: () -> Unit,
    onOutdirChange: (String) -> Unit,
    onOpenOutdir: () -> Unit,
    onNicknameChange: (String) -> Unit,
    onPickSharedDir: () -> Unit,
    onToggleSharing: () -> Unit,
) {
    val scroll = rememberScrollState()
    Column(
        modifier = Modifier.fillMaxSize().padding(16.dp).verticalScroll(scroll),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text("系统设置", style = MaterialTheme.typography.titleMedium)

        Text("接收目录", style = MaterialTheme.typography.titleSmall)
        Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            OutlinedTextField(
                value = outdir,
                onValueChange = onOutdirChange,
                label = { Text("接收目录") },
                modifier = Modifier.weight(1f),
                textStyle = MaterialTheme.typography.bodySmall,
            )
            Button(onClick = onPickOutdir) { Text("浏览") }
            Button(onClick = onOpenOutdir, enabled = outdir.isNotBlank()) { Text("打开") }
        }

        Text("聊天昵称", style = MaterialTheme.typography.titleSmall)
        OutlinedTextField(
            value = nickname,
            onValueChange = onNicknameChange,
            label = { Text("输入昵称") },
            modifier = Modifier.fillMaxWidth(),
            textStyle = MaterialTheme.typography.bodySmall,
        )

        Divider()

        Text("共享目录", style = MaterialTheme.typography.titleSmall, color = Color(0xFF396CD8))
        Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            OutlinedTextField(
                value = sharedDir,
                onValueChange = {},
                label = { Text("共享目录") },
                modifier = Modifier.weight(1f),
                textStyle = MaterialTheme.typography.bodySmall,
                readOnly = true,
            )
            Button(onClick = onPickSharedDir) { Text("浏览") }
            Button(
                onClick = onToggleSharing,
                colors = ButtonDefaults.buttonColors(
                    containerColor = if (isSharing) Color(0xFFDD6B4C) else Color(0xFF396CD8)
                ),
            ) {
                Text(
                    if (isSharing) "关闭共享"
                    else if (sharedDir.isNotBlank()) "开启共享"
                    else "设置共享目录"
                )
            }
        }
        Text(
            if (isSharing) "共享中" else "未共享",
            style = MaterialTheme.typography.labelSmall,
            color = if (isSharing) Color(0xFF2A7) else Color.Gray,
        )
        Text("开启后，好友可以浏览和下载此目录中的文件", style = MaterialTheme.typography.labelSmall, color = Color.Gray)

        Divider()

        Text("系统日志", style = MaterialTheme.typography.titleSmall)
        Surface(color = Color(0xFF1E1E1E), shape = RoundedCornerShape(8.dp), modifier = Modifier.fillMaxWidth()) {
            Column(
                modifier = Modifier.fillMaxWidth().height(240.dp).verticalScroll(rememberScrollState()).padding(8.dp),
                verticalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                if (logs.isEmpty()) {
                    Text("暂无日志", style = MaterialTheme.typography.bodySmall, color = Color(0xFF666666))
                }
                logs.take(200).forEach { line ->
                    Text(line, style = MaterialTheme.typography.bodySmall, color = Color(0xFF4EC9B0))
                }
            }
        }
    }
}

private fun fmtSize(bytes: Long): String {
    return when {
        bytes < 1024 -> "$bytes B"
        bytes < 1048576 -> "${"%.1f".format(bytes / 1024.0)} KB"
        else -> "${"%.1f".format(bytes / 1048576.0)} MB"
    }
}

// ---------- browse tab ----------
@Composable
private fun BrowseScreen(
    friends: List<FriendInfo>,
    nodeOnline: Boolean,
    remoteBrowseTicket: String,
    onSelectFriend: (String) -> Unit,
    remoteBrowseLoading: Boolean,
    remoteBrowseError: String,
    remoteDirEntries: List<DirEntry>,
    remoteBrowsePath: String,
    remoteBrowseStack: List<String>,
    remoteDownloadResult: String,
    dirDownloadResult: String,
    onListDir: (String) -> Unit,
    onEnterDir: (String) -> Unit,
    onGoBack: () -> Unit,
    onGoRoot: () -> Unit,
    onDownloadFile: (String) -> Unit,
    onDownloadDir: (String) -> Unit,
    onDownloadCurrentDir: () -> Unit,
) {
    val scroll = rememberScrollState()
    Column(
        modifier = Modifier.fillMaxSize().padding(16.dp).verticalScroll(scroll),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text("远程共享浏览", style = MaterialTheme.typography.titleMedium)

        // Friend selector - click a friend to browse their shared directory
        Text(
            if (remoteBrowseTicket.isNotBlank())
                "浏览: ${friends.find { it.ticket == remoteBrowseTicket }?.name ?: "已选好友"}"
            else "选择好友",
            style = MaterialTheme.typography.titleSmall,
        )
        Surface(color = Color(0xFFF0F5FF), shape = RoundedCornerShape(8.dp), modifier = Modifier.fillMaxWidth()) {
            Column(modifier = Modifier.padding(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text("选择好友", style = MaterialTheme.typography.labelSmall, color = Color(0xFF396CD8))
                friends.filter { it.online }.forEach { f ->
                    Row(
                        modifier = Modifier.fillMaxWidth().clickable { onSelectFriend(f.ticket); onGoRoot() }.padding(4.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Box(contentAlignment = Alignment.Center, modifier = Modifier.size(24.dp).clip(CircleShape).background(avatarColor(f.name))) {
                            Text(f.name.take(1).uppercase(), color = Color.White, style = MaterialTheme.typography.labelSmall)
                        }
                        Text(f.name, style = MaterialTheme.typography.bodySmall, modifier = Modifier.weight(1f))
                        if (f.ticket == remoteBrowseTicket) {
                            Text("✓", color = Color(0xFF2A7), style = MaterialTheme.typography.labelSmall)
                        }
                    }
                }
                if (friends.none { it.online }) {
                    Text("暂无在线好友", style = MaterialTheme.typography.bodySmall, color = Color.Gray)
                }
            }
        }

        if (remoteBrowseTicket.isNotBlank()) {
            // Navigation bar
            Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                Button(onClick = onGoBack, enabled = remoteBrowseStack.isNotEmpty()) { Text("← 上级") }
                Button(onClick = onGoRoot) { Text("根目录") }
                Button(onClick = onDownloadCurrentDir) { Text("下载当前目录") }
            }
            Text("/$remoteBrowsePath", style = MaterialTheme.typography.labelSmall, color = Color.Gray)

            // File listing
            when {
                remoteBrowseLoading -> Text("加载中…", style = MaterialTheme.typography.bodySmall, color = Color.Gray)
                remoteBrowseError.isNotBlank() -> Text(remoteBrowseError, style = MaterialTheme.typography.bodySmall, color = Color(0xFFDD6B4C))
                remoteDirEntries.isEmpty() -> Text("该目录为空", style = MaterialTheme.typography.bodySmall, color = Color.Gray)
                else -> {
                    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        remoteDirEntries.forEach { entry ->
                            Surface(color = Color(0xFFFAFAFA), shape = RoundedCornerShape(6.dp), modifier = Modifier.fillMaxWidth()) {
                                Row(
                                    modifier = Modifier.fillMaxWidth().padding(8.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                                ) {
                                    Text(
                                        if (entry.is_dir) "📁" else "📄",
                                        style = MaterialTheme.typography.bodyMedium,
                                    )
                                    Text(entry.name, modifier = Modifier.weight(1f), style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                    Text(
                                        if (entry.is_dir) "文件夹" else fmtSize(entry.size),
                                        style = MaterialTheme.typography.labelSmall,
                                        color = Color.Gray,
                                    )
                                    if (entry.is_dir) {
                                        Button(onClick = { onEnterDir(entry.name) }, contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp)) { Text("打开", style = MaterialTheme.typography.labelSmall) }
                                        Button(onClick = { onDownloadDir(entry.name) }, contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp), colors = ButtonDefaults.buttonColors(containerColor = Color(0xFF396CD8))) { Text("下载", color = Color.White, style = MaterialTheme.typography.labelSmall) }
                                    } else {
                                        Button(onClick = { onDownloadFile(entry.name) }, contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp), colors = ButtonDefaults.buttonColors(containerColor = Color(0xFF396CD8))) { Text("下载", color = Color.White, style = MaterialTheme.typography.labelSmall) }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            if (remoteDownloadResult.isNotBlank()) {
                Text(remoteDownloadResult, style = MaterialTheme.typography.bodySmall)
            }
            if (dirDownloadResult.isNotBlank()) {
                Text(dirDownloadResult, style = MaterialTheme.typography.bodySmall, color = Color(0xFF396CD8))
            }
        } else {
            Surface(color = Color(0xFFF8FAFF), shape = RoundedCornerShape(8.dp), modifier = Modifier.fillMaxWidth()) {
                Column(modifier = Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text("请选择一位在线好友，浏览其共享目录。", style = MaterialTheme.typography.bodySmall, color = Color.Gray)
                    Text("对方需要在设置中启用共享目录功能。", style = MaterialTheme.typography.bodySmall, color = Color.Gray)
                }
            }
        }
    }
}
