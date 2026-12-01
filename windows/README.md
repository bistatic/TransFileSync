# 桌面端（Tauri 2 + Vue 3 + TypeScript）

本目录是 TransFileSync 的 Windows 桌面端：`src/` 为 Vue 3 前端，`src-tauri/` 为 Tauri 2 后端（命令与事件桥接 Rust 核心库）。

构建方式与项目整体说明请见根目录 [README](../README.md)。

```bash
npm install
npm run build
npx tauri build --no-bundle
```

产物：`target/release/transfile-windows.exe`
