# ScreenTime 技术架构

> 用途：描述当前实现基线——技术栈与工程配置、线程模型、IPC 契约、前端实现、托盘窗口与图标资源。  
> 相关文档：产品边界见 [PRODUCT.md](PRODUCT.md)；存储、采集与统计见 [DATA.md](DATA.md)；安装卸载见 [INSTALL.md](INSTALL.md)；验收见 [TESTING.md](TESTING.md)；UI 设计基线见 [../DESIGN.md](../DESIGN.md)。  
> 冲突处理：若实现与本文冲突，以当前代码为准，并同步更新本文。

## 1. 技术栈与工程配置

### 1.1 版本

| 组件 | 版本/约束 |
| --- | --- |
| Rust edition | 2021 |
| rust-version | 1.77 |
| Tauri | 2.x（当前 2.13） |
| tauri-build | 2 |
| tauri-plugin-single-instance | 2 |
| tauri-plugin-dialog | 2（原生文件/目录对话框与确认框） |
| tauri-plugin-notification | 2（v1.2.0 新增，Rust 侧 `NotificationExt` 发送 Windows 原生通知） |
| rusqlite | 0.32，`bundled` |
| windows-sys | 0.52（v1.2.0 增加 `Win32_Networking_WinHttp` feature，用于更新检查） |
| chrono | 0.4 |
| image | 0.25，仅 png |
| base64 | 0.22 |
| serde / serde_json | 1 |
| Node CLI | `@tauri-apps/cli` ^2.13.0 |

### 1.2 Cargo 依赖

```toml
[dependencies]
tauri = { version = "2", features = ["tray-icon"] }
tauri-plugin-single-instance = "2"
tauri-plugin-dialog = "2"
tauri-plugin-notification = "2"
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
  "Win32_System_LibraryLoader",
  "Win32_System_RemoteDesktop",
  "Win32_UI_Accessibility",
  "Win32_Networking_WinHttp",
] }
```

### 1.3 release profile

```toml
[profile.release]
opt-level = "s"
lto = true
codegen-units = 1
strip = true
panic = "abort"
```

目标：减小单文件体积；v1.1.1 发布 exe 约 4.9 MB，NSIS 安装包约 1.82 MB。v1.2.0 新增 `tauri-plugin-notification` 与 WinHTTP 后，release exe 约 5.42 MB，NSIS 安装包约 2.08 MB。

### 1.4 tauri.conf.json 关键字段

```json
{
  "productName": "ScreenTime",
  "mainBinaryName": "ScreenTime",
  "version": "1.2.0",
  "identifier": "com.liyi.screentime",
  "build": { "frontendDist": "../ui" },
  "app": {
    "withGlobalTauri": true,
    "windows": [{
      "label": "main",
      "title": "屏幕使用时间",
      "width": 1000,
      "height": 860,
      "minWidth": 960,
      "minHeight": 620,
      "resizable": true,
      "center": true,
      "visible": false,
      "decorations": true,
      "theme": null,
      "backgroundColor": "#F2F2F7",
      "additionalBrowserArgs": "--disable-gpu-compositing"
    }],
    "security": {
      "csp": "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src ipc: http://ipc.localhost; font-src 'self'"
    }
  },
  "bundle": {
    "active": true,
    "targets": ["nsis"],
    "licenseFile": "../LICENSE",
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
- 窗口标题、界面文案、桌面快捷方式保持中文；v1.2.0 默认宽度由 1180 调整为 1000（高 860、最小 960×620 不变）。
- `visible: false` 是白屏修复的前提，不能在 `.setup()` 里立即显示。
- `additionalBrowserArgs: "--disable-gpu-compositing"`：仅对本应用 WebView2 关闭 GPU 合成（软件合成）。根因：Windows WebView2 在冷启动后约 2 秒（与前端首次 2s 系统状态轮询重绘重叠时）偶发丢一帧，整个客户区短暂露出窗口背景色 `#F2F2F7`（浅色闪一下，非整窗白）；该现象在 v1.2.0 旧版同样存在（录屏逐帧对比确认），关闭 GPU 合成后 16/16 次冷启动零闪帧。不影响 CSS 动画/Canvas 绘制，UI 仅本应用窗口生效。
- `frontendDist` 指向 `ui/`，因此前端不需要打包器。
- `csp` 自 v1.0.2 起已从 `null` 收紧为明确策略（保留内联样式与 `data:` 图标，`connect-src` 仅允许 Tauri IPC）；v1.2.0 的更新检查在 Rust 侧用 WinHTTP 完成、通知在 Rust 侧发送，**CSP 保持不变**，不放宽 `connect-src`。
- `bundle.licenseFile` 指向根 `LICENSE`，安装向导显示许可页并由安装 hook 写入 `$INSTDIR\LICENSE`。

### 1.5 前端约束

- `ui/index.html`、`ui/style.css`、`ui/app.js`、`ui/theme-init.js` 四文件。
- 不使用 React/Vue/Vite，不使用 CDN。
- 通过 `window.__TAURI__.core.invoke` 调用 IPC。
- CSS 使用自定义属性和 `prefers-color-scheme`；`theme-init.js` 在 CSS 前读取缓存主题避免闪烁。
- Canvas 手绘 60 秒曲线和应用详情图。
- 不引入 JS 通知插件能力或前端网络请求；通知与更新检查都由 Rust 侧发起。

## 2. 总体架构

### 2.1 数据流

```mermaid
flowchart LR
  accTitle: ScreenTime 数据流与联网边界
  accDescr: 展示采集与通知写入 SQLite、读取聚合到界面，以及更新检查和系统通知两条外部路径；数据目录由注册表指针选择默认或自定义根目录。

  subgraph collect ["⚙️ 采集与写入"]
    win32["⚙️ Win32 API"] --> collector["⚙️ collector.rs"]
    wpn["📥 系统通知库"] --> notifier["⚙️ notifier.rs"]
    collector --> writer["💾 writer 线程"]
    notifier --> writer
    limits["⏰ 限额与久坐检查"] --> writer
  end

  subgraph storage ["💾 本地存储"]
    writer --> db[("screentime.db")]
    pointer["🔧 DataDir 注册表指针"] --> db
  end

  subgraph present ["📊 读取与展示"]
    db --> dash["📊 dash.rs"]
    dash --> api["🔌 api.rs"]
    api --> ui["🖥️ ui/app.js"]
  end

  subgraph external ["🌐 外部交互"]
    updater["🌐 update.rs"] -->|"匿名版本检查"| github["🌐 GitHub Releases"]
    notify["📤 notification 插件"] -->|"Windows 通知"| toast["📤 系统通知中心"]
  end

  win32 --> shared["⚙️ Shared 状态"]
  shared --> ui
  limits --> notify
  api --> updater
  updater --> shared
```

### 2.2 线程模型

| 线程 | 入口 | 周期 | 职责 |
| --- | --- | --- | --- |
| 主线程 | Tauri event loop | 事件驱动 | 窗口、托盘、IPC、单实例 |
| 采集线程 | `collector::spawn` | 1 秒 | 前台/后台/空闲/CPU/内存写库；每日限额累计与久坐计时判断 |
| 通知线程 | `notifier::spawn` | 首轮 2 秒，之后 3 秒 | 源库指纹变化时才复制并解析系统通知库 |
| 更新检查线程 | `update::spawn` | 启动约 10 秒后首次，此后每 24 小时 | 匿名检查 GitHub Releases 最新版本，更新内存状态与托盘项；手动检查另行触发 |
| 托盘更新线程 | `spawn_tray_updater` | 5 秒 | 更新托盘今日时长和 CPU/内存 |
| WebView 前端 | `app.js` | 面板可见时主数据 5 秒、系统 2 秒 | 渲染面板与设置；隐藏时停止轮询 |

数据库写操作统一由独立 writer 线程经 `mpsc` 通道串行执行（采集 Batch 每 2 秒或 200 条、通知、设置、规则、分类、保留期清理、`app_limits` 写入、限额/久坐相关设置，以及「暂停写入 → 数据目录迁移 → 重开写连接 → 恢复写入」迁移命令）；读侧使用只读连接（WAL 并发读），不共享 `Mutex<Connection>`。采集线程事件驱动（WinEvent + 会话/电源消息 + 1 秒 tick 对账），心跳落 `heartbeat` 表。CPU/内存快照用 `Mutex<SysSnapshot>`，页面状态用原子变量。更新检查线程只读网络并写内存状态与托盘菜单，不触碰数据库写连接；限额与久坐通知由采集线程/阈值判断触发 Rust 侧通知插件发送。

### 2.3 Shared 状态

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
    pub update: RwLock<update::UpdateStatus>,
    pub data_root: RwLock<PathBuf>,
}
```

- `ui_ready`：主页面 `PageLoadEvent::Finished` 后置 true。
- `show_requested`：托盘/二次启动/正常启动的显示请求。
- `window_shown`：是否已经完成首次显示，用于决定是否走“首次显示”路径。
- `today_secs`：采集线程累计的今日前台秒数，托盘在数据库不可用时兜底。
- `collector_beat`：采集线程每个 tick 写入的本地时间戳；`get_settings` 以「15 秒内有心跳」判定采集是否存活。
- `update`（v1.2.0）：更新检查状态（检查中、最新版本、Release URL、手动检查错误、上次检查时间）；托盘项与设置红点由该状态驱动。
- `data_root`（v1.2.0）：当前数据根路径（默认或自定义）；启动时从 `HKCU\Software\ScreenTime\DataDir` 解析，迁移成功后原子切换。

图标缓存不再单独维护「进程名 → exe 路径」映射；`app_meta` 表是唯一来源，首次图标请求时用 `db::exe_of` 查询。

### 2.4 模块职责

| 文件 | 职责 |
| --- | --- |
| `main.rs` | 入口、CLI、托盘、窗口显示、单实例、启动时序 |
| `win.rs` | Win32 封装：前台窗口、进程名/路径/进程列表、空闲、UWP 子进程、CPU/内存、图标提取、置前 |
| `collector.rs` | 前台/后台/空闲/打开次数采集，累加器与落库；v1.2.0 计算每日应用限额累计与久坐计时 |
| `notifier.rs` | 系统通知库复制、解析、AUMID 映射、标题提取 |
| `db.rs` | SQLite schema（v3）、upsert、设置、显示名/分类、有效天数、今日总时长、`app_limits` 读写 |
| `dash.rs` | 仪表盘聚合、时间轴、应用列表、指标、通知来源、应用详情 |
| `advice.rs` | 建议引擎 |
| `api.rs` | Tauri commands 和系统快照；v1.2.0 新增更新检查、限额/久坐设置、数据目录迁移命令 |
| `update.rs`（v1.2.0 新增） | WinHTTP 匿名请求 GitHub Releases latest、版本比较、手动/自动检查状态、Release 页面打开 |
| `notify.rs`（v1.2.0 新增，或并入 `win.rs`/`collector.rs`） | 注册 AUMID（启动）与发送限额/久坐 Windows 原生通知 |
| `autostart.rs` | HKCU Run 自启读写；v1.2.0 增加全新安装首次启动默认自启判定 |
| `cleanup.rs` | 快捷方式、自启、数据目录（含自定义目录与指针）、WebView2 缓存、AUMID 注册清理 |
| `paths.rs` | 数据根解析（注册表指针/默认）、数据库/图标/日志/临时路径、日志轮转、目录迁移与校验 |
| `icons.rs` | exe 图标提取和 base64 缓存 |
| `ui/*` | 面板渲染和交互；v1.2.0 新增提醒与限时、更新检查、数据目录迁移与 6 分区设置 |

## 3. Tauri IPC 契约

所有命令通过 `invoke` 调用，返回 JSON（Rust 侧 `serde_json::Value`）。

| command | 参数 | 返回/作用 |
| --- | --- | --- |
| `ui_ready` | 无 | 前端首次 `dashboard` + `get_settings` 完成后上报首屏数据就绪，Rust 在此时才显示主窗口（`on_page_load` 仅记录页面加载并启动约 2 秒兜底显示，避免启动时先露出骨架/占位再切内容导致闪烁） |
| `dashboard` | `range: String`, `sel?: String`, `anchor?: String`, `tz_offset?: i32` | 仪表盘完整 JSON + `paused` + `today_secs`；`anchor` 为 `YYYY-MM-DD`，`tz_offset` 当前忽略 |
| `system` | 无 | CPU/内存快照 |
| `icon` | `app: String` | data URL（`data:image/png;base64,...`）或空字符串；异步 command，图标提取在 `spawn_blocking` 中执行 |
| `get_settings` | 无 | `version`, `paused`, `autostart`, `days`, `data_dir`, `data_dir_is_default`, `started_at`, `collector_alive`（15 秒内有心跳）；v1.2.0 新增 `update_check`, `update`（见下）, `limits_enabled`, `sedentary_enabled`, `sedentary_minutes`，以及 v1.0.2 字段 `theme`、`title_capture`、`notif_paused`、`retention_days` |
| `set_paused` | `paused: bool` | 更新内存/设置表，返回 `{paused}` |
| `set_autostart` | `enabled: bool` | 写/删 HKCU Run 并写 settings，返回 `{autostart}` |
| `open_data_dir` | 无 | 用 `explorer` 打开当前数据根（默认或自定义目录） |
| `quit_app` | 无 | `app.exit(0)` |
| `app_detail` | `app: String`, `range: String`, `anchor?: String` | 应用详情 points（与 dashboard 同页窗口） |
| `set_update_check` | `enabled: bool` | 写 `settings.update_check`（默认 1），启停定时更新检查，返回 `{update_check}` |
| `check_update` | 无 | 立即手动检查最新版本；返回 `{ok, update, error?}`；失败时 `error` 为错误文案，自动检查不暴露错误 |
| `open_release_page` | 无 | 用系统默认浏览器打开官方 Release 页面（优先 `update.release_url`，否则 `https://github.com/drizz1ely/ScreenTime/releases/latest`） |
| `open_project_page` | 无 | 用系统默认浏览器打开项目主页 `https://github.com/drizz1ely/ScreenTime`（关于页「GitHub 项目」链接调用；仅调起系统浏览器，不新增 HTTP 客户端、不改 CSP） |
| `get_limits` | 无 | 返回 `{enabled, limits:[{app, name, daily_minutes, today_fg_seconds, today_fg_text}], apps:[{app, name}]}`；`apps` 供添加限额时选择 |
| `set_limits_enabled` | `enabled: bool` | 写 `settings.limits_enabled`（默认 0），返回 `{limits_enabled}` |
| `save_app_limit` | `app: String`, `daily_minutes: i64` | 校验已记录/合法 exe 名与 1–1440 整数并 upsert `app_limits`；返回 `{app, daily_minutes}`，非法时返回错误字符串 |
| `delete_app_limit` | `app: String` | 删除限额，返回 `{app}` |
| `set_sedentary` | `enabled: bool`, `minutes: i64` | 校验 15–240 整数，写 `sedentary_enabled` / `sedentary_minutes` 并重置计时器，返回 `{sedentary_enabled, sedentary_minutes}` |
| `choose_data_dir` | 无 | 原生目录选择 → 校验目标 → writer 暂停写入并迁移 → 切换指针与连接；返回 `{canceled:true}` 或 `{ok, data_dir, data_dir_is_default}` / `{ok:false, error, data_dir}` |
| `restore_default_data_dir` | 无 | 无缝迁回默认数据根并清除 `HKCU\Software\ScreenTime\DataDir`，返回同 `choose_data_dir` |
| `set_theme` | `mode: "system"\|"light"\|"dark"` | 写入 `settings.theme` 并同步原生标题栏主题；默认 `system` |
| `set_title_capture` | `enabled: bool` | 立即生效并持久化窗口标题采集；默认 `false` |
| `set_notif_paused` | `paused: bool` | 暂停/恢复通知采集，不影响时长统计 |
| `set_retention` | `days: i64` | 0 或 ≥30；立即清理并返回 `{retention_days, pruned:{usage,active,sessions,notifications}}` |
| `prune_now` | 无 | 按当前保留期立即清理，返回 `{pruned:{...}}` |
| `manage_data` | 无 | 返回 `{rules:[{id,kind,pattern,value}], categories:[{id,name,color,builtin}], apps:[{app,name,category}]}` |
| `save_rule` | `kind, pattern, value?` | 校验并保存规则（upsert），立即生效；错误以字符串返回 |
| `delete_rule` | `id` | 删除规则；merge 同时清 `app_meta.merged_into` |
| `save_category` | `id?, name, color` | 新增/更新自定义分类，校验内置不可覆盖/重名 |
| `delete_category` | `id` | 删除自定义分类并同步删除引用它的 category 规则 |
| `confirm_action` | `title, message` | 原生 message confirm（dialog 插件），返回 bool |
| `export_data` | 无 | 原生选目录后导出 `summary.csv` + `sessions.csv` + `export.json`（UTF-8 BOM、CSV 公式注入转义、通知不导出） |
| `backup_data` | 无 | 原生保存对话框 + `VACUUM INTO` 一致性快照（.db） |
| `restore_data` | 无 | 原生选文件 → 完整性/版本校验 → 原生确认 → 自动备份当前库 → 关闭 writer → 替换 db → 重启 |

- CLI：`ScreenTime.exe --export [输出目录]` 无头导出（默认 `文档\ScreenTime\导出-时间戳`）；单实例转发分支同样处理 `--export`。
- 依赖：`tauri-plugin-dialog` 提供原生文件/目录对话框与确认框；`tauri.conf.json` 的 CSP 为收紧后的最小策略（保留内联样式与 `data:` 图标）。
- `dashboard` 的 `apps[]` 另含 `color`（分类颜色），字段口径不变。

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

`get_settings` 的 `update` 对象（v1.2.0）：

```json
{
  "enabled": true,
  "checking": false,
  "has_update": false,
  "current_version": "1.2.0",
  "latest_version": "1.2.0",
  "release_url": "https://github.com/drizz1ely/ScreenTime/releases/tag/v1.2.0",
  "last_checked": 0,
  "last_error": null
}
```

- `has_update` 仅在 latest 为正式版本、非 draft、非 prerelease 且版本号高于 `current_version` 时为 true；`last_error` 只记录手动检查失败，自动检查失败静默并保留上次成功状态。
- 设置按钮红点与托盘「发现新版本 vX.Y.Z」项由 `has_update` 驱动；红点是否本次运行已读由前端内存态控制，托盘项持续到升级（`has_update=false`）为止。

## 4. 前端实现

### 4.1 文件和约束

- `ui/index.html`：结构
- `ui/style.css`：样式
- `ui/app.js`：状态、IPC、渲染、Canvas
- `ui/theme-init.js`：在 CSS 前读取缓存主题，避免启动闪烁
- 无框架、无构建、无 CDN
- 通过 `withGlobalTauri` 暴露的 `window.__TAURI__.core.invoke`

### 4.2 页面结构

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

`statusLine`、`settingsBtn`（含红点子元素 `settingsDot`）、`rangeSeg`、`rangeLabel`、`heroValue`、`heroSub`、`periodCaption`、`returnBtn`、`timelineHint`、`prevBtn`、`nextBtn`、`timelineChart`、`yAxis`、`xAxis`、`bars`、`barTooltip`、`metrics`、`appsHint`、`appList`、`cpuArc`、`memArc`、`cpuNum`、`memNum`、`spark`、`notifSources`、`advice`、`toast`（设置视图另有 `pauseSwitch`、`autostartSwitch`、`dataDirPath`、`migrateStatus`、`limitsSwitch`、`limitsList`、`limitApp`、`limitMinutes`、`saveLimitBtn`、`sedentarySwitch`、`sedentaryMinutes`、`saveSedentaryBtn`、`updateCheckSwitch`、`checkUpdateBtn`、`updateStatus`、`releaseLink`、`changeDataDirBtn`、`resetDataDirBtn`、`aboutDot` 等）。

设置视图（v1.2.0）：左侧 6 个分区——通用 / 采集与通知 / 提醒与限时 / 数据 / 应用管理 / 关于；顶栏只保留「设置」按钮，发现新版本时该按钮显示红点。

### 4.3 状态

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
  updateDotSeen: false,   // 本次运行进入设置后置 true；不持久化，下次启动重新判断
  limits: null,           // get_limits 返回
  dataMigrating: false,   // 数据目录迁移中，禁用迁移按钮
};
```

### 4.4 刷新

- `refresh()`：`invoke("dashboard", { range, sel, anchor })` → 渲染主面板 → 按需加载图标 → 如果已展开应用则刷新详情；若返回的 `sel` 不属于当前页非未来桶，则清空 `sel` 重新请求一次；`state.anchor` 对当前页归一为 `null`，非当前页取返回的 `anchor`。
- 翻页（`prevBtn` / `nextBtn`）、`returnBtn`、切换范围（`setRange`）都会清空 `sel` 并隐藏 tooltip；切换范围同时回到该范围当前周期（`anchor=null`）。
- `renderApps` 重建列表前后保存并恢复页面滚动位置（`window.scrollY` 和 `list.scrollTop`）。
- 图标加载完成后只就地更新 `.app-ico` 单元格，不重新构建整个列表。
- `refreshSystem()`：`invoke("system")` → 更新双环和 spark。
- `loadSettings()`：`invoke("get_settings")` → 更新暂停/自启、更新检查状态与红点、限额/久坐开关、数据目录路径；设置视图可见时同步 `get_limits()`。
- 进入设置视图时清除本次运行的设置红点（`updateDotSeen=true`），不修改设置、不写数据库；下次启动若 `has_update` 仍为 true 则再次显示红点。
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

### 4.5 时间轴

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

### 4.6 应用列表和详情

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

### 4.7 系统状态

- `cpuArc` / `memArc`：SVG `stroke-dasharray` 画环。
- `cpuNum` / `memNum`：整数百分比。
- `spark`：Canvas 画最近 60 个样本，CPU 紫色，内存蓝色。
- `sysLeft` / `sysRight`：已用/总量和本工具开销。
- `available=false` 时显示「采集未运行」。

### 4.8 通知来源和建议

- 通知来源按 count 排序，显示名称、条数、最新标题。
- 建议卡：
  - `locked`：显示「再用 N 天才能给建议」
  - 否则按 `level` 上色显示标题和正文
  - 底部显示「基于近 N 天真实记录」

### 4.9 设置、更新检查与数据目录前端行为

- **提醒与限时**：新增分区；每日应用限额卡片包含总开关（默认关）、已有限额列表（应用名、今日累计/限额、编辑/删除）与添加表单，表单校验 1–1440 整数，`get_limits` 返回限额与今日累计，保存/删除后刷新列表；久坐开关默认开、分钟数默认 60（15–240 整数），即时保存并 Toast 反馈。保存成功 Toast，非法输入字段下方行内错误；关闭限额总开关不触发通知但保留配置。
- **关于 / 更新检查**：显示版本 1.2.0、自动检查开关、立即检查按钮、状态（检查中 / 已是最新版本 / 发现新版本 vX.Y.Z +「查看更新」/ 检查失败原因）、第 4 行「GitHub 项目」（小字说明后行内中性色链接 `github.com/drizz1ely/ScreenTime`，点击调用 `open_project_page` 用系统默认浏览器打开）与隐私文案「仅更新检查联网」；「查看更新」调用 `open_release_page` 用系统浏览器打开；隐私说明不写「不联网」。
- **数据目录迁移**：数据分区显示当前路径（保留可选中文本）、「更改目录…」「恢复默认目录」「打开数据目录」；路径为默认根时「恢复默认目录」禁用或隐藏；迁移前校验并提示错误，迁移中按钮禁用并显示「正在迁移数据…」，成功后更新路径并 Toast，失败保留原路径并显示原因；不重载窗口、不重启应用。启动坏指针场景走原生错误对话框（`MessageBoxW`）后退出，不进入面板。
- **设置红点**：发现新版本时顶栏设置按钮显示 `--danger` 红点；进入设置后清除本次运行红点；下次启动仍未升级则再次显示。
- **窗口宽度**：默认 1000×860，最小 960×620；960–1440 宽度自适应，<980px 双列退化为单列。

## 5. 托盘、窗口、单实例、自启

### 5.1 托盘菜单

| 项 | 行为 |
| --- | --- |
| 今日 `x 小时 y 分` | 信息行，5 秒更新 |
| `CPU x% · 内存 y%` | 信息行，5 秒更新 |
| 打开面板 | `show_panel()` |
| 暂停采集 / 恢复采集 | 切换 `paused` 并写 settings |
| 开机自启：开 / 关 | 写/删 HKCU Run |
| 发现新版本 vX.Y.Z（v1.2.0，仅有更新时显示） | 用系统默认浏览器打开 Release 页面；升级前持续显示 |
| 退出 | `app.exit(0)` |

- 左键单击托盘：显示并聚焦面板。
- 关闭窗口：`prevent_close()` + `hide()`，同时调用 `Webview::hide()`；WebView2 的 `visibilitychange` 会让前端停止轮询。
- 托盘图标使用 32px PNG 内嵌。

### 5.2 单实例和 CLI

- `tauri-plugin-single-instance` 保证只运行一个实例。
- 第二次启动：
  - 带 `--uninstall-cleanup` → 执行卸载清理并退出（带 `--keep-data` 时保留数据）。
  - 带 `--autostart` → 忽略（避免开机时重复弹面板）。
  - 其他参数（包括 `--panel`）→ `show_panel()`。
- CLI 分支在 Tauri 启动前：
  - `--install-shortcuts`：创建桌面快捷方式，退出。
  - `--uninstall-cleanup [--keep-data]`：清理快捷方式/自启/AUMID 注册；不带 `--keep-data` 时额外删除当前数据根（默认或自定义）、数据目录指针与缓存；带 `--keep-data` 时保留当前数据根、指针与 WebView2 缓存，退出。
- `--autostart`：Tauri 正常启动，但 `show_requested=false`，保持隐藏。
- `--panel`：无特殊分支，作为普通启动参数处理；如果已有实例则转发唤起。

### 5.3 白屏修复（关键）

**问题**：窗口配置 `visible:false`，但 `.setup()` 里立刻 `show_panel()`。此时 WebView2 页面尚未加载/绘制，Windows 先显示白色空白客户区；某些时序下 WebView2 会一直不完成首帧，表现为长时间白屏。

**错误做法**：

- 在 `.setup()` 里直接 `show()`。
- 在 `PageLoadEvent` 回调里同步 `ShowWindow`。
- 在首次显示时做最小化/还原强制置前。

**正确时序**：

1. 窗口保持隐藏。
2. 正常启动时 `show_requested=true`；`--autostart` 时 false。
3. 监听主 WebView 的 `PageLoadEvent::Finished`：只记录日志并启动约 2 秒兜底定时器（`schedule_initial_fallback`），不在此设置 `ui_ready`。
4. 前端 `DOMContentLoaded` 时强制发起首次 `dashboard` + `get_settings`（即使 `document.hidden` 为 true），两者都完成后调用 IPC `ui_ready`。
5. Rust `ui_ready` → `mark_ui_ready()`：先等约 150ms 让 WebView2 提交首帧，再设置 `ui_ready=true`；如果 `show_requested` 为 true：
   - 设置 `window_shown=true`；
   - 通过 `app.run_on_main_thread` 回到主线程；
   - 调用 `show_panel_now(w, initial=true)`。
   - 若页面加载后约 2 秒仍未收到 `ui_ready`（前端异常兜底），`schedule_initial_fallback` 也会调用 `mark_ui_ready()` 显示窗口。
6. 首次显示使用 `force_foreground_initial`：`ShowWindow(SW_RESTORE)` + `BringWindowToTop` + `SetForegroundWindow` + `SetFocus`，不做最小化/还原。
   - **不要合成 Alt 键**。`keybd_event(VK_MENU)` 会在部分系统上让 WebView2 的输入/IPC 一直挂起，表现为主线程定时器不执行、滚轮必须点击后才工作。
7. 先调用 `Webview::show()` 把 WebView2 控制器设为可见，再调用 `Webview::set_focus()`，把键盘焦点从顶层窗口转移到 WebView2 文档。只调用 `WebviewWindow::set_focus()` 只聚焦原生窗口，滚轮和键盘会被顶层窗口吞掉。
8. 前端不再依赖 `Webview::show()` 触发 `document.hidden` 变化来开始首次加载：启动时强制加载一次并在数据就绪后上报 `ui_ready`；窗口显示后 `visibilitychange`（若触发）继续承担恢复轮询与刷新。
9. 托盘/二次启动调用 `show_panel()`：
   - 如果 `ui_ready=false`，只置 `show_requested=true`，不显示；
   - 如果已 ready，才显示；
   - 后续显示可使用 `force_foreground` 的最小化/还原兜底，然后同样执行 `Webview::show()` 和 `Webview::set_focus()`。

**为什么延迟 60ms + run_on_main_thread**：

- 不能在 WebView2 的 page-load 回调里同步调用 `ShowWindow`，会重入控制器，可能永久白屏。
- 60ms 让回调先返回，事件循环处理显示消息。
- 首次显示不做 minimize/restore，避免首帧被破坏。

### 5.4 开机自启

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
- 设置持久化：`set_autostart(enabled)` 同步写 `settings.autostart`（`1`/`0`），用于区分“用户显式关闭”与“从未选择”。

v1.2.0 首次启动默认自启（仅安装版全新安装）：

- 启动流程在数据根解析、数据库打开与 schema 迁移完成后、托盘/窗口显示前调用 `maybe_enable_autostart_first_launch()`；满足以下**全部**条件才自动开启并写 `settings.autostart=1`：
  1. `settings` 中不存在 `autostart` 键（从未保存过用户选择）；
  2. 当前数据根是全新数据（数据库无既有 `usage_minute` / `active_minute` / `sessions` / `notifications` 记录，且迁移未发生）；
  3. 运行中的 exe 属于安装版（位于安装目录并匹配安装版标记/卸载注册表项，而不是便携目录/便携版）。
- 升级用户（已有历史数据或已有 `autostart` 键）保持既有 Run 状态与设置，不自动开启；显式关闭过（`autostart=0`）的用户永不自动开启；便携版即使全新也不自动开启（仍可在设置/托盘手动开启，写入当前 exe 路径）。
- 自动开启只执行一次 `enable()` 并写 `autostart=1`；失败（如注册表不可写）只写日志，不影响启动。

### 5.5 Windows 通知与 AUMID 注册

- 新增依赖 `tauri-plugin-notification = "2"`：在 `main.rs` 构建 Tauri 应用时注册插件（`.plugin(tauri_plugin_notification::init())`）；仅使用 Rust 侧 `NotificationExt`（`app.notification().builder().title(..).body(..).show()`），不向前端暴露 JS 通知能力，不修改 CSP。
- 启动时在 HKCU 注册应用通知标识（无需管理员）：
  - 注册表：`HKCU\Software\Classes\AppUserModelId\com.liyi.screentime`
  - `DisplayName`（REG_SZ）＝「屏幕使用时间」
  - `IconUri`（REG_SZ）＝当前 `ScreenTime.exe` 路径（使用应用图标）
- 每次启动可幂等重写该键；`--uninstall-cleanup`（无论是否 `--keep-data`）删除该注册表项；NSIS 兜底同样清理。卸载保留数据时数据根仍保留，但程序通知标识随卸载移除，重装后启动重新注册。
- 通知使用 Tauri `identifier: com.liyi.screentime` 作为应用 ID（非 `target/debug|release` 运行态）。发送失败只写本机日志，不弹错误、不影响采集。
- 仅用于本机提醒（每日应用限额、久坐提醒），不用于营销或后台推送。
- `src-tauri/capabilities` 不需要开放通知权限给前端；CSP 不因通知改变。

### 5.6 更新检查

- 设置键 `settings.update_check`，默认 `1`（开）；关闭后停止定时检查、清除红点与托盘「发现新版本」项；重新开启会尽快执行一次检查。
- 定时线程：应用启动约 10 秒后首次检查，此后每 24 小时一次；`--autostart` 静默启动同样适用。手动「立即检查」可随时触发（与定时检查互斥，同一时间只跑一次请求）。
- 网络实现：使用现有 `windows-sys` 的 WinHTTP API（feature `Win32_Networking_WinHttp`：`WinHttpOpen` / `WinHttpConnect` / `WinHttpOpenRequest` / `WinHttpSendRequest` / `WinHttpReceiveResponse` / `WinHttpReadData` 等，HTTPS 请求，设置连接与读写超时）；不新增 HTTP 客户端 crate。响应体用 `serde_json` 解析。
- 请求：
  - `GET https://api.github.com/repos/drizz1ely/ScreenTime/releases/latest`
  - 请求头 `User-Agent: ScreenTime/<当前版本>`（GitHub API 要求）、`Accept: application/vnd.github+json`
  - 不发送任何账号、设备标识、使用数据或查询参数。
- 响应处理：
  - 解析 `tag_name`、`html_url`、`draft`、`prerelease`；只接受 `draft=false` 且 `prerelease=false` 的正式发布。
  - 版本比较：`tag_name` 去掉可选前缀 `v` 后按 `major.minor.patch` 数字逐段比较（忽略预发布后缀；无法解析视为失败）；严格大于当前版本才算 `has_update`。
  - 自动检查失败（断网、超时、非 200、解析失败）静默处理，保留上次成功状态与检查时间；手动检查失败在「关于」分区显示 `last_error`。
  - 成功更新 `Shared.update`（`has_update`、`latest_version`、`release_url`、`last_checked`、`last_error=null`），并刷新托盘菜单项。
- 提示与动作：
  - 有更新：顶栏设置按钮显示 `--danger` 红点（本次运行首次进入设置后清除，下次启动仍未升级则重新显示）；托盘出现「发现新版本 vX.Y.Z」项并持续到升级。
  - 点击托盘项或「关于」中的 Release 链接调用 `open_release_page`，用 `ShellExecuteW` 在系统默认浏览器打开 `release_url`（无有效 `release_url` 时打开仓库 `releases/latest` 页面）；不在应用内嵌浏览器。
  - 永不自动下载、永不自动安装、不改写安装目录或数据库。

## 6. 图标与资源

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

## 7. 构建与发布

### 7.1 环境

- Rust stable MSVC
- Visual Studio 2022 Build Tools（Desktop development with C++ + Windows SDK）
- Node.js（仅 Tauri CLI）
- WebView2 Runtime

### 7.2 命令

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

### 7.3 产物

```text
src-tauri\target\release\ScreenTime.exe
src-tauri\target\release\bundle\nsis\ScreenTime_1.2.0_x64-setup.exe
```

### 7.4 可选网络镜像

如果构建时因网络无法下载 NSIS/WebView2 工具，可设置：

```powershell
$env:TAURI_BUNDLER_TOOLS_GITHUB_MIRROR = "https://gh-proxy.com/"
```

这是构建环境选项，不是应用运行时依赖。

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
| 窗口默认尺寸 | 1000×860（最小 960×620） |
| 默认自启 | 仅全新安装版首次启动 |
| 更新检查首次延迟 | 10 秒 |
| 更新检查周期 | 24 小时 |
| 更新 API | GitHub Releases latest（匿名 GET） |
| 应用限额 | 1–1440 分钟，总开关默认关 |
| 限额重复提醒 | 首次超限后每再累计 30 分钟 |
| 久坐提醒 | 默认开；默认 60 分钟，范围 15–240 |

## 附录 B：关键路径

```text
安装目录（默认）    %LOCALAPPDATA%\ScreenTime
数据目录（默认）    %LOCALAPPDATA%\ScreenTimeData
数据目录指针        HKCU\Software\ScreenTime\DataDir（REG_SZ）
自定义数据根        <DataDir>（内部布局同默认数据根）
数据库              <data_root>\screentime.db（默认 %LOCALAPPDATA%\ScreenTimeData\screentime.db）
图标缓存            <data_root>\icons
日志                <data_root>\logs\app.log
通知临时副本        <data_root>\tmp\wpn_copy.db
迁移前备份          <data_root>\backups\pre-v2-*.db / pre-v3-*.db
WebView2 本地缓存   %LOCALAPPDATA%\com.liyi.screentime
WebView2 漫游缓存   %APPDATA%\com.liyi.screentime
自启注册表          HKCU\Software\Microsoft\Windows\CurrentVersion\Run\ScreenTime
通知 AUMID 注册     HKCU\Software\Classes\AppUserModelId\com.liyi.screentime
更新检查            https://api.github.com/repos/drizz1ely/ScreenTime/releases/latest
安装包              src-tauri\target\release\bundle\nsis\ScreenTime_1.2.0_x64-setup.exe
```
