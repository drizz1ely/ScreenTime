# ScreenTime 完整设计方案

> 版本：1.1.1  
> 更新日期：2026-12-29  
> 状态：v1.1.1 修复发布（在 v1.1.0 基础上修复安装/卸载数据保护、快捷方式与升级路径，功能口径不变）  
> 代码基线：GitHub 仓库中的 `ScreenTime` 源码（分支 `main`）  
> 目的：把当前实现描述到可以交给另一个工程 Agent，从空目录复刻出行为一致的 Windows 应用。  
> 补充：v1.0.2 的 schema、线程模型、IPC 与验收增补见文末第 20 节；v1.1.0 的日历范围/翻页与 UI 增补见第 21 节；v1.1.1 的安装/卸载修复见第 22 节；UI 视觉与交互基线见仓库根目录 `DESIGN.md`。

---

## 0. 文档使用说明

本文是实现的**唯一设计基线**。根目录的 `README.md` 面向使用者，本文面向开发者和复刻者。

如果实现与本文冲突，以当前代码为准，并同步修改本文。本文包含：

- 产品目标与边界
- 技术栈和工程配置
- 线程、模块、状态与数据流
- Win32 采集算法和精确阈值
- SQLite 表结构
- 仪表盘查询语义
- 建议引擎规则
- Tauri IPC 契约
- 前端布局和交互
- 托盘、单实例、开机自启
- 白屏修复的启动时序
- NSIS 安装、卸载和残留清理
- 构建、验收、复刻清单

---

## 1. 产品定义

### 1.1 产品目标

做一个 Windows 上常驻的「屏幕使用时间」工具：

1. 用真实的本机数据回答：
   - 今天用了多久电脑？
   - 时间花在哪些软件上？
   - 前台用了多久、后台挂了多久？
   - 打开过多少次？
   - 收到了多少通知、来自哪里？
2. 界面接近 iOS「屏幕使用时间」的视觉和信息层级。
3. 常驻托盘，启动后自动采集，关闭窗口不退出。
4. 有标准安装包，可反复安装、升级、卸载，卸载后无明显残留。
5. 不依赖云端，不上传数据，不要求登录。

### 1.2 非目标

当前版本明确不做：

- 跨设备同步、账号体系
- 网站/域名级别的浏览统计
- 键盘输入、窗口内容、网页内容记录
- 家长控制、应用封禁、强制锁屏
- 单窗口维度的统计（同一进程名合并）
- 自动更新器
- 代码签名和商店分发
- macOS / Linux 支持

### 1.3 平台与前提

- Windows 10/11 x64
- WebView2 Runtime
- 当前用户安装，不要求管理员权限
- 系统通知库存在且结构为 Windows WPN 常见结构时，通知统计才生效；不存在时静默跳过
- 系统缩放比例可能为 100%–200%，窗口和截图相关逻辑必须 DPI 感知

### 1.4 成功标准

一个可接受的本版本必须满足：

- 安装后「设置 → 应用」可见 `ScreenTime`
- 默认安装目录为 `%LOCALAPPDATA%\ScreenTime`，可在安装向导改到其他盘
- 桌面只有中文「屏幕使用时间」快捷方式，没有重复英文快捷方式
- 首次启动无长时间白屏，通常 1 秒内出现面板
- 面板显示真实应用、真实时长、真实打开次数、真实通知数
- 今天/本周/本月日历范围切换、历史页翻页和柱子过滤正确
- 关闭窗口后托盘仍采集；托盘菜单可用
- 开机自启能写入/删除 HKCU Run
- 卸载后进程、端口、快捷方式、开始菜单、自启项、数据目录、WebView2 缓存、卸载项、安装目录全部为 0
- 连续两轮安装 → 使用 → 卸载不失败
- 不影响其他常驻程序

---

## 2. 功能需求

### 2.1 采集

- 每 1 秒采样一次前台窗口。
- 前台应用按进程名合并；同一软件多窗口/多进程只算一条。
- 后台应用每 3 秒扫描一次进程列表。
- 键鼠空闲超过 5 分钟停止前台和后台计时。
- 系统休眠/唤醒或采样停顿超过 10 秒时，不补记空档。
- 打开次数按“进入应用”计数，不按窗口句柄变化计数。
- 通知每 3 秒轮询一次系统通知库，按通知 ID 去重。
- CPU/内存每 1 秒采样，保留最近 60 个样本。

### 2.2 面板

- 范围：今天 / 本周（周一至周日）/ 本月（自然月）。
- 时间轴：24 小时 / 7 个日桶 / 28–31 个日桶；整页可翻到历史周期，非当前周期显示「回到今天/本周/本月」。
- 点击时间轴过滤指标、应用和通知来源；再次点击取消；翻页、回到当前或切换范围时清除选中。
- 应用行可展开详情图（周/月按每天补零）。
- 面板可见时：主数据 5 秒刷新，系统状态 2 秒刷新，设置 30 秒刷新。
- 面板隐藏到托盘时停止前端轮询；再次显示时立即刷新一次并恢复轮询。
- 所有前端资源本地化，无 CDN、无外部字体。
- 支持系统深色模式。

### 2.3 托盘与窗口

- 左键托盘：显示并聚焦面板。
- 右键菜单：今日时长、CPU/内存、打开面板、暂停/恢复、开机自启、退出。
- 关闭窗口：隐藏，不退出。
- 再次启动：单实例转发，只唤起已有面板。
- `--autostart`：静默启动，不显示面板。
- `--install-shortcuts`：安装时创建桌面快捷方式后退出。
- `--uninstall-cleanup [--keep-data]`：卸载时清理快捷方式/自启；未带 `--keep-data` 时同时删除数据与缓存，带 `--keep-data` 时保留 `%LOCALAPPDATA%\ScreenTimeData` 与 WebView2 缓存。
- `--panel`：兼容参数；转发到已有实例时唤起面板。

### 2.4 安装与卸载

- NSIS，currentUser，无需管理员。
- 默认目录 `%LOCALAPPDATA%\ScreenTime`，安装向导允许改目录。
- 桌面快捷方式名称固定为中文「屏幕使用时间.lnk」；安装完成页「创建桌面快捷方式」复选框未勾选时不得创建桌面快捷方式，勾选时只创建中文快捷方式，不得残留英文 `ScreenTime.lnk`。
- 静默/被动安装（无完成页）默认创建中文桌面快捷方式，传 `/NS` 时不创建快捷方式；`/UPDATE` 保留已有快捷方式。
- 卸载顺序：停进程（含 WebView2 子进程）→ 清快捷方式/自启 → 勾选「删除应用程序数据」时删数据/缓存 → 删安装目录（含 `LICENSE`）和卸载项；未勾选时保留 `%LOCALAPPDATA%\ScreenTimeData` 与 WebView2 缓存。
- 卸载后重装是全新数据；覆盖安装保留历史数据。从含旧卸载器的版本升级时，安装向导默认选择「请勿卸载」，避免旧卸载器误删历史数据。

---

## 3. 技术栈与工程配置

### 3.1 版本

| 组件 | 版本/约束 |
| --- | --- |
| Rust edition | 2021 |
| rust-version | 1.77 |
| Tauri | 2.x（当前 2.13） |
| tauri-build | 2 |
| tauri-plugin-single-instance | 2 |
| rusqlite | 0.32，`bundled` |
| windows-sys | 0.52 |
| chrono | 0.4 |
| image | 0.25，仅 png |
| base64 | 0.22 |
| serde / serde_json | 1 |
| Node CLI | `@tauri-apps/cli` ^2.13.0 |

### 3.2 Cargo 依赖

```toml
[dependencies]
tauri = { version = "2", features = ["tray-icon"] }
tauri-plugin-single-instance = "2"
serde = { version = "1", features = ["derive"] }
serde_json = "1"
rusqlite = { version = "0.32", features = ["bundled"] }
chrono = "0.4"
image = { version = "0.25", default-features = false, features = ["png"] }
base64 = "0.22"
windows-sys = { version = "0.52", features = [
  "Win32_Foundation",
  "Win32_UI_WindowsAndMessaging",
  "Win32_UI_Shell",
  "Win32_UI_Input_KeyboardAndMouse",
  "Win32_Graphics_Gdi",
  "Win32_Graphics_Dwm",
  "Win32_System_Threading",
  "Win32_System_SystemInformation",
  "Win32_System_Registry",
  "Win32_Security",
  "Win32_System_Diagnostics_ToolHelp",
  "Win32_System_ProcessStatus",
] }
```

### 3.3 release profile

```toml
[profile.release]
opt-level = "s"
lto = true
codegen-units = 1
strip = true
panic = "abort"
```

目标：减小单文件体积；当前发布 exe 约 4.9 MB，NSIS 安装包约 1.82 MB。

### 3.4 tauri.conf.json 关键字段

```json
{
  "productName": "ScreenTime",
  "mainBinaryName": "ScreenTime",
  "version": "1.0.0",
  "identifier": "com.liyi.screentime",
  "build": { "frontendDist": "../ui" },
  "app": {
    "withGlobalTauri": true,
    "windows": [{
      "label": "main",
      "title": "屏幕使用时间",
      "width": 1180,
      "height": 860,
      "minWidth": 960,
      "minHeight": 620,
      "resizable": true,
      "center": true,
      "visible": false,
      "decorations": true,
      "backgroundColor": "#F2F2F7"
    }],
    "security": { "csp": null }
  },
  "bundle": {
    "active": true,
    "targets": ["nsis"],
    "icon": ["icons/32x32.png", "icons/128x128.png", "icons/128x128@2x.png", "icons/icon.ico", "icons/icon.png"],
    "windows": {
      "nsis": {
        "installerHooks": "./installer.nsh",
        "installMode": "currentUser",
        "languages": ["SimpChinese", "English"]
      }
    }
  }
}
```

说明：

- `productName` 使用英文，决定安装包名、默认安装目录和「设置 → 应用」显示名。
- 窗口标题、界面文案、桌面快捷方式保持中文。
- `visible: false` 是白屏修复的前提，不能在 `.setup()` 里立即显示。
- `frontendDist` 指向 `ui/`，因此前端不需要打包器。
- `csp` 保持 `null`：应用只加载本地静态资源，不访问网络，用户数据均经 `escapeHtml`；贸然写死 CSP 容易破坏 Tauri 注入脚本、IPC 和图标 `data:` URL，因此保留默认并在文档中注明原因。

### 3.5 前端约束

- `ui/index.html`、`ui/style.css`、`ui/app.js` 三文件。
- 不使用 React/Vue/Vite，不使用 CDN。
- 通过 `window.__TAURI__.core.invoke` 调用 IPC。
- CSS 使用自定义属性和 `prefers-color-scheme`。
- Canvas 手绘 60 秒曲线和应用详情图。

---

## 4. 总体架构

### 4.1 数据流

```mermaid
flowchart LR
  W[Win32 APIs<br/>窗口/进程/输入/系统时间] --> C[collector.rs<br/>1s 采样]
  C --> S[(Arc<Shared>)]
  C --> DB[(SQLite<br/>ScreenTimeData)]
  N[notifier.rs<br/>2s 首轮, 3s 指纹检查] --> WPN[wpndatabase.db<br/>变化时才复制]
  WPN --> N
  N --> DB
  DB --> D[dash.rs<br/>聚合/时间轴]
  D --> A[advice.rs<br/>建议]
  D --> API[api.rs<br/>Tauri commands]
  API --> UI[ui/app.js<br/>5s/2s 轮询]
  T[main.rs<br/>托盘/窗口/单实例] --> S
  T --> UI
```

### 4.2 线程模型

| 线程 | 入口 | 周期 | 职责 |
| --- | --- | --- | --- |
| 主线程 | Tauri event loop | 事件驱动 | 窗口、托盘、IPC、单实例 |
| 采集线程 | `collector::spawn` | 1 秒 | 前台/后台/空闲/CPU/内存写库 |
| 通知线程 | `notifier::spawn` | 首轮 2 秒，之后 3 秒 | 源库指纹变化时才复制并解析系统通知库 |
| 托盘更新线程 | `spawn_tray_updater` | 5 秒 | 更新托盘今日时长和 CPU/内存 |
| WebView 前端 | `app.js` | 面板可见时主数据 5 秒、系统 2 秒 | 渲染面板；隐藏时停止轮询 |

v1.0.2 起数据库写操作由独立 writer 线程经 `mpsc` 通道串行执行（采集 Batch 每 2 秒或 200 条、通知、设置、规则、分类、保留期清理）；读侧使用只读连接（WAL 并发读），不再共享 `Mutex<Connection>`。采集线程事件驱动（WinEvent + 会话/电源消息 + 1 秒 tick 对账），心跳落 `heartbeat` 表。CPU/内存快照用 `Mutex<SysSnapshot>`，页面状态用原子变量。详见第 20 节。

### 4.3 Shared 状态

```rust
pub struct Shared {
    pub writer: writer::Writer,
    pub rules: RwLock<rules::Rules>,
    pub paused: AtomicBool,
    pub title_capture: AtomicBool,
    pub notif_paused: AtomicBool,
    pub today_secs: AtomicU64,
    pub sys: Mutex<api::SysSnapshot>,
    pub icons: Arc<icons::IconCache>,
    pub started_at: i64,
    pub version: &'static str,
    pub collector_beat: AtomicI64,
    pub ui_ready: AtomicBool,
    pub show_requested: AtomicBool,
    pub window_shown: AtomicBool,
}
```

- `ui_ready`：主页面 `PageLoadEvent::Finished` 后置 true。
- `show_requested`：托盘/二次启动/正常启动的显示请求。
- `window_shown`：是否已经完成首次显示，用于决定是否走“首次显示”路径。
- `today_secs`：采集线程累计的今日前台秒数，托盘在数据库不可用时兜底。
- `collector_beat`：采集线程每个 tick 写入的本地时间戳；`get_settings` 以「15 秒内有心跳」判定采集是否存活。

图标缓存不再单独维护「进程名 → exe 路径」映射；`app_meta` 表是唯一来源，首次图标请求时用 `db::exe_of` 查询。

### 4.4 模块职责

| 文件 | 职责 |
| --- | --- |
| `main.rs` | 入口、CLI、托盘、窗口显示、单实例、启动时序 |
| `win.rs` | Win32 封装：前台窗口、进程名/路径/进程列表、空闲、UWP 子进程、CPU/内存、图标提取、置前 |
| `collector.rs` | 前台/后台/空闲/打开次数采集，累加器与落库 |
| `notifier.rs` | 系统通知库复制、解析、AUMID 映射、标题提取 |
| `db.rs` | SQLite schema、upsert、设置、显示名/分类、有效天数、今日总时长 |
| `dash.rs` | 仪表盘聚合、时间轴、应用列表、指标、通知来源、应用详情 |
| `advice.rs` | 建议引擎 |
| `api.rs` | Tauri commands 和系统快照 |
| `autostart.rs` | HKCU Run 自启读写 |
| `cleanup.rs` | 快捷方式、自启、数据目录、WebView2 缓存清理 |
| `paths.rs` | 数据目录、数据库/图标/日志/临时路径、日志轮转 |
| `icons.rs` | exe 图标提取和 base64 缓存 |
| `ui/*` | 面板渲染和交互 |

---

## 5. 数据存储

### 5.1 路径

```text
%LOCALAPPDATA%\ScreenTimeData\
  screentime.db
  screentime.db-wal
  screentime.db-shm
  icons\
  logs\app.log
  tmp\wpn_copy.db
```

WebView2 数据目录（由 Tauri/WebView2 管理）：

```text
%LOCALAPPDATA%\com.liyi.screentime\
%APPDATA%\com.liyi.screentime\
```

安装目录默认：

```text
%LOCALAPPDATA%\ScreenTime\
```

安装目录和数据目录分离；卸载时始终删除安装目录，数据目录仅在勾选「删除应用程序数据」时删除。

### 5.2 SQLite 初始化

```rust
Connection::open(paths::db_path())?;
conn.busy_timeout(Duration::from_secs(5))?;
pragma journal_mode = WAL;
pragma synchronous = NORMAL;
conn.execute_batch(SCHEMA)?;
```

### 5.3 完整 schema

```sql
CREATE TABLE IF NOT EXISTS usage_minute(
  ts    TEXT NOT NULL,          -- YYYY-MM-DD HH:MM
  day   TEXT NOT NULL,          -- YYYY-MM-DD
  app   TEXT NOT NULL,          -- 小写进程名，如 msedge.exe
  fg    REAL NOT NULL DEFAULT 0,
  bg    REAL NOT NULL DEFAULT 0,
  opens INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY(ts, app)
);
CREATE INDEX IF NOT EXISTS idx_usage_day ON usage_minute(day);

CREATE TABLE IF NOT EXISTS active_minute(
  ts      TEXT PRIMARY KEY,     -- YYYY-MM-DD HH:MM
  seconds REAL NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS notifications(
  id    TEXT PRIMARY KEY,       -- BootId:NotificationId
  ts    TEXT NOT NULL,          -- YYYY-MM-DD HH:MM，本地时间
  aumid TEXT,
  app   TEXT,
  title TEXT,
  kind  TEXT
);
CREATE INDEX IF NOT EXISTS idx_notif_ts ON notifications(ts);

CREATE TABLE IF NOT EXISTS app_meta(
  app        TEXT PRIMARY KEY,
  display    TEXT,
  exe        TEXT,
  category   TEXT,
  first_seen TEXT,
  last_seen  TEXT
);

CREATE TABLE IF NOT EXISTS settings(k TEXT PRIMARY KEY, v TEXT);
CREATE TABLE IF NOT EXISTS state(k TEXT PRIMARY KEY, v TEXT);
CREATE TABLE IF NOT EXISTS heartbeat(id INTEGER PRIMARY KEY CHECK(id=1), ts TEXT, pid INTEGER, epoch INTEGER);
```

说明：

- `settings` 当前用于 `paused`（启动时恢复暂停状态）、`title_capture`、`notif_paused`、`retention_days`；`autostart` 也会写入一条记录，但实际是否自启以 HKCU Run 为准。
- `state` 仍保留未用；`heartbeat` 自 v1.0.2 起由 writer 在启动/flush/退出时写入 `ts/pid/epoch`。
- v1.0.2（schema v2，`PRAGMA user_version=2`）新增 `sessions`、`categories`、`app_rules` 与 `app_meta.merged_into`，并支持保留期清理；完整定义与迁移方式见第 20.1 节。

### 5.4 写入规则

- `usage_minute`：`INSERT ... ON CONFLICT(ts, app) DO UPDATE SET fg=fg+excluded.fg, bg=bg+excluded.bg, opens=opens+excluded.opens`
- `active_minute`：同样累加 `seconds`。
- `app_meta`：首次写入 display/exe/category/first_seen/last_seen；冲突时只更新 `last_seen` 和 `exe`。
- 采集线程每 2 秒提交一次事务；跨天时先 flush 再重置累加器。

### 5.5 显示名和分类

- `db::display_name(app)` 查 `NAME_MAP`；未命中时去掉 `.exe` 并把首字母大写。
- `db::category(app)` 查 `NAME_MAP`；未命中返回「其他」。
- 分类包括：浏览器、工作、工具、系统、社交、娱乐、游戏、其他。
- `is_entertainment` 仅当分类为「娱乐」或「游戏」。

### 5.6 有效天数

```sql
SELECT COUNT(*) FROM (
  SELECT substr(ts,1,10) AS day
  FROM active_minute
  GROUP BY substr(ts,1,10)
  HAVING SUM(seconds) >= 600
);
```

即：某天“在电脑前”累计 ≥ 10 分钟才算有效记录日。建议引擎用这个值判断 3 天门槛。

---

## 6. 采集设计

### 6.1 前台采样

每 1 秒：

1. 取 `GetForegroundWindow()`。
2. `GetWindowThreadProcessId` 得到 pid。
3. 如果 pid 是自身或 0，跳过。
4. `process_exe_name(pid)` 得到小写进程名，如 `msedge.exe`。
5. 如果进程是 `applicationframehost.exe`，尝试 `uwp_child_pid(hwnd)` 找到真正承载内容的子进程，避免所有 UWP 都算成 `ApplicationFrameHost`。
6. 如果进程名在排除列表，跳过。
7. 记录进程名到 `last_fg`，并缓存 exe 路径到 `app_meta`。

进程名缓存 15 秒；缓存超过 400 条时，在第 60 个 tick 清空。

### 6.2 空闲与离开

- `GetLastInputInfo` 取最后一次键鼠输入 tick。
- `GetTickCount64` 取当前 tick；`idle_ms = now32 - lastInput32`（32 位回绕安全）。
- `idle_ms < 300_000` 且未暂停才认为“活跃”。
- 活跃时：
  - `active_minute` 累加当前 `dt`，不管前台是不是桌面/自身面板。
  - 前台应用存在时，`usage_minute.fg` 累加 `dt`。
  - 后台应用扫描后，`usage_minute.bg` 累加 `dt`。
- `dt` 规则：
  - 循环间隔 `elapsed`。
  - 如果 `elapsed > 10s`（休眠/长停顿），按 1 秒计，避免补记空档。
  - 否则 `dt = clamp(elapsed, 0, 3)`。
- 空闲超过 5 分钟期间不写前台/后台/active；恢复后重新开始计时。
- 暂停采集（`paused=true`）效果与离开一致，不写任何使用数据。

### 6.3 后台扫描

每 3 个 tick（约 3 秒）刷新进程名快照：

- `running_exe_names()` 无条件调用，返回小写 exe 名集合（ToolHelp32 快照本身很便宜，保证恢复采集后不会用到过期列表）；
- exe 路径只在活跃时解析，并且只解析「会被统计」的进程：
  - 从 `bg_names` 中筛出 `today_apps` 或后台白名单里的名字，得到 `needed`；
  - 调用 `running_exe_paths_for(&needed)`，只对这些进程执行 `OpenProcess` + `QueryFullProcessImageNameW`；
  - `needed` 为空时直接清空路径缓存，不做快照；
  - 暂停采集或键鼠离开时不会执行任何进程路径解析；
- 仅当当前活跃时统计后台时长；
- 跳过前台应用自身；
- 跳过排除列表；
- 只统计满足以下任一条件的进程：
  - 今天已经在前台/后台出现过（`today_apps`）；
  - 在后台白名单中。

每个匹配进程都按当前 `dt` 累加 `bg`；同一进程名只算一次（HashSet 去重）。若 `bg_paths` 中有该进程的路径，同步写入 `acc.paths`，使从未到过前台的微信/音乐/下载类应用也能拿到真实 exe 图标。当前版本不按进程实例拆分，多实例合并。

#### 排除列表

```text
explorer.exe, dwm.exe, sihost.exe, runtimebroker.exe, searchhost.exe,
searchapp.exe, startmenuexperiencehost.exe, shellexperiencehost.exe,
textinputhost.exe, lockapp.exe, logonui.exe, csrss.exe, winlogon.exe,
services.exe, svchost.exe, taskhostw.exe, ctfmon.exe,
securityhealthsystray.exe, screentime.exe, msedgewebview2.exe,
openconsole.exe
```

#### 后台白名单

```text
wechat.exe, weixin.exe, qq.exe, tim.exe, feishu.exe, lark.exe,
dingtalk.exe, telegram.exe, discord.exe, slack.exe,
cloudmusic.exe, qqmusic.exe, spotify.exe,
thunder.exe, qbittorrent.exe, idman.exe, utorrent.exe, steam.exe
```

白名单用于让聊天、音乐、下载类软件在从未进过前台时也能统计后台。

### 6.4 打开次数

- 只对前台应用计数。
- 当前台应用与 `last_fg` 不同时，`opens += 1`。
- 同一应用持续前台，`opens` 不增加。
- 前台为空（桌面、锁屏、自身面板、排除进程）时把 `last_fg` 置空；之后回到应用会重新计一次“打开”。
- 空闲超过 5 分钟也会导致前台为空，恢复后重新计一次。

### 6.5 自身和系统壳处理

- 自身进程 `ScreenTime.exe` 和 WebView2 子进程不统计。
- 桌面、任务栏、开始菜单、搜索、输入法、锁屏、登录界面等系统壳不统计。
- 自身面板显示时不记录自己的前台时长；但“在电脑前”仍然计时（因为用户确实在用电脑）。

### 6.6 跨天与刷新

- 每 tick 检查 `Local::now()` 日期。
- 日期变化：
  1. flush 当前累加器；
  2. 新建空累加器；
  3. 清进程缓存；
  4. `last_fg=None`；
  5. `today_secs=0`；
  6. 从数据库加载新一天的 `today_apps`。
- 每 2 秒 flush 一次：
  - `usage` 写入 `usage_minute`；
  - `active` 写入 `active_minute`；
  - `paths` 写入 `app_meta`。
- SQLite 事务提交失败只写日志，不阻塞采集循环。

### 6.7 CPU / 内存

#### 整机 CPU

- `GetSystemTimes(idle, kernel, user)`。
- 相邻两次差分：
  - `busy = max(d_kernel - d_idle, 0)`
  - `total = d_kernel + d_user`
  - `cpu = busy / total * 100`，限制 0–100。
- 第一次调用没有前值，返回 `None`。

#### 整机内存

- `GlobalMemoryStatusEx`。
- `used = ullTotalPhys - ullAvailPhys`。
- `total = ullTotalPhys`。

#### 本工具开销

- `GetProcessTimes` 差分 / 经过时间 / 逻辑核心数，得到自身 CPU 百分比。
- `K32GetProcessMemoryInfo` 的 `WorkingSetSize` 作为自身内存。
- 只在间隔 > 0.2 秒时计算，避免除零。

#### 快照

`SysSnapshot` 保留最近 60 个 `(cpu, mem)` 样本：

- `cpu_value` / `mem_value` 取最近 5 个样本平均；
- `available` 在 6 秒内有更新才为 true；
- `system` IPC 返回 `cpu`、`cpu5`、`mem`、`mem5`、`used/total`、`cores`、`self_cpu`、`self_mem`、`cpu_series`、`mem_series`。

---

## 7. 通知采集

### 7.1 源文件和复制策略

源文件：

```text
%LOCALAPPDATA%\Microsoft\Windows\Notifications\wpndatabase.db
```

轮询：

- 启动后等 2 秒；
- 之后每 3 秒检查一次；
- 源文件不存在直接跳过；
- 每次先计算指纹 `(长度, mtime)`，同时包含 `wpndatabase.db` 和它的 `-wal` 文件；
- 指纹与上次相同时，跳过复制、读取和解析，不产生临时文件写入；
- 指纹变化（新通知到达）时才进入下面的复制流程。

Windows 会锁定该数据库，因此：

1. 复制 `wpndatabase.db` 到 `%LOCALAPPDATA%\ScreenTimeData\tmp\wpn_copy.db`；
2. 如果存在 `wpndatabase.db-wal`，一并复制为 `wpn_copy.db-wal`；
3. 用 rusqlite 以只读方式打开副本，`busy_timeout=800ms`；
4. 读取完成后删除副本、WAL、SHM。

不直接写系统通知库，不修改系统通知状态。

### 7.2 表结构探测

先 `PRAGMA table_info(Notification)` 读取列名；如果表不存在或没有列，静默返回。

兼容字段：

- `Notification.Id` / `BootId` / `ArrivalTime` / `Type` / `Payload` / `HandlerId`
- `NotificationHandler.RecordId` / `PrimaryId`

如果某列不存在，使用安全的空值表达式，避免查询失败。

查询：

```sql
SELECT n.Id, n.BootId, n.ArrivalTime, n.Type, n.Payload, h.PrimaryId
FROM Notification n
LEFT JOIN NotificationHandler h ON h.RecordId = n.HandlerId
ORDER BY n.ArrivalTime DESC
LIMIT 1000
```

### 7.3 过滤和去重

- `Type` 存在且非空、且不等于 `toast`（大小写不敏感）时跳过。
- `Id` 为空跳过。
- `ArrivalTime <= 0` 跳过。
- 去重键：`BootId:Id`，写入 `notifications.id` 主键，`INSERT OR IGNORE`。

### 7.4 时间转换

Windows `FILETIME` 是 100ns 单位、从 1601-01-01 开始：

```text
unix_seconds = arrival_time / 10_000_000 - 11_644_473_600
```

用 `Local.timestamp_opt(seconds, 0).single()` 转成本地时间，格式：

```text
YYYY-MM-DD HH:MM
```

### 7.5 AUMID 解析

`PrimaryId` 可能是：

- 带反斜杠的 exe 路径：取最后一段，若以 `.exe` 结尾，返回小写 exe 名；
- 带 `!` 的 UWP AUMID：取 `!` 前的 family，先查 `UWP_FAMILY_TO_EXE` 映射：
  - 命中 → 返回采集端同款小写 exe 名（例如计算器 → `calculatorapp.exe`）；
  - 未命中 → 返回 `uwp:<family 小写>`；
- 其他：整体小写。

映射只保留已核实的项（对应 Windows 11 的 AppxManifest `Executable`），宁可少映射，避免把通知数算到错误的应用：

```text
microsoft.windowscalculator  → calculatorapp.exe
microsoft.windowsnotepad    → notepad.exe
microsoft.paint             → mspaint.exe
microsoft.windowsterminal   → windowsterminal.exe
microsoft.windows.photos    → photos.exe
microsoft.windowscamera     → windowscamera.exe
microsoft.windowsstore      → winstore.app.exe
microsoft.zunemusic         → microsoft.media.player.exe
```

示例：

```text
Microsoft.WindowsCalculator_8wekyb3d8bbwe!App
→ calculatorapp.exe

C:\Program Files\...\msedge.exe
→ msedge.exe
```

### 7.6 通知来源显示名

`notifier::notif_name`：

- 空字符串 → 「系统通知」；
- 以 `.exe` 结尾 → 复用 `db::display_name`（使 UWP 映射后的 exe 名仍显示中文名）；
- 命中 UWP 映射表 → 中文名（计算器、照片、记事本、Edge、Windows Terminal、Windows 安全等）；
- 未知来源：
  - 去掉 `uwp:` 前缀；
  - 取第一个 `_` 之前；
  - 取最后一个 `.` 之后；
  - 按 `-`/`_`/空格分词并首字母大写。
- 代码内置常见映射，包括：
  - `windows.systemtoast` → 系统通知
  - `windows.actioncenter.smartoptout` → Windows 通知助手
  - `windows.actioncenter` → Windows 通知中心
  - `microsoft.edge` → Edge
  - `mstteams` / `microsoftteams` → Teams
  - `microsoft.windowsnotepad` → 记事本
  - `microsoft.windowsterminal` → Windows Terminal

### 7.7 标题提取

`Payload` 是 XML/类 XML 文本。简化解析：

1. 找到第一个 `<text`、`<Text` 或 `<TEXT`；
2. 找到其后的第一个 `>`；
3. 取到 `</text>`、`</Text>` 或下一个 `<`；
4. 反转义 `&amp; &lt; &gt; &quot; &#39; &apos;`；
5. 超过 80 个字符截断并加 `…`。

解析失败不报错，标题为空。

---

## 8. 仪表盘查询

### 8.1 范围与桶

| 前端 range | 含义 | 桶数 | 桶 key |
| --- | --- | --- | --- |
| `today` / `day` | 自然日（当前或 `anchor` 所在日） | 24 | `YYYY-MM-DD HH:00` |
| `week` | 自然周：周一至周日（`anchor` 所在周） | 7 | `YYYY-MM-DD` |
| `month` | 自然月：1 日至月末（`anchor` 所在月） | 28–31 | `YYYY-MM-DD` |

`anchor?: "YYYY-MM-DD"` 与翻页边界（`resolve_page`）：

- `anchor` 缺省 / 非法 → 当前周期；`anchor` 解析为日期后按该范围对齐到周期起始日（`today` 当天、`week` 周一、`month` 1 日）。
- 未来锚点钳制到当前周期；早于最早记录周期的锚点钳制到最早记录周期。
- 最早记录日期 = `usage_minute` 的 `MIN(day)`、`active_minute` 的 `MIN(substr(ts,1,10))`、`notifications` 的 `MIN(substr(ts,1,10))` 三者的最早非空值；若该日期晚于今天或不存在记录（`min_date` 为空）则只允许当前周期。
- 当前周期 `can_next=false`；到达最早记录周期 `can_prev=false`；无记录时左右箭头均禁用。
- `prev_anchor` = 当前页周期起始日的前一天（如有 `can_prev`）；`next_anchor` = 下一页周期起始日（若下一页已是当前周期则 `null`）。
- `is_current` 表示当前页对齐今天所在周期；`period_start` / `period_end` 为当前页首尾日期。

小时桶：

- 仅真实今天所在小时视图：未来小时 `future=true`，当前小时 `current=true`；历史日全部 `future=false`、`current=false`；
- 标签 `00`…`23`；
- 指标、打开次数、通知按小时聚合。

日桶：

- 标签 `MM/DD`；
- 仅真实今天对应的桶 `current=true`；晚于今天的桶 `future=true`（当前周/月页内），历史页无未来桶；
- 历史页与当前页一样按周期首尾逐日生成并补 0（月视图 28–31 个桶，不再固定 30 个滚动日）。

### 8.2 选中时段

`sel` 规则：

- 空或 `all` → 不过滤。
- 小时视图且 key 长度 ≥ 13 且 key 全为 ASCII（防止非 ASCII 字节切片 panic）：
  - `day_from = day_to = key[0..10]`
  - `hour = key[11..13]`
  - 指标、应用、通知来源按该小时过滤。
- 其他视图：
  - `day_from = day_to = sel`
  - 按该天过滤。

重要语义：

- 选中仅对当前显示页有效；前端翻页、回到当前、切换范围时清空 `sel`，后端若收到不属于当前页的 `sel` 则按原规则过滤（前端刷新时会检测 `sel` 不在当前页桶中并清除重取）。
- 选中会过滤下方指标、应用列表、通知来源与建议窗口（建议传入 `day_from..day_to`）。
- **不改变 Hero 的总时长**：Hero 始终是当前显示页（当前或历史周期）的总和。
- Hero 副标题同样使用整页的 `active_text` 和 `total_bg_text`，不与选中时段的指标混用。
- `today_bucket` 仅在当前显示页包含真实今天时存在对应的 `current=true` 桶；历史页为 `null`。
- `today_fg` 是真实今天所有前台时长（经规则映射），独立查询，不受 `sel` 与当前页影响。

### 8.3 总量

- `total` = 当前显示页所有桶的 `total` 之和（小时/日桶的前台）。
- `total_active` = 当前显示页所有桶的 `active` 之和。
- `total_bg` = 当前显示页所有桶的 `bg` 之和，用于 Hero 副标题保持「整页未过滤」口径。
- `total_notif` = 当前显示页所有桶的通知数之和。
- `today_fg` = 单独查询 `usage_minute WHERE day=今天`（按规则映射并过滤 ignore），不随页/`sel` 变化。

### 8.4 应用列表

条件：

```sql
GROUP BY app
HAVING SUM(fg)+SUM(bg) > 0
ORDER BY SUM(fg) DESC, SUM(bg) DESC
LIMIT 60
```

字段：

- `app`：进程名
- `name`：显示名
- `category`：分类
- `fg` / `bg` / `total`（total=fg）
- `fg_text` / `bg_text` / `total_text`
- `opens`
- `notif`：同窗口内该应用通知数
- `background_only`：fg ≤ 0 且 bg > 0
- `pct`：`fg / max_fg * 100`

进度条按最大前台时长归一化，不按总和。

### 8.5 指标行

同一窗口内：

```sql
SELECT SUM(fg), SUM(bg), SUM(opens) FROM usage_minute ...
```

通知数：

```sql
SELECT COUNT(*) FROM notifications WHERE substr(ts,1,10) BETWEEN day_from AND day_to
```

小时过滤时额外加：

```sql
AND substr(ts,12,2) = hour
```

`active` 从 `active_minute` 按天（和小时）求和。

### 8.6 通知来源

- 按 `notifications.app` 分组计数；
- 排序取前 8；
- 每个来源取最新 2 条非空标题；
- 返回 `app`、`name`、`count`、`titles`。

### 8.7 应用详情

`app_detail(app, range, anchor?)`（与 `dashboard` 共用 `resolve_page`，使用相同周期/边界/钳制）：

- `week` / `month`：
  - 取该页自然周（周一至周日 7 天）或自然月（整月 28–31 天），按 `day` 分组；
  - 返回 `mode="day"`，points 按页内每天补零，字段 `{key: YYYY-MM-DD, label, value: fg}`；
  - `week` 的 `label` 为 `周一`…`周日`；`month` 仅在 1 日及 5 的倍数日给数字标签，其余为空字符串。
- `today`：
  - 该页对应自然日 24 个小时，按小时分组；
  - 返回 `mode="hour"`，points 为 `{key: "YYYY-MM-DD HH:00", label, value: fg}`，仅 0/3/6/…/21 时给数字标签；
  - 没有数据的小时补 0。

前端 Canvas 只画前台 `value`，高度 96px（CSS 与绘制同步）。

---

## 9. 建议引擎

### 9.1 门槛

`valid_days = db::valid_days()`（见 5.6）。

- `< 3`：
  - `locked=true`
  - `items=[]`
  - 文案：`再用 N 天才能给建议（已记录 x / 3 天）`
  - 绝不生成虚构建议。

### 9.2 基线

- 统计窗口：`day_from..day_to`。
- 基线窗口：`day_from` 前 7 天。
- `base_app[app]` = 基线窗口内该应用 `SUM(fg)`。
- `base_days` = 基线窗口内 `active_minute` 有正记录的不同日期数。
- `base_div = max(base_days, 1)`。
- 应用基线均值 = `base_app[app] / base_div`。

### 9.3 规则与顺序

生成后最多保留 4 条，按顺序取前 4 条。

1. **单应用用量偏高**
   - 条件：`total >= 1200s` 且 `base >= 300s` 且 `total >= base*2`
   - 取第一个命中的应用
   - 级别 `warn`
   - 文案含总量、基线、倍数

2. **夜间使用偏多**
   - 22:00 后总前台 `>= 3600s`，或娱乐类 22:00 后 `>= 2700s`
   - 级别 `warn`
   - 文案含总夜间时长、娱乐类时长

3. **通知压力**
   - 窗口内通知总数 `>= 25`
   - 若最高来源占比 `>= 40%`：提示只静音该来源
   - 否则提示整体收敛通知权限
   - 级别 `info`

4. **后台大户**
   - 条件：`SUM(bg) >= 7200s` 且 `SUM(fg) < 600s`
   - 取第一个命中的应用
   - 级别 `info`
   - 建议退出不用的后台程序

5. **总时长相对基线变化**
   - 基线总日均 `base_total >= 1800s`
   - 当前窗口总时长 / 基线总日均 `>= 1.25` 或 `<= 0.75`
   - 级别 `info`

6. **单应用超过 4 小时**
   - 任一应用 `total >= 14400s`
   - 级别 `warn`
   - 建议每小时起身活动

7. **整体平稳**
   - 以上都不命中时生成一条 `good`
   - 窗口总时长为 0 时文案为「这段区间还没有记录到使用数据。」

返回：

```json
{
  "days": 3,
  "locked": false,
  "items": [{"level": "warn|info|good", "title": "...", "text": "..."}],
  "message": "基于近 3 天真实记录",
  "today": "2026-12-07"
}
```

---

## 10. Tauri IPC 契约

所有命令通过 `invoke` 调用，返回 JSON（Rust 侧 `serde_json::Value`）。

| command | 参数 | 返回/作用 |
| --- | --- | --- |
| `dashboard` | `range: String`, `sel?: String`, `anchor?: String`, `tz_offset?: i32` | 仪表盘完整 JSON + `paused` + `today_secs`；`anchor` 为 `YYYY-MM-DD`，`tz_offset` 当前忽略 |
| `system` | 无 | CPU/内存快照 |
| `icon` | `app: String` | data URL（`data:image/png;base64,...`）或空字符串；异步 command，图标提取在 `spawn_blocking` 中执行 |
| `get_settings` | 无 | `version`, `paused`, `autostart`, `days`, `data_dir`, `started_at`, `collector_alive`（15 秒内有心跳） |
| `set_paused` | `paused: bool` | 更新内存/设置表，返回 `{paused}` |
| `set_autostart` | `enabled: bool` | 写/删 HKCU Run，返回 `{autostart}` |
| `open_data_dir` | 无 | `explorer %LOCALAPPDATA%\ScreenTimeData` |
| `quit_app` | 无 | `app.exit(0)` |
| `app_detail` | `app: String`, `range: String`, `anchor?: String` | 应用详情 points（与 dashboard 同页窗口） |

### dashboard 返回字段

```json
{
  "range": "today|week|month",
  "is_hour": true,
  "sel": "2026-12-07 21:00",
  "start": "2026-12-07",
  "today": "2026-12-07",
  "now": "23:45",
  "anchor": "2026-12-07",
  "period_start": "2026-12-07",
  "period_end": "2026-12-07",
  "is_current": true,
  "can_prev": false,
  "can_next": false,
  "prev_anchor": null,
  "next_anchor": null,
  "min_date": null,
  "total": 0,
  "total_active": 0,
  "total_bg": 0,
  "total_notif": 0,
  "total_text": "0 分钟",
  "active_text": "0 分钟",
  "total_bg_text": "0 分钟",
  "buckets": [],
  "today_bucket": {},
  "today_fg": 0,
  "today_fg_text": "0 分钟",
  "apps": [],
  "metrics": {},
  "notif_sources": [],
  "advice": {},
  "updated_at": 0,
  "paused": false,
  "today_secs": 0
}
```

`buckets[]`：

```json
{
  "key": "2026-12-07 21:00",
  "label": "21",
  "total": 0,
  "fg": 0,
  "bg": 0,
  "opens": 0,
  "active": 0,
  "notif": 0,
  "future": false,
  "current": true,
  "text": "0 分钟"
}
```

`system`：

```json
{
  "available": true,
  "cpu": 23.4,
  "cpu5": 21.8,
  "mem": 61.2,
  "mem5": 60.7,
  "mem_used": 0,
  "mem_total": 0,
  "cores": 16,
  "self_cpu": 0.2,
  "self_mem": 0,
  "cpu_series": [],
  "mem_series": [],
  "updated_at": 0
}
```

---

## 11. 前端设计

### 11.1 文件和约束

- `ui/index.html`：结构
- `ui/style.css`：样式
- `ui/app.js`：状态、IPC、渲染、Canvas
- 无框架、无构建、无 CDN
- 通过 `withGlobalTauri` 暴露的 `window.__TAURI__.core.invoke`

### 11.2 页面结构

```text
.app
  header.topbar
    .brand（图标 + 标题 + statusLine）
    .top-actions（设置；退出仅保留在托盘菜单；暂停采集、开机自启、数据目录移入设置视图）
  section.hero
    .hero-main（rangeLabel / heroValue / heroSub）
    .seg#rangeSeg（今天 / 本周 / 本月）
  section.card.timeline
    .timeline-head（#periodCaption / #returnBtn / #timelineHint）
    .timeline-chart#timelineChart（#prevBtn / #bars / #yAxis / #xAxis / #nextBtn）
  section.metrics（4 个指标）
  .columns
    .col-main
      section.card.apps
        #appList
    .col-side
      section.card（系统状态：双环 + spark canvas）
      section.card（通知来源）
      section.card（建议）
  #barTooltip（时间轴悬停提示浮层，fixed 定位）
  .toast
```

主要 DOM id：

`statusLine`、`settingsBtn`、`rangeSeg`、`rangeLabel`、`heroValue`、`heroSub`、`periodCaption`、`returnBtn`、`timelineHint`、`prevBtn`、`nextBtn`、`timelineChart`、`yAxis`、`xAxis`、`bars`、`barTooltip`、`metrics`、`appsHint`、`appList`、`cpuArc`、`memArc`、`cpuNum`、`memNum`、`spark`、`notifSources`、`advice`、`toast`（设置视图另有 `pauseSwitch`、`autostartSwitch`、`dataDirPath` 等）。

### 11.3 状态

```js
const state = {
  range: "today",
  anchor: null,      // null 表示当前周期；否则为 YYYY-MM-DD
  sel: null,
  data: null,
  lastPageKey: null, // range|anchor|is_current 变化时清空 detail
  sys: null,
  expanded: null,
  detail: null,
  icons: new Map(),
  iconTries: new Map(),
  settings: null,
};
```

### 11.4 刷新

- `refresh()`：`invoke("dashboard", { range, sel, anchor })` → 渲染主面板 → 按需加载图标 → 如果已展开应用则刷新详情；若返回的 `sel` 不属于当前页非未来桶，则清空 `sel` 重新请求一次；`state.anchor` 对当前页归一为 `null`，非当前页取返回的 `anchor`。
- 翻页（`prevBtn` / `nextBtn`）、`returnBtn`、切换范围（`setRange`）都会清空 `sel` 并隐藏 tooltip；切换范围同时回到该范围当前周期（`anchor=null`）。
- `renderApps` 重建列表前后保存并恢复页面滚动位置（`window.scrollY` 和 `list.scrollTop`）。
- 图标加载完成后只就地更新 `.app-ico` 单元格，不重新构建整个列表。
- `refreshSystem()`：`invoke("system")` → 更新双环和 spark。
- `loadSettings()`：`invoke("get_settings")` → 更新暂停/自启按钮。
- 启动时如果 `document.hidden=false`，立即执行 `loadSettings()`、`refresh()`、`refreshSystem()` 并启动定时器；隐藏启动（`--autostart`）则等待 `visibilitychange`。
- 定时器（仅在面板可见时运行）：
  - 主数据 5000ms
  - 系统 2000ms
  - 设置 30000ms
- 窗口隐藏（关闭到托盘）时：
  - Rust 隐藏原生窗口，并调用 `Webview::hide()` 把 WebView2 控制器设为不可见；
  - `document.hidden` 变为 true，触发 `visibilitychange`，前端停止三个定时器；
  - `refresh()` / `refreshSystem()` 在 `document.hidden` 时也会直接返回；
  - Rust 采集线程继续写库。
- 窗口再次显示时：
  - Rust 调用 `Webview::show()`，`document.hidden` 变为 false；
  - `visibilitychange` 立即执行一次 `loadSettings()` + `refresh()` + `refreshSystem()`，然后重启定时器。

### 11.5 时间轴

- 布局：`.timeline-chart` 四列网格 `翻页条 | 柱区 | Y 轴 | 翻页条`（桌面 `22px minmax(0,1fr) 46px 22px`，窄屏 `20px minmax(0,1fr) 42px 20px`），柱区与箭头高 148px；Y 轴在柱区右侧，X 轴与柱区同列对齐；无图例。
- 翻页箭头：垂直占满的窄条（非圆形），左右各向外移 10px；默认透明，悬停显示 `--surface-2` 直角底色；不可翻页时不显示底色、`cursor: default`。
- 「回到今天/本周/本月」：非当前周期显示；当前周期用 `visibility: hidden` 占位避免高度跳动。
- 固定 Y 轴：今天 `60 分钟 / 30 分钟 / 0`（上限 3600s）；本周/本月 `24 小时 / 16 小时 / 8 小时 / 0`（上限 86400s）。杯高水位 `min(1, total / max)`。
- 水杯柱：每个柱子有空杯轨道（`--surface-2`）；有用量时绘制水面（靛蓝渐变）；悬停略亮；未来桶不绘制水面且不可点选；零桶仅空杯。
- 当前桶（仅真实今天/当前小时）：无外框/阴影，只把杯底底色加深为 `color-mix(in srgb, var(--surface-2) 84%, var(--text-3))`。
- 选中：水面切换为琥珀渐变；右上角提示仅显示「已选 …」（今天为 `HH:MM`，周/月为 `M月D日`），不再提示「再点取消」。
- 工具提示：`.bar-tooltip` 固定定位浮层，显示完整日期、星期、时段（今天）、前台用量、打开次数、通知数；未来桶显示「尚未发生」；悬停/聚焦柱可触发。
- 点击非未来柱：`state.sel = state.sel === b.key ? null : b.key`，然后 `refresh()`。
- 悬停/选中键：小时视图 X 轴每 3 小时一段（0/3/…/21）；周视图显示「周一…周日」；月视图仅在 1 日和 5 的倍数日显示日号；空字符串占位保持列对齐。

### 11.6 应用列表和详情

- 每行：
  - 带 `data-app` 属性，供图标就地更新；
  - 真实 exe 图标（data URL）或首字母色块；
  - 显示名 + 分类标签；
  - 「后台」标签直接使用后端 `background_only`，不在前端重复判定阈值；
  - 前台/后台/打开/通知；
  - 相对进度条（前台最大值为基准）。
- 点击行：
  - `expanded` 切换；
  - 展开 `canvas`（96px 高），调用 `app_detail({ app, range, anchor })`；跨页/范围切换时 `detail` 清空重取，旧请求过期丢弃；
  - 详情标题：今天「当日分时」、本周「当周每日」、本月「当月每日」；
  - 再点收起。
- 图标异步加载，失败最多重试 4 次；后端图标缓存上限约 300。
- 后端对「有 exe 路径但提取失败」做 30 秒负缓存，避免每次刷新重复 `PrivateExtractIconsW`。

### 11.7 系统状态

- `cpuArc` / `memArc`：SVG `stroke-dasharray` 画环。
- `cpuNum` / `memNum`：整数百分比。
- `spark`：Canvas 画最近 60 个样本，CPU 紫色，内存蓝色。
- `sysLeft` / `sysRight`：已用/总量和本工具开销。
- `available=false` 时显示「采集未运行」。

### 11.8 通知来源和建议

- 通知来源按 count 排序，显示名称、条数、最新标题。
- 建议卡：
  - `locked`：显示「再用 N 天才能给建议」
  - 否则按 `level` 上色显示标题和正文
  - 底部显示「基于近 N 天真实记录」

### 11.9 视觉规范

- 主背景 `#F2F2F7`，卡片 `#FFFFFF`，主色 `#5856D6`。
- 深色模式：
  - 背景 `#0F0F12`，卡片 `#1C1C22`，文字 `#F2F2F7`。
- 字体：`-apple-system, "SF Pro Text", "Segoe UI Variable Text", "Segoe UI", "Microsoft YaHei UI", sans-serif`。
- 圆角 22px，柔和阴影，最大宽度 1120px。
- 无外部字体/CDN。

---

## 12. 托盘、窗口、单实例、自启

### 12.1 托盘菜单

| 项 | 行为 |
| --- | --- |
| 今日 `x 小时 y 分` | 信息行，5 秒更新 |
| `CPU x% · 内存 y%` | 信息行，5 秒更新 |
| 打开面板 | `show_panel()` |
| 暂停采集 / 恢复采集 | 切换 `paused` 并写 settings |
| 开机自启：开 / 关 | 写/删 HKCU Run |
| 退出 | `app.exit(0)` |

- 左键单击托盘：显示并聚焦面板。
- 关闭窗口：`prevent_close()` + `hide()`，同时调用 `Webview::hide()`；WebView2 的 `visibilitychange` 会让前端停止轮询。
- 托盘图标使用 32px PNG 内嵌。

### 12.2 单实例和 CLI

- `tauri-plugin-single-instance` 保证只运行一个实例。
- 第二次启动：
  - 带 `--uninstall-cleanup` → 执行卸载清理并退出（带 `--keep-data` 时保留数据）。
  - 带 `--autostart` → 忽略（避免开机时重复弹面板）。
  - 其他参数（包括 `--panel`）→ `show_panel()`。
- CLI 分支在 Tauri 启动前：
  - `--install-shortcuts`：创建桌面快捷方式，退出。
  - `--uninstall-cleanup [--keep-data]`：清理快捷方式/自启；后者额外删除数据与缓存，`--keep-data` 仅清理快捷方式/自启，退出。
- `--autostart`：Tauri 正常启动，但 `show_requested=false`，保持隐藏。
- `--panel`：无特殊分支，作为普通启动参数处理；如果已有实例则转发唤起。

### 12.3 白屏修复（关键）

**问题**：窗口配置 `visible:false`，但 `.setup()` 里立刻 `show_panel()`。此时 WebView2 页面尚未加载/绘制，Windows 先显示白色空白客户区；某些时序下 WebView2 会一直不完成首帧，表现为长时间白屏。

**错误做法**：

- 在 `.setup()` 里直接 `show()`。
- 在 `PageLoadEvent` 回调里同步 `ShowWindow`。
- 在首次显示时做最小化/还原强制置前。

**正确时序**：

1. 窗口保持隐藏。
2. 正常启动时 `show_requested=true`；`--autostart` 时 false。
3. 监听主 WebView 的 `PageLoadEvent::Finished`。
4. 设置 `ui_ready=true`。
5. 如果 `show_requested` 为 true：
   - 设置 `window_shown=true`；
   - 启动一个线程，sleep 60ms；
   - 通过 `app.run_on_main_thread` 回到主线程；
   - 调用 `show_panel_now(w, initial=true)`。
6. 首次显示使用 `force_foreground_initial`：`ShowWindow(SW_RESTORE)` + `BringWindowToTop` + `SetForegroundWindow` + `SetFocus`，不做最小化/还原。
   - **不要合成 Alt 键**。`keybd_event(VK_MENU)` 会在部分系统上让 WebView2 的输入/IPC 一直挂起，表现为主线程定时器不执行、滚轮必须点击后才工作。
7. 先调用 `Webview::show()` 把 WebView2 控制器设为可见，再调用 `Webview::set_focus()`，把键盘焦点从顶层窗口转移到 WebView2 文档。只调用 `WebviewWindow::set_focus()` 只聚焦原生窗口，滚轮和键盘会被顶层窗口吞掉。
8. `Webview::show()` 会把 `document.hidden` 从 true 变为 false，前端 `visibilitychange` 立即刷新并恢复轮询；不需要额外的自定义事件。
9. 托盘/二次启动调用 `show_panel()`：
   - 如果 `ui_ready=false`，只置 `show_requested=true`，不显示；
   - 如果已 ready，才显示；
   - 后续显示可使用 `force_foreground` 的最小化/还原兜底，然后同样执行 `Webview::show()` 和 `Webview::set_focus()`。

**为什么延迟 60ms + run_on_main_thread**：

- 不能在 WebView2 的 page-load 回调里同步调用 `ShowWindow`，会重入控制器，可能永久白屏。
- 60ms 让回调先返回，事件循环处理显示消息。
- 首次显示不做 minimize/restore，避免首帧被破坏。

### 12.4 开机自启

注册表：

```text
HKCU\Software\Microsoft\Windows\CurrentVersion\Run
  ScreenTime = "<exe path>" --autostart
```

- `enable()`：
  - 取当前 exe 路径；
  - 写入带引号的路径 + `--autostart`；
  - 删除 `StartupApproved\Run` 下同名值，清除任务管理器“已禁用”标记。
- `disable()`：删除 Run 值和 StartupApproved 值。
- `is_enabled()`：读取 Run 值，检查是否包含 `screentime.exe`（大小写不敏感）。

---

## 13. 安装与卸载

### 13.1 NSIS 配置

- `installMode: currentUser`
- 默认安装目录：`%LOCALAPPDATA%\ScreenTime`
- 安装向导包含「选择安装位置」页，可改到其他盘
- 支持静默安装 `/S`，可用 `/D=<path>` 指定目录
- 安装包名：`ScreenTime_<version>_x64-setup.exe`
- 「设置 → 应用」显示 `ScreenTime`
- 开始菜单显示 `ScreenTime`
- 桌面快捷方式中文「屏幕使用时间」；安装完成页可取消创建

### 13.2 快捷方式策略

- Tauri 生成安装完成页的「创建桌面快捷方式」复选框，默认勾选；原回调 `CreateOrUpdateDesktopShortcut` 创建的是英文 `$DESKTOP\ScreenTime.lnk`，本项目通过 `NSIS_HOOK_PREFINISHPAGE` 重新定义 `MUI_FINISHPAGE_SHOWREADME_FUNCTION` 为 `ScreenTimeInstallDesktopShortcut`：
  - 复选框未勾选：不执行回调，不创建桌面快捷方式；安装段会先清掉旧版本遗留的三个桌面快捷方式名，因此升级时取消勾选也不会残留旧快捷方式；
  - 复选框勾选：执行 `ScreenTime.exe --install-shortcuts` 创建中文快捷方式，并删除英文 `ScreenTime.lnk`；
  - 传 `/NS` 或 `/UPDATE` 时回调直接返回，不创建/覆盖快捷方式。
- `NSIS_HOOK_POSTINSTALL` 不再无条件创建桌面快捷方式。交互式安装先清理旧快捷方式，留给完成页复选框决定是否创建。静默/被动安装跳过完成页，Tauri 会在安装段创建英文快捷方式；hook 仅在 `$PassiveMode = 1` 或 `${Silent}` 且非 `/NS`、非 `/UPDATE` 时调用 `--install-shortcuts` 替换为中文快捷方式，并再次删除英文名兜底。
- `ScreenTime.exe --install-shortcuts` 内部：
  - 用 WScript.Shell 创建 `屏幕使用时间.lnk`；
  - 目标为当前 exe；
  - 工作目录为 exe 所在目录；
  - 图标为 `exe,0`；
  - 删除旧版 `屏幕使用时间面板.lnk`；
  - 删除英文 `ScreenTime.lnk`；
  - 刷新图标缓存。
- 卸载时删除三个名字：
  - `ScreenTime.lnk`
  - `屏幕使用时间.lnk`
  - `屏幕使用时间面板.lnk`
- 安装器/卸载器由 Tauri 以 UTF-8 输入编译，`installer.nsh` 可以直接包含中文路径与提示文案。

### 13.3 installer.nsh

```nsh
!macro NSIS_HOOK_POSTINSTALL
  ; 交互式安装交给完成页复选框；静默/被动安装把 Tauri 的英文快捷方式替换为中文
  ${If} $PassiveMode = 1
  ${OrIf} ${Silent}
    ${If} $NoShortcutMode <> 1
    ${AndIf} $UpdateMode <> 1
      nsExec::ExecToLog '"$INSTDIR\ScreenTime.exe" --install-shortcuts'
      Delete "$DESKTOP\ScreenTime.lnk"
    ${EndIf}
  ${Else}
    ; 交互式且非 /UPDATE：先清掉旧快捷方式，未勾选完成页就不创建
    ${If} $UpdateMode <> 1
      Delete "$DESKTOP\ScreenTime.lnk"
      Delete "$DESKTOP\屏幕使用时间.lnk"
      Delete "$DESKTOP\屏幕使用时间面板.lnk"
    ${EndIf}
  ${EndIf}
  SetOutPath $INSTDIR
  File /oname=LICENSE "${TAURIDIR}\..\LICENSE"
!macroend

!macro NSIS_HOOK_PREFINISHPAGE
  !undef MUI_FINISHPAGE_SHOWREADME_FUNCTION
  !define MUI_FINISHPAGE_SHOWREADME_FUNCTION ScreenTimeInstallDesktopShortcut

  Function ScreenTimeInstallDesktopShortcut
    ${If} $NoShortcutMode = 1
    ${OrIf} $UpdateMode = 1
      Return
    ${EndIf}
    nsExec::ExecToLog '"$INSTDIR\ScreenTime.exe" --install-shortcuts'
    Delete "$DESKTOP\ScreenTime.lnk"
  FunctionEnd

  ; 有旧版本且版本号不同时，把重装页默认选项改为「请勿卸载」（第 2 项），
  ; 避免执行 v1.0.2–v1.1.0 旧卸载器时误删历史数据
  !define MUI_CUSTOMFUNCTION_GUIINIT ScreenTimeOnGuiInit
  Function ScreenTimeOnGuiInit
    ReadRegStr $0 SHCTX "${UNINSTKEY}" "DisplayVersion"
    ReadRegStr $1 SHCTX "${UNINSTKEY}" "UninstallString"
    ${If} $1 != ""
    ${AndIf} $0 != "${VERSION}"
      StrCpy $ReinstallPageCheck 2
    ${EndIf}
  FunctionEnd
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ; /UPDATE 保留快捷方式/自启/数据，停进程交由 Tauri 的 Restart Manager
  ${If} $UpdateMode <> 1
    ; Tauri 卸载确认页的「删除应用程序数据」勾选框状态
    ${If} $DeleteAppDataCheckboxState = 1
      IfSilent +3
      MessageBox MB_OKCANCEL|MB_ICONEXCLAMATION "卸载将删除 ScreenTime 的全部历史数据，且不可恢复。..." IDOK +2
      Abort
    ${EndIf}
    ; 只停止当前安装目录的可执行文件，不误杀便携版
    !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
    ${If} $DeleteAppDataCheckboxState = 1
      nsExec::ExecToLog '"$INSTDIR\ScreenTime.exe" --uninstall-cleanup'
    ${Else}
      nsExec::ExecToLog '"$INSTDIR\ScreenTime.exe" --uninstall-cleanup --keep-data'
    ${EndIf}
    ; 应用 exe 缺失或 PowerShell 清理失败时兜底
    Delete "$DESKTOP\ScreenTime.lnk"
    Delete "$DESKTOP\屏幕使用时间.lnk"
    Delete "$DESKTOP\屏幕使用时间面板.lnk"
    ${If} $DeleteAppDataCheckboxState = 1
      RMDir /r "$LOCALAPPDATA\ScreenTimeData"
      RMDir /r "$LOCALAPPDATA\com.liyi.screentime"
      RMDir /r "$APPDATA\com.liyi.screentime"
    ${EndIf}
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; Tauri 不删除安装目录内的 LICENSE，这里删掉并再次尝试移除空目录
  Delete "$INSTDIR\LICENSE"
  RMDir "$INSTDIR"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, i 0, i 0)'
!macroend
```

卸载确认页由 Tauri 生成，`pages/uninstall-confirm.nsh` 将「删除应用程序数据」勾选框状态写入 `$DeleteAppDataCheckboxState`。静默卸载未传 `/DELETEAPPDATA` 时该状态为空，默认保留数据；传入 `/DELETEAPPDATA` 才删除。

顺序原因：

1. 仅在勾选「删除应用程序数据」时显示删除警告；取消则 `Abort` 中止卸载。
2. 通过 Tauri 的 `CheckIfAppIsRunning` + Restart Manager 只停止 `$INSTDIR\ScreenTime.exe` 及其 WebView2 子进程，释放文件句柄，不按进程名误杀便携版。
3. 勾选时 `--uninstall-cleanup` 清快捷方式、自启、数据目录、WebView2 缓存；未勾选时 `--uninstall-cleanup --keep-data` 只清快捷方式与自启，保留 `%LOCALAPPDATA%\ScreenTimeData` 和 WebView2 缓存。
4. NSIS 再兜底删除桌面三个快捷方式；仅勾选时由 NSIS 兜底删除数据/缓存目录。
5. NSIS 删除安装目录和卸载项；`NSIS_HOOK_POSTUNINSTALL` 删除 `$INSTDIR\LICENSE`、再次 `RMDir "$INSTDIR"` 并刷新图标缓存。
6. `/UPDATE` 模式跳过上述清理，沿用 Tauri 的更新语义（保留快捷方式、自启和数据）。

### 13.4 运行中清理

`--uninstall-cleanup` 在应用运行中触发时：

- 调用 `cleanup::uninstall_running(app, keep_data)`；
- 清快捷方式/自启；
- 仅非 `--keep-data` 模式启动延迟清理脚本；
- `app.exit(0)`。

### 13.5 延迟清理脚本

如果数据/缓存目录因文件锁无法立即删除（仅勾选删除数据时）：

- 在 `%TEMP%` 生成 `screentime_uninstall_<pid>.cmd`；
- 该脚本：
  - 等待 2 秒；
  - 最多 20 次循环，每次删除三个目录并等待 2 秒；
  - 三个目录都不存在时退出；
  - 最后删除脚本自身。
- 以 `CREATE_NO_WINDOW` 启动，不弹黑框。

### 13.6 卸载残留检查

`tools/verify.ps1` 检查（勾选「删除应用程序数据」或传 `/DELETEAPPDATA` 的完整卸载后所有项应为 0；未勾选时数据目录保留属预期）：

1. 进程：`ScreenTime.exe`、WebView2 子进程、Marvis 不受影响
2. 监听端口（含 9222）
3. 桌面三个快捷方式
4. 开始菜单
5. Run / StartupApproved
6. 数据目录和 WebView2 缓存
7. 临时清理脚本
8. 卸载项
9. 安装目录（含目录内 `LICENSE`、默认 C 盘、`D:\Program Files\ScreenTime`、`D:\Apps\ScreenTime`）

验收目标：所有项为 0。

### 13.7 便携版

- 由 `tools/package-portable.ps1 -Version <ver>` 生成 `dist/ScreenTime_<ver>_x64-portable.zip`。
- zip 内仅包含 `ScreenTime/ScreenTime.exe` 与 `ScreenTime/LICENSE`；不含安装器、卸载器、快捷方式、README 或源码。
- 运行数据仍写入 `%LOCALAPPDATA%\ScreenTimeData`（与安装版共用）；删除便携目录不会删除数据。
- 与安装版共用单实例锁和同一份数据目录；同一时间只运行一个实例，建议二选一使用。
- 保留开机自启开关（写入当前 exe 路径到 HKCU Run）；移动文件夹后需重新开启。
- 移除方式：先退出托盘、关闭开机自启，再删除 `ScreenTime/` 文件夹。

---

## 14. 图标与资源

- `src-tauri/icons/icon.ico`：多尺寸 ICO（16/20/24/32/40/48/64/128/256）。
- PNG：`32x32.png`、`128x128.png`、`128x128@2x.png`、`icon.png`、`tray.png`。
- 托盘使用内嵌的 `32x32.png`。
- 应用图标来自 exe：
  - `PrivateExtractIconsW` 依次尝试 128/256/64/48/32，取第一个成功的尺寸；
  - 转 RGBA；
  - 用 `image` 编码 PNG；
  - base64 data URL。
- 前端图标缓存 `Map`；后端正缓存最多约 300 条，超出清空。
- 后端负缓存记录提取失败时间，30 秒内不重复提取。
- `icon` command 是异步的，提取在阻塞线程池执行，避免首屏 60 个并发请求卡住主线程。
- 没有图标时用应用名首字母/首字色块兜底。
- 纯后台应用依赖采集端 `running_exe_paths_for` 写入 `app_meta.exe`，否则只能显示首字色块。

---

## 15. 隐私与安全

- 不包含任何网络请求、遥测、账号或云同步。
- 只读窗口所属进程、进程名、exe 路径、系统空闲时间、CPU/内存。
- 不读取窗口标题内容、不读取键盘输入、不截屏。
- 通知库只读复制到临时目录；不写系统库、不改通知状态。
- 不需要管理员权限。
- 不注入 DLL、不挂钩其他进程、不修改系统文件。
- 安装包未签名；Windows SmartScreen 可能提示。
- 安装版卸载默认保留 `%LOCALAPPDATA%\ScreenTimeData`；仅在卸载确认页勾选「删除应用程序数据」后才会删除历史数据，且不可恢复。

---

## 16. 构建与发布

### 16.1 环境

- Rust stable MSVC
- Visual Studio 2022 Build Tools（Desktop development with C++ + Windows SDK）
- Node.js（仅 Tauri CLI）
- WebView2 Runtime

### 16.2 命令

```powershell
npm install
npx tauri build
```

或：

```powershell
npm run build
```

开发：

```powershell
npx tauri dev
```

### 16.3 产物

```text
src-tauri\target\release\ScreenTime.exe
src-tauri\target\release\bundle\nsis\ScreenTime_1.1.1_x64-setup.exe
```

### 16.4 可选网络镜像

如果构建时因网络无法下载 NSIS/WebView2 工具，可设置：

```powershell
$env:TAURI_BUNDLER_TOOLS_GITHUB_MIRROR = "https://gh-proxy.com/"
```

这是构建环境选项，不是应用运行时依赖。

### 16.5 发布前检查

- `cargo build` 无 warning
- 二进制不含 `9222` / `remote-debugging`
- 安装包名、默认目录、产品名正确
- 安装完成页取消「创建桌面快捷方式」后桌面没有快捷方式；勾选后只有中文快捷方式
- 静默/被动安装默认创建中文快捷方式；`/NS` 不创建，`/UPDATE` 不改动已有快捷方式
- 卸载确认页未勾选「删除应用程序数据」时保留历史与 WebView2 缓存；勾选时删除
- 卸载后安装目录（含 `LICENSE`）、快捷方式、开始菜单、自启、数据/缓存、卸载项均无残留
- 从 v1.0.2 / v1.1.0 升级时重装页默认选中「请勿卸载」，接受默认不会触发旧卸载器
- 连续两轮安装/卸载
- 不影响其他程序

---

## 17. 测试计划

### 17.1 功能验收矩阵

| 编号 | 测试 | 预期 |
| --- | --- | --- |
| 1 | 默认安装 | 安装到 `%LOCALAPPDATA%\ScreenTime`，无需管理员 |
| 2 | 自定义盘安装 | 可改到 D 盘，快捷方式目标正确 |
| 3 | 首启 | 1 秒左右出现面板，无长时间白屏 |
| 4 | 前台统计 | 切换应用后 2–5 秒内反映 |
| 5 | 后台统计 | 白名单/今日应用后台时长增加 |
| 6 | 空闲 | 5 分钟无输入后停止计时 |
| 7 | 打开次数 | 切换应用计一次，持续前台不重复 |
| 8 | 通知 | 今日通知条数与系统通知中心一致 |
| 9 | 时间轴 | 今天/本周/本月切换正确（本周周一至周日、本月自然月 28–31 天） |
| 10 | 过滤 | 点击柱子过滤指标/应用/通知，再点取消；翻页/切回当前/切换范围清除选中 |
| 11 | 详情 | 点击应用展开 96px 分时/分日图；周/月按页内每天补零 |
| 11b | 翻页 | 整页随翻页切换，最早记录与当前页禁用对应箭头；无记录左右均禁用；非当前页显示「回到今天/本周/本月」 |
| 12 | 系统状态 | CPU/内存与任务管理器误差合理 |
| 13 | 托盘 | 左键开面板，右键菜单全可用 |
| 14 | 自启 | 开启/关闭写入/删除 HKCU Run |
| 15 | 二次启动 | 进程数保持 1，只唤起面板 |
| 16 | 关闭窗口 | 隐藏，不退出，继续采集 |
| 17 | 卸载 | 勾选/不勾选「删除应用程序数据」分别删除/保留历史；残留扫描全 0（安装目录含 `LICENSE` 已删除） |
| 18 | 重装 | 覆盖安装保留数据；卸载重装为全新数据；旧版本升级默认「请勿卸载」不触发旧卸载器 |
| 19 | 桌面快捷方式 | 完成页取消勾选不创建；勾选只创建中文 `屏幕使用时间.lnk`，无英文 `ScreenTime.lnk` |
| 20 | 静默/被动/参数 | `/S`、`/P` 默认创建中文快捷方式；`/NS` 不创建快捷方式；`/UPDATE` 保留已有快捷方式 |

### 17.2 卸载验证

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tools\verify.ps1
```

必须看到：

- ScreenTime.exe: 0
- WebView2 子进程: 0
- 监听端口: 0
- 桌面快捷方式: 不存在
- 开始菜单项: 0
- 自启项: 0
- 数据目录: 不存在
- 临时清理脚本: 0
- 卸载项: 0
- 安装目录: 不存在

---

## 18. 从零复刻清单

按顺序执行，可复现当前版本：

1. **创建 Tauri 2 工程**
   - Rust edition 2021，binary 名 `ScreenTime`
   - `tauri.conf.json` 使用 3.4 的配置
   - `productName=ScreenTime`，窗口标题中文，`visible:false`
   - 准备 `icons/` 多尺寸资源

2. **实现路径和数据库**
   - `paths.rs`：`%LOCALAPPDATA%\ScreenTimeData` + icons/logs/tmp
   - `db.rs`：5.3 schema；WAL；busy_timeout；upsert；显示名/分类；valid_days；today_total

3. **实现 Win32 封装**
   - 前台窗口、pid、进程名/路径
   - 空闲时间
   - ToolHelp32 进程列表（名称 + 路径映射）
   - UWP 子进程
   - CPU/内存/自身开销
   - 置前（ShowWindow + BringWindowToTop + SetForegroundWindow，不合成 Alt）
   - exe 图标提取

4. **实现采集线程**
   - 6.1–6.6 全部规则
   - 1 秒循环，2 秒 flush，3 秒后台扫描，跨天重置
   - 排除列表、白名单、打开次数
   - 后台扫描同时刷新 exe 路径，供纯后台应用出图标
   - 每 tick 写 `collector_beat` 心跳

5. **实现通知线程**
   - 复制 WPN 库 + WAL
   - 探测字段、解析 toast、AUMID、标题、去重
   - UWP family → 采集端 exe 名的映射
   - 3 秒轮询，但源库 (len, mtime) 指纹未变时跳过复制与解析

6. **实现仪表盘**
   - 8.1–8.7 的范围、桶、选中、应用、指标、来源、详情
   - 保证 `today_fg` 和 Hero 口径

7. **实现建议引擎**
   - 9.1–9.3 的门槛、基线、7 条规则、最多 4 条

8. **实现 IPC**
   - 10 的 9 个 command
   - `Shared` 状态、`SysSnapshot`

9. **实现前端**
   - `index.html` / `style.css` / `app.js`
   - 11 的布局、状态、刷新、时间轴、应用详情、系统环、通知、建议
   - 无 CDN

10. **实现托盘和窗口**
    - 菜单、左键、关闭隐藏
    - 单实例、CLI 分支
    - `--autostart`
    - 12.3 的白屏修复

11. **实现自启和清理**
    - HKCU Run + StartupApproved
    - `--install-shortcuts`
    - `--uninstall-cleanup` / `--uninstall-cleanup --keep-data`
    - 延迟清理脚本

12. **实现 NSIS**
    - installer.nsh 的 POSTINSTALL/PREUNINSTALL/POSTUNINSTALL
    - 中文桌面快捷方式、删除英文默认快捷方式
    - 数据/缓存清理

13. **验收**
    - 16.5 + 17 全量测试
    - `tools/verify.ps1` 全 0
    - 连续两轮安装/卸载

---

## 19. 已知限制与后续方向

### 19.1 限制

- 同一进程名合并，无法区分同一软件的不同窗口/账号。
- 不记录窗口标题，因此不能做“文档/网页”级统计。
- 通知依赖 Windows WPN 数据库结构，系统大版本升级可能需要适配。
- UWP 通知只有 `UWP_FAMILY_TO_EXE` 中已核实的 family 才会计入应用列表；未映射的来源仍显示在「通知来源」。
- 仅 Windows x64。
- 安装包未签名，首次运行可能被 SmartScreen 拦截。
- 安装版卸载默认保留历史数据；仅勾选「删除应用程序数据」才会删除，且不可恢复。
- 没有自动更新、崩溃上报、数据导出。
- 建议规则是启发式，不是医学或生产力结论。
- 当前不统计 GPU、磁盘、网络。

### 19.2 可扩展方向

- 数据导出 CSV/JSON
- 周报/月报图片
- 应用分类自定义
- 单窗口维度
- 通知来源静音快捷入口
- 自动更新和代码签名
- 多语言 UI
- 可选云同步（默认关闭）

---

## 附录 A：关键常量

| 常量 | 值 |
| --- | --- |
| 前台采样 | 1 秒 |
| 后台扫描 | 3 秒（名称 + exe 路径） |
| 通知首轮 | 2 秒 |
| 通知指纹检查 | 3 秒（未变化则跳过复制） |
| 数据 flush | 2 秒 |
| 空闲阈值 | 300 秒 |
| 时间跳变阈值 | 10 秒 |
| 进程名缓存 | 15 秒 |
| 采集心跳 | 15 秒 |
| 图标负缓存 | 30 秒 |
| 图标正缓存上限 | 300 条 |
| 系统样本 | 60 个 |
| 系统新鲜度 | 6 秒 |
| 托盘刷新 | 5 秒 |
| 主数据刷新 | 5 秒 |
| 系统数据刷新 | 2 秒 |
| 设置刷新 | 30 秒 |
| 建议门槛 | 3 个有效日 |
| 有效日 | active_minute 当日合计 ≥ 600 秒 |
| 单应用基线门槛 | 1200 秒 / 300 秒 / 2 倍 |
| 夜间阈值 | 22:00 后 ≥ 3600 秒 |
| 通知压力 | ≥ 25 条 |
| 后台大户 | bg ≥ 7200 秒且 fg < 600 秒 |
| 单应用超长 | ≥ 14400 秒 |

## 附录 B：关键路径

```text
安装目录（默认）    %LOCALAPPDATA%\ScreenTime
数据目录            %LOCALAPPDATA%\ScreenTimeData
数据库              %LOCALAPPDATA%\ScreenTimeData\screentime.db
图标缓存            %LOCALAPPDATA%\ScreenTimeData\icons
日志                %LOCALAPPDATA%\ScreenTimeData\logs\app.log
通知临时副本        %LOCALAPPDATA%\ScreenTimeData\tmp\wpn_copy.db
WebView2 本地缓存   %LOCALAPPDATA%\com.liyi.screentime
WebView2 漫游缓存   %APPDATA%\com.liyi.screentime
自启注册表          HKCU\Software\Microsoft\Windows\CurrentVersion\Run\ScreenTime
安装包              src-tauri\target\release\bundle\nsis\ScreenTime_1.1.1_x64-setup.exe
```

## 附录 C：命令速查

```powershell
# 开发
npx tauri dev

# 发布
npx tauri build

# 静默安装到指定目录（/D 必须最后）
& ".\ScreenTime_1.1.1_x64-setup.exe" /S /D=D:\Program Files\ScreenTime

# 卸载后残留扫描
powershell -NoProfile -ExecutionPolicy Bypass -File .\tools\verify.ps1
```

---

## 20. v1.0.2 变更（事件采集 / 会话 / 读写分离 / 规则分类 / 数据管理 / 设置视图）

### 20.1 数据模型 v2

- `PRAGMA user_version = 2`；旧库（user_version=0 且存在 `usage_minute`）启动时自动迁移，迁移前 `VACUUM INTO` 备份到 `%LOCALAPPDATA%\ScreenTimeData\backups\pre-v2-*.db`。
- 新增表：
  - `sessions(id INTEGER PRIMARY KEY, app TEXT NOT NULL, title TEXT, started_at INTEGER NOT NULL, ended_at INTEGER, fg_secs REAL NOT NULL DEFAULT 0, source TEXT NOT NULL DEFAULT 'win')`，索引 `idx_sessions_app_time(app, started_at)`；仅记录前台会话；开启标题采集后标题变化切段；启动时收尾崩溃遗留的未关闭会话。
  - `categories(id INTEGER PRIMARY KEY, name TEXT UNIQUE NOT NULL, color TEXT)`：只存自定义分类；内置 8 个分类（浏览器/工作/工具/系统/社交/娱乐/游戏/其他）固定不可改删。
  - `app_rules(id INTEGER PRIMARY KEY, kind TEXT NOT NULL, pattern TEXT NOT NULL, action TEXT NOT NULL, value TEXT, UNIQUE(kind, pattern))`：kind = ignore | allow_bg | category | rename | merge；pattern 为小写 exe 名（缺 `.exe` 自动补全）；仅按 exe 名匹配。
- `app_meta` 增加 `merged_into TEXT` 列；合并/撤销同步维护。
- 不建 `web_usage_minute`，本版本不做任何 web 统计。
- 保留期清理：`retention_days` 默认 0（永久）；可设 ≥30 天；清理 `usage_minute` / `active_minute` / `sessions` / `notifications`，启动时、跨天、修改设置后立即执行。

### 20.2 线程模型与采集

- 采集线程：`SetWinEventHook(EVENT_SYSTEM_FOREGROUND)` + 隐藏消息窗口的 `WTSRegisterSessionNotification` / `WM_POWERBROADCAST`，事件驱动唤醒 + 1 秒 tick 对账；锁屏/睡眠/暂停/空闲关闭当前会话；`elapsed > 10s` 仍按 1s 不补记，dt clamp 0–3s；时钟跳变（墙钟与单调钟偏差 >5s）关闭当前会话、按跳变前时间落盘、重置日/缓存并写日志。
- writer 线程：所有写操作（采集 Batch、通知、设置、规则、分类、保留期清理）经 `mpsc` 通道串行进入单连接事务；采集每 2 秒或累计 >200 条落盘，锁屏/睡眠/时钟跳变/跨天/退出强制 flush；`heartbeat(id=1)` 在启动、每次 flush、退出时写入 `ts/pid/epoch`。
- 读侧：`dashboard` / `app_detail` / `get_settings` / 图标 / 托盘更新使用只读连接（WAL 并发读），不阻塞 writer；UI 刷新仍为 5s / 2s / 30s，`visibilitychange` 隐藏即停。
- 规则读时映射：仪表盘、应用详情、建议、通知来源、托盘今日总时长、导出统一经 `Rules` 映射；ignore 隐藏一切统计/通知；merge → rename → category 可共存；ignore 与 merge 互斥、禁止自合并/链式合并/目标已被合并。

### 20.3 IPC 契约（新增命令）

| 命令 | 参数 | 返回 / 说明 |
| --- | --- | --- |
| `set_theme` | `mode: "system"\|"light"\|"dark"` | 写入 `settings.theme` 并同步原生标题栏主题；默认 system |
| `set_title_capture` | `enabled: bool` | 立即生效并持久化；默认 false |
| `set_notif_paused` | `paused: bool` | 暂停/恢复通知采集，不影响时长统计 |
| `set_retention` | `days: i64` | 0 或 ≥30；立即清理并返回 `{retention_days, pruned:{usage,active,sessions,notifications}}` |
| `prune_now` | — | 按当前保留期立即清理，返回 `{pruned:{...}}` |
| `manage_data` | — | 返回 `{rules:[{id,kind,pattern,value}], categories:[{id,name,color,builtin}], apps:[{app,name,category}]}` |
| `save_rule` | `kind, pattern, value?` | 校验并保存规则（upsert），立即生效；错误以字符串返回 |
| `delete_rule` | `id` | 删除规则；merge 同时清 `app_meta.merged_into` |
| `save_category` | `id?, name, color` | 新增/更新自定义分类，校验内置不可覆盖/重名 |
| `delete_category` | `id` | 删除自定义分类并同步删除引用它的 category 规则 |
| `confirm_action` | `title, message` | 原生 message confirm（dialog 插件），返回 bool |
| `export_data` | — | 原生选目录后导出 `summary.csv` + `sessions.csv` + `export.json`（UTF-8 BOM、CSV 公式注入转义、通知不导出） |
| `backup_data` | — | 原生保存对话框 + `VACUUM INTO` 一致性快照（.db） |
| `restore_data` | — | 原生选文件 → 完整性/版本校验 → 原生确认 → 自动备份当前库 → 关闭 writer → 替换 db → 重启 |
| `get_settings` | — | 新增字段 `theme`、`title_capture`、`notif_paused`、`retention_days` |
| `dashboard` | 同 v1.0.0 | `apps[]` 新增 `color`（分类颜色）；字段口径不变 |

- CLI：`ScreenTime.exe --export [输出目录]` 无头导出（默认 `文档\ScreenTime\导出-时间戳`）；单实例转发分支同样处理 `--export`。
- 依赖：新增官方 `tauri-plugin-dialog`（本地系统对话框，无网络请求）；`tauri.conf.json` 收紧 CSP 为最小策略（保留内联样式与 `data:` 图标）。

### 20.4 验收清单（v1.0.2）

- `cargo test` 全绿：覆盖 v1→v2 迁移、upsert、桶聚合/sel 过滤、规则映射、建议规则、dt/时钟、通知解析、CSV 转义、保留期清理、合并撤销。
- `cargo build --release` 通过；`node --check ui/app.js` 通过。
- 旧库升级后历史总量/应用列表/有效日/建议口径一致（允许秒级误差），迁移前自动备份存在。
- 事件驱动切换 <100ms 记录；休眠/锁屏不补记；时钟跳变日志有记录。
- 规则：忽略隐藏、允许后台生效、合并统计与撤销、改名/改分类生效；规则/分类仅在设置视图管理。
- 导出/备份/恢复往返一致；CSV 无公式注入；保留期清理正确；卸载前 NSIS 提示导出；`verify.ps1` 残留扫描目标全 0。
- 主题：设置 → 通用下拉支持 跟随系统/浅色/深色，即时切换并持久化，原生标题栏同步；跟随系统实时响应 OS 主题变化，启动无闪烁。
- 隐私：`Cargo.toml` 无 HTTP 客户端依赖；窗口标题默认不采集；无新增联网行为。

---

## 21. v1.1.0 变更（日历范围 / 历史翻页 / 时间轴精修 / 96px 详情图）

### 21.1 范围与历史页

- 范围按钮改为「今天 / 本周 / 本月」：今天 = 自然日 24 个小时桶；本周 = 周一至周日 7 个日桶；本月 = 自然月 28–31 个日桶。
- `dashboard` / `app_detail` 新增可选 `anchor?: "YYYY-MM-DD"`，服务端按周期起始日对齐；未来锚点钳制到当前周期；早于最早记录日期（`usage_minute` / `active_minute` / `notifications` 的最早日期）钳制到最早周期；无记录时只允许当前周期且左右箭头均禁用。
- `dashboard` 新增返回字段：`anchor`、`period_start`、`period_end`、`is_current`、`can_prev`、`can_next`、`prev_anchor`、`next_anchor`、`min_date`（无记录为 `null`）。
- 整页数据随页切换：Hero 总量、时间轴、指标、应用、通知来源、建议、应用详情都取当前页时间窗口；`statusLine` 的「今日 x」仍取 `today_fg`（真实今天，独立查询，不受页与 `sel` 影响）。
- `today_bucket` / `current` 只在真实今天/当前小时出现；历史页全部桶 `future=false`、`current=false`。
- 切换范围回到当前周期并清空 `sel`；翻页或「回到今天/本周/本月」也清空 `sel`；前端若收到不属于当前页的 `sel` 会自动清空重取。
- `app_detail` 在周/月范围内按页内每天补零：周标签为周一…周日，月标签仅 1 日及 5 的倍数日显示数字；今日 24 小时标签仅 0/3/6/…/21 显示数字。

### 21.2 UI 精修

- 时间轴改为固定 Y 轴（位于柱区右侧）+ 水杯柱（始终显示空杯轨道）+ X 轴，移除图例；今天 Y 轴 `60/30/0 分钟`，周/月 `24/16/8/0 小时`，柱高按固定上限归一化。
- 翻页箭头为与柱区同高（148px）的窄条（桌面 22px / 窄屏 20px），左右各向外移 10px；默认透明，悬停显示 `--surface-2` 直角底色，禁用时不显示底色且 `cursor: default`。
- 选中提示仅显示「已选 …」（今天 `HH:MM`，周/月 `M月D日`）；当前杯无外框/阴影，仅加深杯底底色；「回到今天/本周/本月」用不可见占位避免高度跳动。
- 时间轴悬停/聚焦显示 `.bar-tooltip` 浮层（完整日期、星期、时段、前台用量、打开次数、通知数、未来「尚未发生」）。
- 应用行右侧内边距增加 5px（`9px 9px 9px 4px`）；应用详情图高度 96px（CSS 与 Canvas 绘制同步）。
- 全局非交互文本默认箭头光标并 `user-select: none`；`input` / `textarea` / `[contenteditable="true"]` / `#dataDirPath` 保留文本光标与可选择性；可点击元素为 `pointer`，禁用按钮为 `not-allowed`（翻页箭头禁用例外，保持 `default`）。

### 21.3 测试与验收（v1.1.0）

- 新增/保留单测：`calendar_week_and_month_pages`、`no_records_disables_both_arrows_and_ignores_anchor`、`today_fg_is_independent_of_page_and_sel`、`week_prev_next_navigation_and_boundaries`、`app_detail_fills_zero_days_and_history_anchor`，并保留 `today_fg_sums_all_hours_of_today`、`sel_filter_limits_apps`、`rules_apply_to_apps_and_metrics`。
- 前端语法检查：`node --check ui/app.js`、`node --check ui/theme-init.js`。
- 发布前人工验收补充：跨年周显示两侧年份、最早记录页/当前页箭头禁用、无记录时双箭头禁用、历史页展开应用详情对齐该页窗口、96px 详情图与键盘焦点柱 tooltip。
- `assets/readme/panel.png` 已更新为 v1.1.0 时间轴与界面（示例数据）。

### 21.4 许可证变更（v1.1.0）

- 自 v1.1.0 起，项目许可证由 MIT 改为 GPL-3.0-only（SPDX：`GPL-3.0-only`）；v1.0.2 及更早版本仍按 MIT 授权。
- 根目录 `LICENSE` 为 GNU GPL v3.0 官方全文；`package.json` / `package-lock.json` / `src-tauri/Cargo.toml` 同步声明 `GPL-3.0-only`，`README.md` 与 `assets/readme/hero.svg` 同步标识。
- 分发物合规：NSIS 安装包通过 `bundle.licenseFile` 在安装向导显示许可页，并在安装目录写入 `LICENSE`；便携 zip 包含 `ScreenTime/ScreenTime.exe` 与 `ScreenTime/LICENSE`。
- 对应源码通过公开 GitHub 仓库及其版本 tag 提供。

---

## 22. v1.1.1 修复（安装 / 卸载 / 快捷方式）

### 22.1 卸载数据保护
- `NSIS_HOOK_PREUNINSTALL` 读取 Tauri 卸载确认页的 `$DeleteAppDataCheckboxState`，仅在勾选「删除应用程序数据」或传 `/DELETEAPPDATA` 时删除 `%LOCALAPPDATA%\ScreenTimeData` 与 WebView2 缓存。
- 未勾选或静默/被动卸载默认使用 `--uninstall-cleanup --keep-data`，移除快捷方式与自启项但保留历史数据与缓存。
- `/UPDATE` 模式跳过整个清理 hook，保留快捷方式、自启与数据。

### 22.2 快捷方式与安装目录清理
- 交互式安装不再在 `NSIS_HOOK_POSTINSTALL` 无条件创建快捷方式；完成页「创建桌面快捷方式」复选框未勾选时不创建，勾选后只创建中文 `屏幕使用时间.lnk`，不残留英文 `ScreenTime.lnk`。
- 静默/被动安装替换 Tauri 英文快捷方式为中文快捷方式，并遵守 `/NS` 与 `/UPDATE`。
- 卸载 hook 改用 `CheckIfAppIsRunning` + Restart Manager 只停止当前安装目录的 exe，不再按进程名误杀便携版。
- `NSIS_HOOK_POSTUNINSTALL` 删除 `$INSTDIR\LICENSE` 并再次 `RMDir "$INSTDIR"`，确保安装目录无残留。

### 22.3 旧版本升级保护
- MUI 自定义 GUI init 回调检测到注册表存在旧版本且版本号与当前安装包不同时，将 `$ReinstallPageCheck` 设为 2（「请勿卸载」），避免 v1.0.2–v1.1.0 旧卸载器默认被执行并误删历史数据；同版本重装保持 Tauri 默认「添加/重新安装」。

### 22.4 回归测试与验证（v1.1.1）
- Rust 单测新增/保留：`cleanup::tests::keep_data_preserves_history_and_cache_dirs`、`cleanup::tests::delete_data_removes_history_and_cache_dirs`；总计 27 个。
- `cargo test --manifest-path src-tauri/Cargo.toml` 全绿；`node --check ui/app.js`、`node --check ui/theme-init.js` 通过。
- 发布前仍需人工覆盖：安装完成页取消/勾选快捷方式、卸载勾选/取消「删除应用程序数据」、`/NS` 与 `/UPDATE`、旧版本覆盖升级、`tools/verify.ps1` 残留扫描。
