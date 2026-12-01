# TransFileSync

**基于 [iroh](https://github.com/n0-computer/iroh) 的跨平台 P2P 文件传输与即时通讯工具。**

手机与电脑之间互传文件，不需要数据线，不需要网盘中转，也不上传到任何第三方服务器——两端直连，文件从你的设备直接传到对方设备。

当前版本：**v1.2.5-beta**（预发布测试版）

---

## 特性

### 传输
- **P2P 直连**：基于 iroh + QUIC，优先打洞直连，失败时自动走中继（relay）兜底
- **点对点文件传输**：支持单文件、多文件批量、整个文件夹（递归）发送
- **进度与速率实时显示**：发送端 / 接收端双向进度，接收完成即落地
- **CRC32 校验**：每个文件传输完成后校验，避免网络异常导致的静默损坏
- **同名不覆盖**：接收端遇到同名文件自动改名，不覆盖已有文件
- **全程加密**：iroh 默认 QUIC + TLS，端到端加密，中转节点无法查看内容

### 通讯
- **点对点聊天**：微信式气泡界面，左右分栏区分己方与对方消息
- **群聊**：基于 iroh-gossip 的话题广播，自动发现同群成员并显示在线状态
- **好友系统**：添加好友、备注名、在线状态检测，持久化到本地 `friends.json`
- **昵称与连接码同步**：握手时互换昵称与连接码，对方重装或更换连接码后可自动更新好友记录

### 共享目录（远程浏览）
- 在设置中开启**共享目录**，好友即可远程浏览你开放出来的目录树
- **在线浏览**：按层级展开，目录优先、再按名称排序
- **单文件下载 / 整目录下载**：带 CRC32 校验与进度显示
- **路径安全**：`resolve_shared_path()` 严格限制在共享根目录内，杜绝 `../` 路径穿越

### 身份与连接
- **连接码（ticket）**：节点身份 + 地址信息，复制粘贴即可建立连接
- **连接码持久化**：SecretKey 落地保存，重启后连接码不变，好友关系不失效
- **一键更换连接码**：重新生成节点身份，用于隐私场景

---

## 平台与系统要求

| 平台 | 要求 | 说明 |
|---|---|---|
| Windows | Windows 10 / 11 x64 | 便携版单文件 EXE，免安装 |
| Android | Android 8.0（API 26）及以上，arm64-v8a | 前台服务保活，支持后台收发 |

> Android 目前仅提供 arm64-v8a 架构；Windows 版为 x64。

## 下载

前往 [Releases](https://github.com/bistatic/TransFileSync/releases) 页面下载：

- `TransFileSync.exe` —— Windows 便携版，双击即可运行
- `TransFileSync.apk` —— Android 安装包

## 快速上手

1. **启动应用**：Windows 双击 `TransFileSync.exe`；Android 安装后打开，进入「连接」页
2. **获取连接码**：页面上显示本机连接码，点击复制
3. **建立连接**：把连接码发给对方（微信、短信等任意方式），对方在「连接」页粘贴并点击连接
4. **互加好友**：连接成功后可在「好友」中保存对方，之后随时查看在线状态
5. **发送文件**：在「传输」页选择文件或文件夹，设定接收目录，点击发送

> 首次连接依赖 iroh 公共中继完成地址交换，之后通常在局域网或公网可直连成功。

## 技术架构

| 层次 | 技术 |
|---|---|
| P2P 网络 | Rust + iroh 1.0（QUIC、NAT 穿透、中继回退） |
| 群聊 | iroh-gossip 0.101（话题广播） |
| 核心库 | `core/`，与界面解耦，桌面端与 Android 共用 |
| Windows 界面 | Tauri 2 + Vue 3 + TypeScript + Vite |
| Android 界面 | Kotlin + Jetpack Compose（Material 3） |
| Android 桥接 | JNI（`android/rust` → `libtransfile_p2p.so`） |

### 应用层协议（ALPN）

| ALPN | 用途 |
|---|---|
| `transfile/echo/1` | 连通性探测 / 延迟测量 |
| `transfile/file/1` | 文件与文件夹传输（256 KB 分块 + CRC32） |
| `transfile/chat/1` | 点对点消息 |
| `transfile/dir/1` | 共享目录列表（JSON 请求 / 响应） |
| `transfile/download/1` | 从共享目录远程下载 |
| `iroh-gossip` | 群聊话题广播 |

### 目录结构

```
TransFileSync/
├── core/                      # Rust 核心库：节点、传输、聊天、好友、共享目录
│   ├── src/
│   │   ├── node.rs            # 主节点：文件/目录发送、单聊、好友、共享目录
│   │   ├── chat.rs            # iroh-gossip 群聊
│   │   └── proto.rs           # 线路协议：帧格式、CRC32、路径安全、ALPN
│   └── tests/p2p.rs
├── windows/                   # 桌面端
│   ├── src/                   # Vue 3 前端（连接/好友/聊天/传输/共享浏览/设置）
│   └── src-tauri/             # Tauri 2 后端（命令、事件、窗口与托盘）
├── android/                   # Android 端
│   ├── app/                   # Kotlin + Compose 应用
│   └── rust/                  # JNI 桥接，编译为 libtransfile_p2p.so
├── iroh-test/                 # iroh 集成示例
├── dist-portable/             # 构建产物输出目录（不纳入版本库）
├── build.bat                  # Windows 一键构建脚本
└── Cargo.toml                 # Workspace 根配置
```

## 从源码构建

### 环境准备

- Rust（rustup）+ Node.js 18+
- Android 构建额外需要：Android SDK、NDK r27、JDK 17
- 国内网络建议配置 rsproxy / TUNA 镜像加速

### Windows

```bash
cd windows
npm install
npm run build            # 构建 Vue 前端
npx tauri build --no-bundle
# 产物：target/release/transfile-windows.exe
```

也可以直接运行根目录的 `build.bat`。

### Android

1. 复制配置模板并填入本机路径：

```bash
copy .cargo\config.toml.example .cargo\config.toml
copy android\local.properties.example android\local.properties
```

2. 交叉编译 Rust 核心（arm64-v8a）：

```bash
cargo build --release --target aarch64-linux-android -p transfile-android
copy target\aarch64-linux-android\release\libtransfile_p2p.dll android\app\src\main\jniLibs\arm64-v8a\libtransfile_p2p.so
```

3. 打包 APK：

```bash
cd android
gradlew.bat :app:assembleDebug
# 产物：app/build/outputs/apk/debug/app-debug.apk
```

> 仓库未提交 `libtransfile_p2p.so`（约 22 MB 的编译产物），请按上述步骤自行编译。Gradle 版本为 8.2，若 wrapper jar 缺失，可用本机 Gradle 或 `gradle wrapper` 重新生成。

## 版本说明：v1.2.5-beta

首个公开测试版本，包含完整的 P2P 传输、单聊 / 群聊、好友系统与共享目录浏览下载能力。
预发布版本可能仍有协议或界面调整，欢迎通过 Issues 反馈。

### 已知限制

- Android 仅支持 arm64-v8a，模拟器与其他 ABI 需自行编译
- 首次连接需双方网络可访问公共中继；极严格的对称 NAT 环境下速度受中继带宽限制
- 群聊成员由话题实时发现，非持久成员表

## 隐私与安全

- 文件内容不经过任何业务服务器，必要时仅由 iroh 中继转发加密封装的数据包
- 不收集用户数据，无统计上报、无广告、无账号体系
- 连接码等同于你的节点地址，请只分享给可信对象；泄露后一键重新生成
- 共享目录开启后好友可浏览并下载其中内容，请勿共享敏感目录

## 许可

[MIT](LICENSE) © CoSpace

---

## English Summary

TransFileSync is a cross-platform peer-to-peer file transfer and instant messaging app built on [iroh](https://github.com/n0-computer/iroh). Windows (Tauri 2 + Vue 3) and Android (Jetpack Compose) share a single Rust core: direct QUIC connections with relay fallback, multi-file and folder transfer with CRC32 verification, one-to-one and gossip-based group chat, a friends list with presence, and a remote shared-directory browser with download support. Builds are published on the [Releases](https://github.com/bistatic/TransFileSync/releases) page.
