# JNI native interface
-keep class com.cospace.filetrans.p2p.** { *; }
-keepclassmembers class com.cospace.filetrans.p2p.P2PNative { *; }
-keepclassmembers class com.cospace.filetrans.p2p.P2PNative$* { *; }

# Keep all RecvCallback implementations (anonymous objects in UI layer)
# R8 may rename/strip methods only called via JNI reflection
-keep class * implements com.cospace.filetrans.p2p.RecvCallback { *; }
-keepclassmembers class * {
    public void onChatMessage(...);
    public void onRecvStart(...);
    public void onRecvProgress(...);
    public void onRecvDone(...);
    public void onPeerTicket(...);
    public void onFriendUpdated(...);
    public void onGossipPeer(...);
    public void onGossipMessage(...);
    public void onGossipPeerOnline(...);
    public void onFriendOnline(...);
}

# Kotlin coroutines
-keepnames class kotlinx.coroutines.internal.MainDispatcherFactory {}
-keepnames class kotlinx.coroutines.CoroutineExceptionHandler {}

# Compose
-dontwarn androidx.compose.**
