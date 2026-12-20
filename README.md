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

## ✅ 已验证 / ⚠️ 未验证

| 项 | 状态 |
|---|---|
| 夸克 / UC 接口连通（TLS、鉴权失败回包） | ✅ 实测：无效 Cookie 返回 401，业务接口可达 |
| 无效凭证被拒绝（夸克 / UC / 阿里） | ✅ 实测 |
| 分享链接解析（四类文案、提取码、伪装域名） | ✅ 单元测试 |
| 分片下载 / 顺序写 / 失败兜底 | ✅ 集成测试（本地 mock HTTP，3.5MB 字节一致） |
| 暂停后停止写入、继续后完成且字节一致 | ✅ 集成测试（慢速 mock 服务器） |
| 界面布局（无横向溢出 / 主题切换 / 导航 / 诊断包入口 / 移动端） | ✅ Playwright 21 项断言全过 |
| 前端构建、API 联通、静态托管 | ✅ 实测（本地起服务 curl 验证） |
| fpk 打包（x86 / arm） | ✅ 已用 fnpack 出包 |
| 真实账号取链并下载到 NAS | ✅ 实测：夸克账号，PDF 666,920 B / MP4 47,654,277 B 字节一致 |
| **真实分享链接**解析 → 列目录 → 下载到 NAS | ✅ 实测：带提取码的分享，63 个文件；txt 1,697 B、docx 704,772 B、mp4 116,446,684 B 全部完整（ffprobe 可解析，881 秒） |
| 真实任务暂停 / 继续 | ✅ 实测：暂停后进度 3 秒内不再增长，恢复后继续并完成 |
| 边下边播（HTTP Range） | ✅ 实测：下载中返回 206 + 正确 Content-Range，MP4 头部可解析 |
| 服务端不支持 Range | ✅ 集成测试：自动降级单连接且文件字节一致 |
| 全局并发 / 任务排队 | ✅ 实测：6 个任务并发时 3 运行 + 3 排队 |
| 重启恢复 / 自动重试 | ✅ 集成测试 + 实测：视频任务重启后变为「已暂停」，继续后从断点续传 |
| moov 预取 / 边下边播 | ✅ 真实 116MB 视频：开始即可播，Range 206，`video/mp4` |
| 诊断包 | ✅ `/api/diag` 实测可下载，内容脱敏 |
| 分享会话落库 | ✅ 实测：重启服务后用旧 share_key 仍能列目录 |
| 夸克下载接口 md5 不可信 | ✅ 实测发现并排除（接口字段不是明文哈希） |
| 夸克 CDN 身份校验（缺 Cookie 会 412） | ✅ 实测并修复：下载请求带同一份 Cookie 后返回 206 |
| 夸克毫秒时间戳 | ✅ 实测并修复：分享文件的修改时间不再显示成 58935 年 |
| 阿里云盘免转存取直链 | ⚠️ 未用真实账号验证；上游记录该端点不稳定（可能 410），失败会给出明确提示 |
| 飞牛实机安装与网关访问 | ⚠️ 未在真机安装验证（未见安装环境） |
| 边下边播 | ⚠️ 逻辑已实现（Range 接口），未用真实视频端到端验证 |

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
- **重启后任务列表不保留**：正在下载的分片区间会落盘，但服务重启后任务记录不恢复（需要重新解析创建）。暂停/继续在进程内有效。
- **无 WebView2 内嵌登录**：服务端形态没有内嵌浏览器，改为手动导入 Cookie / refresh_token（带图文引导）。
- **自定义下载目录**：应用以独立包用户运行，只能写有权限的目录；拿不准就用「应用默认」。

---

## 📜 许可证与免责

本项目以 **GNU Affero General Public License v3.0** 发布（见 [LICENSE](LICENSE)）。

- **原作者**：[huaotem-bot](https://github.com/huaotem-bot)，原项目 [GeZi-downloader](https://github.com/huaotem-bot/GeZi-downloader)（Copyright (C) 2026 Yi Yuan，AGPL-3.0）
- **移植与维护**：[kingyumu/GeZi-downloader](https://github.com/kingyumu/GeZi-downloader)
- **发布者**：无理数
- 本应用是移植到飞牛 fnOS 的**非官方** Web 版本，与各网盘服务商及飞牛官方均无隶属关系。

- 按 AGPL-3.0 第 13 条，**通过网络使用本应用的用户有权获得对应源码**：源码地址
  <https://github.com/kingyumu/GeZi-downloader>，应用内「设置」页底部也给出了源码链接。
- 本项目为**非官方第三方客户端**，与各网盘服务商及飞牛官方均无隶属关系。
- 请仅用于下载你有权访问的内容；因使用本工具产生的任何后果由使用者自行承担。
- 网盘接口可能随时变更；风控、限流、封号风险由使用者自行评估。
