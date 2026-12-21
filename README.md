# 鸽子下载 · GeZi for fnOS

> 跑在飞牛 NAS 上的三网盘分享链接下载器 —— 夸克 / UC / 阿里云盘。
> 粘贴分享链接，免转存拿直链，多连接分片下载，断点续传，文件直接落到 NAS。
>
> 这是 [GeZi-downloader](https://github.com/huaotem-bot/GeZi-downloader)（Windows 桌面版）的
> **Rust + React 重写版**，形态从桌面程序改为飞牛 fnOS 微应用（fpk）。

应用标识：`si.diyu.gezi`　网关路径：`/app/si-diyu-gezi`

---

## 📸 界面

| 解析分享 | 文件列表 |
| --- | --- |
| ![解析分享](docs/screenshots/20-real-parse-root.png) | ![文件列表](docs/screenshots/21-real-list.png) |

| 选择文件 | 下载任务 |
| --- | --- |
| ![选择文件](docs/screenshots/22-real-selected.png) | ![下载任务](docs/screenshots/24-real-tasks.png) |

| 下载任务 | 网盘账号 |
| --- | --- |
| ![下载任务](docs/screenshots/12-tasks-populated.png) | ![网盘账号](docs/screenshots/03-accounts-light.png) |

| 设置 | 深色模式 |
| --- | --- |
| ![设置](docs/screenshots/04-settings-light.png) | ![深色模式](docs/screenshots/06-home-dark.png) |

---

## ✨ 功能

- **三种网盘**：夸克 / UC / 阿里云盘（迅雷暂不支持，见「已知限制」）
- **分享解析**：粘贴链接或整段分享文案，自动识别网盘、提取码、子目录
- **免转存直链**：不占自己网盘空间，直接取下载地址
- **多连接分片**：单文件多分片并发，按偏移定位写入，不重排 buffer
- **断点续传**：暂停 / 继续 / 直链过期自动换链后继续；分片完成区间落盘
- **机械盘保护**：顺序写模式（单连接顺序落盘），可切换共写模式给固态盘
- **边下边播**：未下完也能用浏览器 `<video>` 播放已下载部分（HTTP Range）
- **多账号**：同一网盘可存多个账号，凭证 AES-256-GCM 加密落库，不回传浏览器
- **资源保护**：全局连接上限 + 同时下载任务数排队（NAS 上不会被一次勾 60 个文件打爆）
- **磁盘预检**：空间不足时先提示，确认后仍可强制下载
- **任务筛选**：全部 / 进行中 / 已完成 / 失败，可一键清理已完成，显示剩余时间
- **重启恢复**：进程重启后未完成任务回到列表（已暂停），点继续即可接着下
- **失败自动重试**：网络类失败 3 分钟后自动再来一轮，最多 2 轮
- **多账号默认**：每个网盘可指定默认账号，解析与下载都用它
- **自动落盘**：按目标磁盘是否机械盘自动选择共写 / 顺序写（顺序写也是多连接）
- **全局限速**：一个滑块限制所有任务的总带宽
- **二维码 / 拖拽 / 最近链接**：二维码截图识别、链接或图片拖进窗口、最近 5 条链接
- **诊断包**：一键导出环境、设置、账号摘要、任务与日志（脱敏）
- **阿里转存（实验）**：免转存失败时临时转存到自己网盘再取链，结束自动清理（默认关闭）
- **下载历史 / 直链导出**：纯直链、curl、aria2c 三种格式
- **深色模式**：亮色 / 深色 / 跟随系统
- **飞牛集成**：统一网关、微应用入口、多用户隔离、卸载可选保留数据

---

## 🧱 架构

```
浏览器（飞牛桌面微应用，React 19 + Ant Design 6）
        │  /app/si-diyu-gezi/*
┌───────▼─────────────────────────────────────┐
│ 飞牛统一网关（注入 x-trim-userid 等身份头）    │
└───────┬─────────────────────────────────────┘
        │ unix socket: $TRIM_APPDEST/app.sock
┌───────▼─────────────────────────────────────┐
│ gezi-backend（Rust / axum）                  │
│ ├ routes      REST + 静态资源                 │
│ ├ providers   quarkuc / aliyun               │
│ ├ engine      分片调度 · 定位写 · 续传 · 限速   │
│ ├ store       SQLite（账号 / 历史 / 设置）     │
│ └ crypto      AES-256-GCM                    │
└───────┬──────────────────────┬──────────────┘
        │                      │
   网盘 CDN 直链          NAS 磁盘（@appshare/si.diyu.gezi）
```

设计要点：

- **只监听 unix socket**，身份来自网关注入的 `x-trim-*` 头；开发期才监听 `127.0.0.1:8788`
- **按 uid 隔离**：`users/<uid>/{downloads,…}`，家庭多成员互不可见
- **凭证不出后端**：接口只返回昵称 / 头像，Cookie / refresh_token 加密后存库
- **取链与下载共用一套身份头**（UA / Referer / Origin / Sec-Fetch-*），避免「取链是客户端、下载是浏览器」的破绽

---

## 📁 目录结构

```
.
├── backend/            # Rust 后端（axum + tokio + rusqlite）
│   ├── src/
│   │   ├── providers/  # 夸克/UC（同协议）、阿里云盘
│   │   ├── engine.rs   # 下载引擎
│   │   ├── routes.rs   # HTTP 接口
│   │   └── main.rs     # 启动、网关与 socket
│   └── tests/          # 引擎集成测试（本地 mock HTTP）
├── frontend/           # React 19 + Ant Design 6 + Vite
├── fpk/                # 飞牛 FPK 包模板（manifest / cmd / config / wizard）
├── scripts/build-fpk.sh# 双架构交叉编译 + fnpack 打包
├── dist-fpk/           # 打包输出（不入库）
└── legacy/             # 原 Windows 桌面版（C# / WPF，仅作参考与对照）
```

---

## 🚀 本地开发

环境：Rust（edition 2024）、Node 18+。

```bash
# 后端（默认 127.0.0.1:8788）
cd backend && cargo run

# 前端（代理到 8788）
cd frontend && npm install && npm run dev
```

打开 `http://127.0.0.1:5173`。

### 测试

```bash
cd backend
cargo test
```

覆盖：分享链接解析（5 项）、下载引擎集成（7 项：分片并发字节一致、顺序写、
暂停续传、坏链接优雅失败、服务端不支持 Range 时自动降级、重启恢复、失败自动重试）。

---

## 📦 打包 fpk

```bash
# 默认从 /vol1/1000/资源/fnos-signing 读取 *.key / *.crt
bash scripts/build-fpk.sh

# 只打一个架构 / 指定输出目录
TARGETS=x86 FPK_OUT_DIR=./dist-fpk bash scripts/build-fpk.sh

# 本地调试不签名
FNOS_NOSIGN=1 bash scripts/build-fpk.sh
```

产物：

- `si.diyu.gezi-x86-<version>.fpk`
- `si.diyu.gezi-arm-<version>.fpk`

脚本做的事：`npm run build`（带 `FNOS_BASE=/app/si-diyu-gezi/`）→ musl 交叉编译
`x86_64-unknown-linux-musl` / `aarch64-unknown-linux-musl` → 组装 fpk → `fnpack build --key --cert`。

---

## 🔧 使用

1. 安装对应架构的 `.fpk`，从飞牛桌面打开「鸽子下载」
2. 到「网盘账号」导入凭证：
   - **夸克 / UC**：浏览器登录网页版 → F12 → Cookies → 复制 `__puus`（或整行 Cookie）
   - **阿里云盘**：导入 `refresh_token`（程序自动轮换并回写）
3. 回「解析下载」粘贴分享链接 → 选择文件 → 选择目录 → 开始下载
4. 「下载任务」里可暂停 / 继续 / 播放 / 导出直链

数据位置：`/vol*/@appshare/si.diyu.gezi/users/<uid>/`；卸载时可选保留或彻底删除。

---

## 🎨 界面设计

界面按 Apple Human Interface Guidelines 重构：分组列表（`lists-and-tables.md`）、大标题与工具栏
（`toolbars.md`）、窄屏底部标签栏（`tab-bars.md`）、分段控件（`segmented-controls.md`）、
系统字体与语义色（`typography.md` / `color.md`），并保留深色模式与键盘焦点。
设计参考：[dickwu/apple-design-skill](https://github.com/dickwu/apple-design-skill)（副本见 `docs/design/apple-design-skill`）。

## 🔎 与原版差异审计

与原 Windows 桌面版、各网盘官方客户端身份的逐项对照，以及待修/可优化清单见
[docs/AUDIT-vs-legacy.md](docs/AUDIT-vs-legacy.md)。

## ⚠️ 已知限制

- **迅雷云盘不支持**：其 captcha 签名依赖浏览器网页环境，服务端无法可靠复现。
- **阿里云盘**：默认只走免转存直链；设置里可开启「转存（实验）」兜底，该路径已用 mock 验证协议形状，但尚未用真实阿里账号跑过。
- **重启恢复**：服务重启后未完成任务会回到列表并处于暂停状态，点继续会重新取链并按分片续传。
- **无 WebView2 内嵌登录**：服务端形态没有内嵌浏览器，改为手动导入 Cookie / refresh_token（带图文引导）。
- **自定义下载目录**：应用以独立包用户运行，只能写有权限的目录；拿不准就用「应用默认」。

## 📜 许可证

本项目以 **GNU Affero General Public License v3.0** 发布，详见 [LICENSE](LICENSE)。

```
Copyright (C) 2026  Yi Yuan

This program is free software: you can redistribute it and/or modify
it under the terms of the GNU Affero General Public License as published by
the Free Software Foundation, either version 3 of the License, or
(at your option) any later version.

This program is distributed in the hope that it will be useful,
but WITHOUT ANY WARRANTY; without even the implied warranty of
MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
GNU Affero General Public License for more details.
```

这意味着：你可以自由使用、修改、分发本软件，
但**任何分发（含修改版）都必须同样以 AGPL-3.0 开源**，并提供完整源代码。

> ⚠️ AGPL-3.0 比 GPL-3.0 多一条：**如果你把修改版部署成网络服务供他人使用，
> 也必须向这些使用者提供完整源代码**（第 13 条）。

## ⚠️ 免责声明

1. 本项目**仅供学习与技术研究**使用。
2. 本项目通过调用**网盘的非公开接口**实现功能，可能随服务端变更而失效。
3. 请勿将本软件用于**商业用途**，或用于**侵犯他人版权 / 违反服务条款**的行为。
4. 使用者应自行承担因使用本软件产生的一切后果，作者不承担任何责任。
5. 下载的内容版权归原权利人所有，请遵守相关法律法规。
