# ScreenTime 完整设计方案

> 版本：1.2.0  
> 更新日期：2026-12-30  
> 状态：v1.2.0 已发布（自动化测试见 §23.9；人工验收未执行项见 §23.9.1）  
> 代码基线：GitHub 仓库中的 `ScreenTime` 源码（分支 `feat/v1.2.0`，基于 `main` 的 v1.1.1 `9307aaa`）  
> 目的：把目标版本描述到可以交给另一个工程 Agent，从空目录复刻出行为一致的 Windows 应用。  
> 补充：v1.0.2 的 schema、线程模型、IPC 与验收增补见文末第 20 节；v1.1.0 的日历范围/翻页与 UI 增补见第 21 节；v1.1.1 的安装/卸载修复见第 22 节；v1.2.0 的更新检查/应用限额/久坐提醒/数据目录迁移等增补见第 23 节；UI 视觉与交互基线见仓库根目录 `DESIGN.md`。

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
5. 不依赖云端，不上传数据，不要求登录；唯一联网为默认开启且可关闭的匿名版本更新检查。
6. 支持每日应用限额与久坐提醒（仅 Windows 通知，不阻断应用）、自定义数据目录无缝迁移；新安装的安装版首次启动默认开启开机自启。

### 1.2 非目标

当前版本明确不做：

- 跨设备同步、账号体系
- 网站/域名级别的浏览统计
- 键盘输入、窗口内容、网页内容记录
- 家长控制、应用封禁、强制锁屏（应用限额只提醒，不关闭或阻止应用）
- 单窗口维度的统计（同一进程名合并）
- 自动下载/静默安装更新的自动更新器（v1.2.0 只做版本更新检查）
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
- 设置 6 分区（通用 → 采集与通知 → 提醒与限时 → 数据 → 应用管理 → 关于）；默认窗口 1000×860
- 关闭窗口后托盘仍采集；托盘菜单可用
- 新安装版首次启动默认开启开机自启并写入 HKCU Run；升级、显式关闭过和便携版不自动开启
- 每日应用限额与久坐提醒按设定触发 Windows 通知，不阻断应用；更新检查默认开启且可关闭，发现新版本只提示不自动下载安装
- 自定义数据目录可无缝迁移且失败保留原目录；v2→v3 迁移前自动备份
- 卸载后进程、端口、快捷方式、开始菜单、自启项、数据目录（含自定义目录与指针）、WebView2 缓存、卸载项、安装目录全部为 0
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
- 右键菜单：今日时长、CPU/内存、打开面板、暂停/恢复、开机自启、退出；发现新版本时增加「发现新版本 vX.Y.Z」项（点击用系统默认浏览器打开 Release 页面，升级前一直保留；见 §23.3）。
- 关闭窗口：隐藏，不退出。
- 再次启动：单实例转发，只唤起已有面板。
- `--autostart`：静默启动，不显示面板。
- `--install-shortcuts`：安装时创建桌面快捷方式后退出。
- `--uninstall-cleanup [--keep-data]`：卸载时清理快捷方式/自启/通知 AUMID 注册；未带 `--keep-data` 时同时删除当前数据根（默认或自定义）、数据目录指针与 WebView2 缓存；带 `--keep-data` 时保留当前数据根、指针与 WebView2 缓存。
- `--panel`：兼容参数；转发到已有实例时唤起面板。

### 2.4 安装与卸载

- NSIS，currentUser，无需管理员。
- 默认目录 `%LOCALAPPDATA%\ScreenTime`，安装向导允许改目录。
- 桌面快捷方式名称固定为中文「屏幕使用时间.lnk」；安装完成页「创建桌面快捷方式」复选框未勾选时不得创建桌面快捷方式，勾选时只创建中文快捷方式，不得残留英文 `ScreenTime.lnk`。
- 静默/被动安装（无完成页）默认创建中文桌面快捷方式，传 `/NS` 时不创建快捷方式；`/UPDATE` 保留已有快捷方式。
- 卸载顺序：停进程（含 WebView2 子进程）→ 清快捷方式/自启/通知 AUMID 注册 → 勾选「删除应用程序数据」时删当前数据根（默认或自定义目录）、数据目录指针与缓存 → 删安装目录（含 `LICENSE`）和卸载项；未勾选时保留当前数据目录、注册表指针与 WebView2 缓存。
- 卸载后重装是全新数据；覆盖安装保留历史数据。从含旧卸载器的版本升级时，安装向导默认选择「请勿卸载」，避免旧卸载器误删历史数据。

### 2.5 提醒与限时

- 设置新增「提醒与限时」分区（位于「采集与通知」与「数据」之间）。
- 每日应用限额：
  - 总开关 `limits_enabled` 默认关；可为单个应用设置每日分钟数（整数 1–1440）。
  - 仅按当日前台使用时长（`usage_minute.fg`，经规则读时映射）累计，跨天重置；仅 Windows 通知，不阻止或关闭应用。
  - 首次超过限额立即通知；同一应用此后每再累计 30 分钟重复通知一次。
  - 启动时从数据库恢复当日累计；已越过的阈值不重复通知。
- 久坐提醒：
  - 开关 `sedentary_enabled` 默认开；分钟数 `sedentary_minutes` 默认 60，范围 15–240 整数。
  - 连续活跃使用达到阈值时通知并重新计时循环；空闲满 5 分钟、锁屏、休眠/唤醒或暂停采集时重置为 0。
  - 不持久化，重启后从 0 开始。

### 2.6 更新检查

- 默认开启（`update_check` 默认 1），可在设置关闭；启动约 10 秒后首次检查，此后每 24 小时一次。
- 匿名 GET `https://api.github.com/repos/drizz1ely/ScreenTime/releases/latest`，请求头 `User-Agent: ScreenTime/<version>` 与 `Accept: application/vnd.github+json`；不携带设备标识、不上传使用数据。
- 只接受正式、非 draft、非 prerelease 的更高版本；不自动下载或安装。
- 自动检查失败静默；手动「立即检查」失败显示错误。
- 发现新版本：顶栏设置按钮显示红点（进入设置后清除本次运行红点，下次启动仍未升级则再次显示）；托盘增加「发现新版本 vX.Y.Z」项（持续到升级，点击用系统浏览器打开 Release 页面）。
- 「设置 → 关于」显示当前版本、自动检查开关、立即检查、状态与 Release 链接；隐私文案「仅更新检查联网」。

### 2.7 数据目录迁移

- 默认数据根 `%LOCALAPPDATA%\ScreenTimeData`；可在「设置 → 数据」点「更改目录…」选择新目录，或「恢复默认目录」迁回默认目录。
- 用户选择的目录直接作为数据根（内部布局不变：`screentime.db`、`backups/`、`icons/`、`logs/`、`tmp/`）。
- 迁移无需重启应用：校验目标为空或不存在（自动创建）→ 暂停写入 → `VACUUM INTO` 一致性快照到目标根 → 复制 `backups/logs/icons/tmp` → 校验完整性与行数 → 切换注册表指针并重开写连接 → 恢复写入 → 删除旧目录（被锁残留通过清理标记下次启动重试）。
- 拒绝同一目录、当前目录的父/子目录嵌套或非空目录；指针或连接切换前失败则清理目标并保留旧目录与旧连接。
- 注册表指针 `HKCU\Software\ScreenTime` 值 `DataDir`（REG_SZ，完整路径）；安装版与便携版共用。启动时若指针目录不可用或数据库无法打开，弹中文原生 `MessageBoxW` 错误对话框后退出，保留指针，不静默回退默认目录。

### 2.8 窗口与首次启动自启

- 默认窗口宽度 `1000`（高 `860`、最小 `960×620` 不变）。
- 新安装的安装版首次启动默认开启开机自启：仅当无既有数据、存在安装版标记（已安装到卸载注册表项/安装目录）且 `autostart` 设置不存在时，写入 HKCU Run 并写 `autostart=1`；升级用户、显式关闭过（`autostart=0`）与便携版保持原状态/不自动开启。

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
| tauri-plugin-dialog | 2（原生文件/目录对话框与确认框） |
| tauri-plugin-notification | 2（v1.2.0 新增，Rust 侧 `NotificationExt` 发送 Windows 原生通知） |
| rusqlite | 0.32，`bundled` |
| windows-sys | 0.52（v1.2.0 增加 `Win32_Networking_WinHttp` feature，用于更新检查） |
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

### 3.3 release profile

```toml
[profile.release]
opt-level = "s"
lto = true
codegen-units = 1
strip = true
panic = "abort"
```

目标：减小单文件体积；v1.1.1 发布 exe 约 4.9 MB，NSIS 安装包约 1.82 MB。v1.2.0 新增 `tauri-plugin-notification` 与 WinHTTP 后，release exe 约 5.42 MB，NSIS 安装包约 2.08 MB。

### 3.4 tauri.conf.json 关键字段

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

### 3.5 前端约束

- `ui/index.html`、`ui/style.css`、`ui/app.js`、`ui/theme-init.js` 四文件。
- 不使用 React/Vue/Vite，不使用 CDN。
- 通过 `window.__TAURI__.core.invoke` 调用 IPC。
- CSS 使用自定义属性和 `prefers-color-scheme`；`theme-init.js` 在 CSS 前读取缓存主题避免闪烁。
- Canvas 手绘 60 秒曲线和应用详情图。
- 不引入 JS 通知插件能力或前端网络请求；通知与更新检查都由 Rust 侧发起。

---

## 4. 总体架构

### 4.1 数据流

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

### 4.2 线程模型

| 线程 | 入口 | 周期 | 职责 |
| --- | --- | --- | --- |
| 主线程 | Tauri event loop | 事件驱动 | 窗口、托盘、IPC、单实例 |
| 采集线程 | `collector::spawn` | 1 秒 | 前台/后台/空闲/CPU/内存写库；每日限额累计与久坐计时判断 |
| 通知线程 | `notifier::spawn` | 首轮 2 秒，之后 3 秒 | 源库指纹变化时才复制并解析系统通知库 |
| 更新检查线程 | `update::spawn` | 启动约 10 秒后首次，此后每 24 小时 | 匿名检查 GitHub Releases 最新版本，更新内存状态与托盘项；手动检查另行触发 |
| 托盘更新线程 | `spawn_tray_updater` | 5 秒 | 更新托盘今日时长和 CPU/内存 |
| WebView 前端 | `app.js` | 面板可见时主数据 5 秒、系统 2 秒 | 渲染面板与设置；隐藏时停止轮询 |

v1.0.2 起数据库写操作由独立 writer 线程经 `mpsc` 通道串行执行（采集 Batch 每 2 秒或 200 条、通知、设置、规则、分类、保留期清理）；读侧使用只读连接（WAL 并发读），不再共享 `Mutex<Connection>`。采集线程事件驱动（WinEvent + 会话/电源消息 + 1 秒 tick 对账），心跳落 `heartbeat` 表。CPU/内存快照用 `Mutex<SysSnapshot>`，页面状态用原子变量。详见第 20 节。

v1.2.0 增补：writer 通道还串行处理 `app_limits` 写入、限额/久坐相关设置，以及「暂停写入 → 数据目录迁移 → 重开写连接 → 恢复写入」迁移命令（见 §23.6）；更新检查线程只读网络并写内存状态与托盘菜单，不触碰数据库写连接；限额与久坐通知由采集线程/阈值判断触发 Rust 侧通知插件发送。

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

### 4.4 模块职责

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

---

## 5. 数据存储

### 5.1 路径

数据根默认位于 `%LOCALAPPDATA%\ScreenTimeData`，可通过用户级注册表指针改为自选目录；无论默认还是自定义，目录内部布局一致：

```text
<data_root>\
  screentime.db
  screentime.db-wal
  screentime.db-shm
  backups\
  icons\
  logs\app.log
  tmp\wpn_copy.db
```

注册表指针（v1.2.0）：

```text
HKCU\Software\ScreenTime
  DataDir = <完整路径>   ; REG_SZ
```

- 未设置 `DataDir` 或为空时使用默认根 `%LOCALAPPDATA%\ScreenTimeData`。
- 指针存在但目标目录不可用或数据库无法打开时，启动阶段弹中文原生 `MessageBoxW` 错误对话框后退出；保留指针，不静默回退默认目录（见 §23.6）。
- 安装版与便携版共用同一指针与数据根；「更改目录…」和「恢复默认目录」都通过同一套无重启迁移流程切换。
- 卸载未勾选「删除应用程序数据」时保留当前数据根与指针；勾选删除或 `/DELETEAPPDATA` 时删除当前数据根（默认或自定义）并清除指针。

WebView2 数据目录（由 Tauri/WebView2 管理，路径固定不受数据目录迁移影响）：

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
Connection::open(paths::db_path(&data_root))?;
conn.busy_timeout(Duration::from_secs(5))?;
pragma journal_mode = WAL;
pragma synchronous = NORMAL;
conn.execute_batch(SCHEMA)?;
```

数据库路径随当前数据根解析；写连接由 writer 独占，迁移时先暂停并关闭写连接，完成切换后在新数据根重开。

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

-- v1.2.0（schema v3）
CREATE TABLE IF NOT EXISTS app_limits(
  app           TEXT PRIMARY KEY,              -- 规范化小写 exe 名
  daily_minutes INTEGER NOT NULL CHECK(daily_minutes BETWEEN 1 AND 1440)
);
```

说明：

- `settings` 用于 `paused`（启动时恢复暂停状态）、`title_capture`、`notif_paused`、`retention_days`、`autostart`、`theme`（`system/light/dark`），以及 v1.2.0 新增 `update_check`（默认 `1`）、`limits_enabled`（默认 `0`）、`sedentary_enabled`（默认 `1`）、`sedentary_minutes`（默认 `60`）。`autostart` 记录最近一次用户/首次启动选择，实际是否自启仍以 HKCU Run 为准。
- `state` 用于待重试清理标记等内部状态（如迁移后旧目录未删净时的 `pending_cleanup_old_root`）；`heartbeat` 自 v1.0.2 起由 writer 在启动/flush/退出时写入 `ts/pid/epoch`。
- v1.0.2（schema v2，`PRAGMA user_version=2`）新增 `sessions`、`categories`、`app_rules` 与 `app_meta.merged_into`，并支持保留期清理；完整定义与迁移方式见第 20.1 节。
- v1.2.0 提升为 schema v3（`PRAGMA user_version=3`）：新增 `app_limits`。v2→v3 迁移前先 `VACUUM INTO` 备份到当前数据根 `backups/pre-v3-*.db`，再建表并更新 `user_version`；v1→v2 仍按 `pre-v2-*.db` 备份，旧数据全部保留（见 §23.8）。

### 5.4 写入规则

- `usage_minute`：`INSERT ... ON CONFLICT(ts, app) DO UPDATE SET fg=fg+excluded.fg, bg=bg+excluded.bg, opens=opens+excluded.opens`
- `active_minute`：同样累加 `seconds`。
- `app_meta`：首次写入 display/exe/category/first_seen/last_seen；冲突时只更新 `last_seen` 和 `exe`。
- `app_limits`：按 `app` upsert `daily_minutes`；删除按 `app`。读写都经 writer/只读连接，不从前端直连数据库。
- 采集线程每 2 秒提交一次事务；跨天时先 flush 再重置累加器与当日限额累计基准。
- 数据目录迁移期间 writer 暂停接收/执行写事务，迁移完成在新数据根重开连接后恢复；写失败只记日志，不阻塞采集循环。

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

### 5.7 数据目录指针与迁移（v1.2.0）

- 指针读写：启动时读 `HKCU\Software\ScreenTime\DataDir`；迁移成功后写入新根路径；「恢复默认目录」迁回默认根后删除该值。
- 迁移步骤概要：校验目标（允许不存在或空目录并自动创建；拒绝同目录、父子嵌套、非空目录）→ 经 writer 通道暂停写入 → 在目标根用 `VACUUM INTO` 生成 `screentime.db` 快照 → 复制 `backups/`、`logs/`、`icons/`、`tmp/` → 校验数据库完整性、`user_version` 与关键表行数 → 写指针 → 关闭旧连接并重开新连接 → 恢复写入 → 删除旧目录（被锁残留写清理标记，下次启动重试）。
- 指针/连接切换前任何失败：清理已写入的目标目录并保留旧数据根与旧连接；迁移过程中不重启应用。
- 详细行为与失败处理见 §23.6。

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
  6. 从数据库加载新一天的 `today_apps`；
  7. 重置每日应用限额的当日累计与已触发阈值（见 §6.8），久坐计时按连续使用规则继续或重置（见 §6.9）。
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

### 6.8 每日应用限额（v1.2.0）

配置与存储：

- 总开关 `settings.limits_enabled`，默认 `0`（关）。
- 应用限额存 `app_limits(app, daily_minutes)`；`app` 为规范化小写 exe 名（缺 `.exe` 自动补全），`daily_minutes` 为 1–1440 整数。重复添加同一应用时更新分钟数。
- 限额仅对已启用开关后生效；关闭总开关保留规则与今日累计但不发通知。

累计与阈值口径：

- 只统计前台使用时长（`usage_minute.fg`），不含后台 `bg`；规则读时映射与仪表盘一致（`ignore` 不统计，`merge` 归并到目标应用，`rename`/`category` 只影响展示名/分类，不改变应用键）。
- 按自然日累计，跨天清零；同一应用按累计分钟数设置递增阈值：首次超过限额（累计 > `daily_minutes × 60` 秒）立刻通知 1 次，此后每再累计 30 分钟（即依次越过 `daily_minutes + 30k` 分钟，`k = 1, 2, …`）再通知 1 次；不同应用各自独立计数。
- 启动时从数据库恢复今日各应用累计并换算“下一个尚未越过的阈值”；已经越过的阈值不补发通知。总开关从关到开、规则变更或修改限额分钟数后同样以当前累计为基准，仅对之后新越过的阈值通知。
- 阈值判断由采集线程按 1 秒 tick 的 `dt` 驱动（并参考 `usage_minute.fg` 的落库累计，避免重启/跨天丢失）；发送通知走 Rust 侧 `tauri-plugin-notification`，不经过前端。
- 通知内容：标题「应用使用限额提醒」，正文包含映射后的应用显示名、当日累计前台时长与设定限额；仅发 Windows 原生通知，**不关闭、不阻止、不锁定应用**。通知发送失败只写日志。

### 6.9 久坐提醒（v1.2.0）

配置：

- `settings.sedentary_enabled` 默认 `1`（开）；`settings.sedentary_minutes` 默认 `60`，合法范围 15–240 整数（越界/非法拒绝保存并回退合法值）。

计时语义：

- 维护连续活跃使用计时器，仅在用户活跃使用电脑时累加（与采集活跃口径一致）。
- 以下任一情况将计时器重置为 0：键鼠空闲满 5 分钟（`idle_ms ≥ 300_000`）、锁屏、进入休眠/睡眠、系统唤醒、暂停采集（`paused=true`）、修改久坐分钟数或重新开启久坐提醒。
- 达到 `sedentary_minutes` 阈值时发送一次 Windows 原生通知（标题「久坐提醒」，正文提示已连续使用 N 分钟并建议起身活动），随后计时器重新从 0 开始下一轮；不依赖跨天清零。
- 计时器只保存在内存中，不写入数据库或设置；应用重启后从 0 开始。
- 发送失败只写日志，不影响采集；不阻断、不锁屏。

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

1. 复制 `wpndatabase.db` 到 `<data_root>\tmp\wpn_copy.db`（默认数据根为 `%LOCALAPPDATA%\ScreenTimeData`）；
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

---

## 11. 前端设计

### 11.1 文件和约束

- `ui/index.html`：结构
- `ui/style.css`：样式
- `ui/app.js`：状态、IPC、渲染、Canvas
- `ui/theme-init.js`：在 CSS 前读取缓存主题，避免启动闪烁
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

`statusLine`、`settingsBtn`（含红点子元素 `settingsDot`）、`rangeSeg`、`rangeLabel`、`heroValue`、`heroSub`、`periodCaption`、`returnBtn`、`timelineHint`、`prevBtn`、`nextBtn`、`timelineChart`、`yAxis`、`xAxis`、`bars`、`barTooltip`、`metrics`、`appsHint`、`appList`、`cpuArc`、`memArc`、`cpuNum`、`memNum`、`spark`、`notifSources`、`advice`、`toast`（设置视图另有 `pauseSwitch`、`autostartSwitch`、`dataDirPath`、`migrateStatus`、`limitsSwitch`、`limitsList`、`limitApp`、`limitMinutes`、`saveLimitBtn`、`sedentarySwitch`、`sedentaryMinutes`、`saveSedentaryBtn`、`updateCheckSwitch`、`checkUpdateBtn`、`updateStatus`、`releaseLink`、`changeDataDirBtn`、`resetDataDirBtn`、`aboutDot` 等）。

设置视图（v1.2.0）：左侧 6 个分区——通用 / 采集与通知 / 提醒与限时 / 数据 / 应用管理 / 关于；顶栏只保留「设置」按钮，发现新版本时该按钮显示红点。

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
  updateDotSeen: false,   // 本次运行进入设置后置 true；不持久化，下次启动重新判断
  limits: null,           // get_limits 返回
  dataMigrating: false,   // 数据目录迁移中，禁用迁移按钮
};
```

### 11.4 刷新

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
- 完整 UI tokens、布局与状态以 `DESIGN.md` v1.2 为准。

### 11.10 v1.2.0 新增前端行为

- **提醒与限时**：新增分区；每日应用限额总开关默认关，表单校验 1–1440 整数并展示今日累计/限额与删除/编辑；久坐开关默认开、分钟数默认 60（15–240 整数）。保存成功 Toast，非法输入字段下方行内错误；关闭限额总开关不触发通知但保留配置。
- **关于 / 更新检查**：显示版本 1.2.0、自动检查开关、立即检查按钮、状态（检查中 / 已是最新版本 / 发现新版本 vX.Y.Z +「查看更新」/ 检查失败原因）、第 4 行「GitHub 项目」（小字说明后行内中性色链接 `github.com/drizz1ely/ScreenTime`，点击调用 `open_project_page` 用系统默认浏览器打开）与隐私文案「仅更新检查联网」；「查看更新」调用 `open_release_page` 用系统浏览器打开；隐私说明不写「不联网」。
- **数据目录迁移**：数据分区显示当前路径（保留可选中文本）、「更改目录…」「恢复默认目录」「打开数据目录」；迁移前校验并提示错误，迁移中按钮禁用并显示「正在迁移数据…」，成功后更新路径并 Toast，失败保留原路径并显示原因；不重载窗口、不重启应用。
- **设置红点**：发现新版本时顶栏设置按钮显示 `--danger` 红点；进入设置后清除本次运行红点；下次启动仍未升级则再次显示。
- **窗口宽度**：默认 1000×860，最小 960×620；960–1440 宽度自适应，<980px 双列退化为单列。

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
| 发现新版本 vX.Y.Z（v1.2.0，仅有更新时显示） | 用系统默认浏览器打开 Release 页面；升级前持续显示 |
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
  - `--uninstall-cleanup [--keep-data]`：清理快捷方式/自启/AUMID 注册；不带 `--keep-data` 时额外删除当前数据根（默认或自定义）、数据目录指针与缓存；带 `--keep-data` 时保留当前数据根、指针与 WebView2 缓存，退出。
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
- 设置持久化：`set_autostart(enabled)` 同步写 `settings.autostart`（`1`/`0`），用于区分“用户显式关闭”与“从未选择”。

v1.2.0 首次启动默认自启（仅安装版全新安装）：

- 启动流程在数据根解析、数据库打开与 schema 迁移完成后、托盘/窗口显示前调用 `maybe_enable_autostart_first_launch()`；满足以下**全部**条件才自动开启并写 `settings.autostart=1`：
  1. `settings` 中不存在 `autostart` 键（从未保存过用户选择）；
  2. 当前数据根是全新数据（数据库无既有 `usage_minute` / `active_minute` / `sessions` / `notifications` 记录，且迁移未发生）；
  3. 运行中的 exe 属于安装版（位于安装目录并匹配安装版标记/卸载注册表项，而不是便携目录/便携版）。
- 升级用户（已有历史数据或已有 `autostart` 键）保持既有 Run 状态与设置，不自动开启；显式关闭过（`autostart=0`）的用户永不自动开启；便携版即使全新也不自动开启（仍可在设置/托盘手动开启，写入当前 exe 路径）。
- 自动开启只执行一次 `enable()` 并写 `autostart=1`；失败（如注册表不可写）只写日志，不影响启动。

### 12.5 Windows 通知与 AUMID 注册（v1.2.0）

- 新增依赖 `tauri-plugin-notification = "2"`：在 `main.rs` 构建 Tauri 应用时注册插件（`.plugin(tauri_plugin_notification::init())`）；仅使用 Rust 侧 `NotificationExt`（`app.notification().builder().title(..).body(..).show()`），不向前端暴露 JS 通知能力，不修改 CSP。
- 启动时在 HKCU 注册应用通知标识（无需管理员）：
  - 注册表：`HKCU\Software\Classes\AppUserModelId\com.liyi.screentime`
  - `DisplayName`（REG_SZ）＝「屏幕使用时间」
  - `IconUri`（REG_SZ）＝当前 `ScreenTime.exe` 路径（使用应用图标）
- 每次启动可幂等重写该键；`--uninstall-cleanup`（无论是否 `--keep-data`）删除该注册表项；NSIS 兜底同样清理。卸载保留数据时数据根仍保留，但程序通知标识随卸载移除，重装后启动重新注册。
- 通知使用 Tauri `identifier: com.liyi.screentime` 作为应用 ID（非 `target/debug|release` 运行态）。发送失败只写本机日志，不弹错误、不影响采集。
- 仅用于本机提醒（每日应用限额、久坐提醒），不用于营销或后台推送。

### 12.6 更新检查（v1.2.0）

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
    ; 通知 AUMID 注册随卸载清理（保留数据时同样移除）
    DeleteRegKey HKCU "Software\Classes\AppUserModelId\com.liyi.screentime"
    ${If} $DeleteAppDataCheckboxState = 1
      ; 勾选删除数据时同时清理默认数据根、自定义数据根与注册表指针
      ReadRegStr $0 HKCU "Software\ScreenTime" "DataDir"
      RMDir /r "$LOCALAPPDATA\ScreenTimeData"
      ${If} $0 != ""
        RMDir /r "$0"
      ${EndIf}
      DeleteRegKey HKCU "Software\ScreenTime"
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
3. 勾选时 `--uninstall-cleanup` 清快捷方式、自启、当前数据根（默认或自定义目录）、数据目录指针、AUMID 注册与 WebView2 缓存；未勾选时 `--uninstall-cleanup --keep-data` 只清快捷方式、自启与 AUMID，保留当前数据根、指针和 WebView2 缓存。
4. NSIS 再兜底删除桌面三个快捷方式与 AUMID 注册；仅勾选时由 NSIS 读取 `HKCU\Software\ScreenTime\DataDir`，兜底删除默认根、自定义数据根、数据指针与缓存目录。
5. NSIS 删除安装目录和卸载项；`NSIS_HOOK_POSTUNINSTALL` 删除 `$INSTDIR\LICENSE`、再次 `RMDir "$INSTDIR"` 并刷新图标缓存。
6. `/UPDATE` 模式跳过上述清理，沿用 Tauri 的更新语义（保留快捷方式、自启和数据）。

> v1.2.0 注意：NSIS 兜底读取注册表指针（`ReadRegStr $0 HKCU "Software\ScreenTime" "DataDir"`）后再删除自定义目录与指针；`--keep-data` 必须保留指针与自定义目录，不得删除 `HKCU\Software\ScreenTime`；便携版不经过卸载器，删除便携目录不影响数据根与指针。

### 13.4 运行中清理

`--uninstall-cleanup` 在应用运行中触发时：

- 调用 `cleanup::uninstall_running(app, keep_data)`；
- 清快捷方式/自启/AUMID 注册；
- 仅非 `--keep-data` 模式删除数据目录指针 `HKCU\Software\ScreenTime\DataDir`（必要时删除空键），并启动延迟清理脚本，目标包含当前数据根（默认或自定义）、默认 `%LOCALAPPDATA%\ScreenTimeData` 与 WebView2 缓存目录；
- `--keep-data` 模式保留当前数据根、注册表指针与 WebView2 缓存；
- `app.exit(0)`。

### 13.5 延迟清理脚本

如果数据/缓存目录因文件锁无法立即删除（仅勾选删除数据时）：

- 在 `%TEMP%` 生成 `screentime_uninstall_<pid>.cmd`；
- 脚本目标包含当前数据根（默认或自定义路径）、默认 `%LOCALAPPDATA%\ScreenTimeData` 与两个 WebView2 缓存目录；
- 该脚本：
  - 等待 2 秒；
  - 最多 20 次循环，每次删除上述目录（路径存在才删，不因单个路径为空/不存在报错）并等待 2 秒；
  - 目标目录都不存在时退出；
  - 最后删除脚本自身。
- 以 `CREATE_NO_WINDOW` 启动，不弹黑框；指针注册表在启动脚本前已删除，路径列表作为参数写入脚本。

### 13.6 卸载残留检查

`tools/verify.ps1` 检查（勾选「删除应用程序数据」或传 `/DELETEAPPDATA` 的完整卸载后所有项应为 0；未勾选时数据目录保留属预期）：

1. 进程：`ScreenTime.exe`、WebView2 子进程、Marvis 不受影响
2. 监听端口（含 9222）
3. 桌面三个快捷方式
4. 开始菜单
5. Run / StartupApproved
6. 数据目录（默认根、`HKCU\Software\ScreenTime\DataDir` 指针及其指向的自定义目录）和 WebView2 缓存
7. 临时清理脚本
8. 卸载项
9. 安装目录（含目录内 `LICENSE`、默认 C 盘、`D:\Program Files\ScreenTime`、`D:\Apps\ScreenTime`）
10. 通知 AUMID 注册表项 `HKCU\Software\Classes\AppUserModelId\com.liyi.screentime`

验收目标：所有项为 0（未勾选删除数据时，当前数据根、指针与 WebView2 缓存保留属预期）。

### 13.7 便携版

- 由 `tools/package-portable.ps1 -Version <ver>` 生成 `dist/ScreenTime_<ver>_x64-portable.zip`。
- zip 内仅包含 `ScreenTime/ScreenTime.exe` 与 `ScreenTime/LICENSE`；不含安装器、卸载器、快捷方式、README 或源码。
- 运行数据默认写入 `%LOCALAPPDATA%\ScreenTimeData`，也可通过「设置 → 数据」更改；与安装版共用同一数据目录指针、单实例锁和数据根；同一时间只运行一个实例，建议二选一使用。
- 全新便携版不自动开启开机自启；仍可手动开启（写入当前 exe 路径到 HKCU Run），移动文件夹后需重新开启。
- 删除便携目录不会删除数据根与指针。
- 移除方式：先退出托盘、关闭开机自启，再删除 `ScreenTime/` 文件夹；如需删除数据，手动删除当前数据根并删除 `HKCU\Software\ScreenTime`（或在安装版卸载时勾选删除数据）。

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

- 唯一网络请求是版本更新检查（v1.2.0）：默认开启、可在「设置 → 关于」关闭；匿名 `GET https://api.github.com/repos/drizz1ely/ScreenTime/releases/latest`，仅 `User-Agent: ScreenTime/<版本>` 与 `Accept: application/vnd.github+json`，不发送账号、设备标识、使用数据或查询参数；只读版本信息，不自动下载或安装任何内容。自动检查失败静默，手动检查失败在界面提示。
- 除更新检查外不包含任何网络请求、遥测、账号、云同步或崩溃上报；前端不发网络请求、不引入 JS 通知能力，CSP 保持收紧不变。
- 数据只保存在本机 SQLite（默认 `%LOCALAPPDATA%\ScreenTimeData`，或用户在「设置 → 数据」选择的数据根）；数据目录指针保存在 `HKCU\Software\ScreenTime\DataDir`，安装版与便携版共用。
- 只读窗口所属进程、进程名、exe 路径、系统空闲时间、CPU/内存。
- 不读取窗口标题内容、不读取键盘输入、不截屏；窗口标题采集默认关闭且需用户显式开启。
- 通知库只读复制到临时目录；不写系统库、不改通知状态。
- 限额/久坐通知使用本机 Windows 通知（AUMID 注册在 HKCU，随卸载清理）；不联网推送、不阻断应用。
- 不需要管理员权限。
- 不注入 DLL、不挂钩其他进程、不修改系统文件。
- 安装包未签名；Windows SmartScreen 可能提示。
- 安装版卸载默认保留当前数据根（默认或自定义）与 WebView2 缓存；仅在卸载确认页勾选「删除应用程序数据」或传 `/DELETEAPPDATA` 时才删除当前数据根、数据目录指针与缓存，历史数据不可恢复。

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
src-tauri\target\release\bundle\nsis\ScreenTime_1.2.0_x64-setup.exe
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
- v1.2.0 追加：
  - 默认窗口 1000×860、最小 960×620；设置 6 分区顺序正确
  - 全新安装版首次启动默认开启开机自启；升级/显式关闭/便携版不自动开启
  - v2→v3 升级前存在 `backups\pre-v3-*.db` 且历史数据完整
  - 更新检查默认开、可关闭；有更新时设置红点与托盘项正确，点击用系统浏览器打开 Release 页面；不自动下载安装
  - 每日应用限额首次超限与每 +30 分钟通知、跨天重置、启动恢复不重发；久坐提醒默认开、重置条件与循环正确；仅 Windows 通知不阻断
  - 数据目录更改/恢复默认无需重启，失败保留原目录；启动时坏指针弹中文原生对话框后退出
  - 卸载勾选删除数据时自定义数据根、指针、AUMID 与缓存全部清理；未勾选时数据根与指针保留；`tools/verify.ps1` 全 0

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
| 21 | v2→v3 迁移（v1.2.0） | 首次启动前自动 `VACUUM INTO` 到 `backups\pre-v3-*.db`；旧历史、规则、分类、设置保留；`user_version=3` 且存在 `app_limits` |
| 22 | 更新检查 | 默认开启；启动约 10 秒后及每 24 小时请求官方 latest；只接受正式非 draft/prerelease；发现更高版本时设置按钮红点 + 托盘「发现新版本 vX.Y.Z」，点击系统浏览器打开 Release；自动失败静默、手动失败提示；关闭后停止并清除提示；不自动下载安装 |
| 23 | 每日应用限额 | 默认关；总开关开后可设 1–1440 整数；仅前台 `usage_minute.fg` 且规则映射；首次超限通知、之后每再累计 30 分钟重复；跨天清零；重启从数据库恢复当日累计且不重发已过阈值；仅通知不阻断应用 |
| 24 | 久坐提醒 | 默认开、60 分钟、15–240 整数；连续活跃达到阈值通知后重新计时并循环；空闲 ≥5 分钟、锁屏、休眠/唤醒、暂停采集时重置；重启从 0 开始 |
| 25 | 数据目录迁移 | 更改到空/不存在目录：自动创建、暂停写入、快照+复制、校验、写指针、重开连接、删旧目录，无需重启且数据一致；同目录/父子嵌套/非空目录被拒绝；失败清理目标并保留旧目录与旧连接 |
| 26 | 恢复默认与坏指针 | 「恢复默认目录」迁回默认根并清除 `DataDir` 值；启动时指针目录不可用或数据库打不开：中文原生 `MessageBoxW` 提示后退出，保留指针不回退 |
| 27 | 新装默认自启 | 全新安装版首次启动写入 HKCU Run 并 `autostart=1`；升级、显式关闭 `autostart=0`、便携版保持关闭/原状态 |
| 28 | 窗口与设置布局 | 默认窗口 1000×860、最小 960×620；设置 6 分区顺序：通用 → 采集与通知 → 提醒与限时 → 数据 → 应用管理 → 关于；关于隐私文案含「仅更新检查联网」 |
| 29 | 自定义目录卸载 | 勾选删除数据或 `/DELETEAPPDATA`：删除当前数据根（含自定义）、指针、AUMID、WebView2 缓存；未勾选或 `/keep-data`：保留数据根、指针与缓存；exe 缺失时 NSIS 兜底仍能按指针删除自定义目录；`verify.ps1` 全 0 |
| 30 | 通知 AUMID | 启动时写入 `HKCU\Software\Classes\AppUserModelId\com.liyi.screentime`（DisplayName 屏幕使用时间 + IconUri）；限额/久坐通知显示正确应用名与图标；卸载后注册表项为 0 |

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
- 数据目录（默认根）: 不存在
- 数据目录指针 `HKCU\Software\ScreenTime\DataDir` 与自定义数据根: 不存在
- 通知 AUMID 注册项: 不存在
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
   - `paths.rs`：默认 `%LOCALAPPDATA%\ScreenTimeData` + `HKCU\Software\ScreenTime\DataDir` 指针解析 + icons/logs/tmp；目录校验与迁移
   - `db.rs`：5.3 schema（v3，含 `app_limits`）；WAL；busy_timeout；upsert；显示名/分类；valid_days；today_total；v2→v3 `pre-v3-*.db` 备份迁移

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
   - §10 的 v1.0.0 基础命令与 v1.2.0 新增命令（更新检查、限额/久坐、数据目录迁移）
   - §20.3 的 v1.0.2 设置/规则/分类/导出/备份/恢复命令
   - `Shared` 状态、`SysSnapshot`、`UpdateStatus` 与当前 `data_root`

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
    - 数据/缓存清理；读取 `DataDir` 指针兜底删除自定义目录与指针；卸载清理 AUMID 注册

13. **验收**
    - 16.5 + 17 全量测试
    - `tools/verify.ps1` 全 0
    - 连续两轮安装/卸载

14. **实现通知与更新检查（v1.2.0）**
    - 接入 `tauri-plugin-notification` 与启动时 AUMID 注册；限额/久坐通知发送与失败日志
    - `update.rs`：WinHTTP 匿名 GET latest、版本比较、自动/手动检查状态、托盘项、设置红点、系统浏览器打开 Release
    - 注册表/设置键默认值（`update_check=1`）

15. **实现提醒与限时（v1.2.0）**
    - 采集线程内每日限额累计（仅 `fg`、规则映射、跨天重置、启动从 DB 恢复、阈值不回补）与久坐计时（重置条件、循环、不持久化）
    - 设置页「提醒与限时」分区与 IPC 校验（1–1440、15–240）

16. **实现数据目录迁移与新装默认自启（v1.2.0）**
    - writer 迁移命令：校验 → 暂停写入 → `VACUUM INTO` + 复制 → 校验 → 写指针 → 重开连接 → 恢复 → 清理旧目录/清理标记
    - 坏指针/数据库失败的原生 `MessageBoxW` + 退出；设置页「更改目录…」「恢复默认目录」
    - 全新安装版首次启动默认自启判定（升级/显式关闭/便携版不启用）

17. **验收 v1.2.0**
    - 17.1 编号 21–30 与 16.5 追加项
    - 隔离环境（独立 `LOCALAPPDATA`、备份 HKCU 指针/Run/AUMID）验证迁移、通知、更新检查与卸载清理

---

## 19. 已知限制与后续方向

### 19.1 限制

- 同一进程名合并，无法区分同一软件的不同窗口/账号。
- 窗口标题默认不采集（显式开启后仅保存在本机，并按标题变化切分会话），不读取网页内容。
- 通知依赖 Windows WPN 数据库结构，系统大版本升级可能需要适配。
- UWP 通知只有 `UWP_FAMILY_TO_EXE` 中已核实的 family 才会计入应用列表；未映射的来源仍显示在「通知来源」。
- 仅 Windows x64。
- 安装包未签名，首次运行可能被 SmartScreen 拦截。
- 安装版卸载默认保留历史数据；仅勾选「删除应用程序数据」才会删除，且不可恢复。
- 更新检查只提示新版本，不自动下载或安装；未联网时自动检查静默失败（手动检查会提示）。
- 每日应用限额与久坐提醒只通过 Windows 通知提示，不阻止或关闭应用；久坐计时不跨重启保留。
- 没有崩溃上报。
- 数据目录迁移只支持到空目录或不存在目录，不支持合并已有数据目录；应用运行中旧目录被占用时其残留会在下次启动重试删除。
- 建议规则是启发式，不是医学或生产力结论。
- 当前不统计 GPU、磁盘、网络。

### 19.2 可扩展方向

- 周报/月报图片
- 单窗口维度
- 通知来源静音快捷入口
- 自动更新与代码签名
- 多语言 UI
- 可选云同步（默认关闭，需另行立项隐私边界）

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

## 附录 C：命令速查

```powershell
# 开发
npx tauri dev

# 发布
npx tauri build

# 静默安装到指定目录（/D 必须最后）
& ".\ScreenTime_1.2.0_x64-setup.exe" /S /D=D:\Program Files\ScreenTime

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

---

## 23. v1.2.0 增补（更新检查 / 应用限额 / 久坐提醒 / 数据目录迁移 / 新装默认自启 / 窗口宽度）

> 本章是 v1.2.0 的设计基线与验收口径。当前状态为**功能已实现并发布，自动化测试已通过；人工验收未执行项见 §23.9.1**；实际测试结果、通知插件体积基线与未执行人工验收项记录于 §23.9。历史第 20–22 节保留当时版本事实，不与本章冲突。

### 23.1 信息架构、窗口与版本

- 默认窗口尺寸改为 `width=1000`（`height=860`、`minWidth=960`、`minHeight=620` 不变），内容区在 960–1440 宽度自适应。
- 设置视图改为 6 个分区，顺序固定：**通用 → 采集与通知 → 提醒与限时 → 数据 → 应用管理 → 关于**。
- 顶栏只保留「设置」按钮；发现新版本时该按钮显示红色小圆点（`--danger`）。
- 「设置 → 关于」显示版本号 1.2.0、更新检查控件与状态、Release 链接与隐私说明；隐私文案统一为「仅更新检查联网」，不再写「不联网」或「不引入联网链接」。
- CSP 保持 §3.4 的收紧策略不变；不新增前端框架、CDN、外部字体、JS 通知能力或前端网络请求。
- 版本号同步范围：`package.json` / `package-lock.json`、`src-tauri/Cargo.toml` / `Cargo.lock`、`src-tauri/tauri.conf.json`、`tools/package-portable.ps1` 默认 `-Version`、`README.md` 版本与安装包名、`DESIGN.md`、`docs/SPEC.md`、`assets/readme/hero.svg`。实现阶段已统一更新为 `1.2.0`。

### 23.2 通知机制

- 新增 `tauri-plugin-notification = "2"`，在 `main.rs` 注册插件；调用仅限 Rust 侧 `NotificationExt`，不启用前端 JS 通知能力。
- 启动时幂等注册 AUMID：
  ```text
  HKCU\Software\Classes\AppUserModelId\com.liyi.screentime
    DisplayName = 屏幕使用时间   (REG_SZ)
    IconUri     = <当前 ScreenTime.exe 完整路径> (REG_SZ)
  ```
- 通知通过 Tauri `identifier: com.liyi.screentime` 关联应用名与图标；失败只写本机日志，不弹窗、不影响采集与 UI。
- `--uninstall-cleanup`（无论是否带 `--keep-data`）删除 AUMID 注册项；卸载后注册表无残留，重装启动后重新注册。
- 通知只用于本机「每日应用限额」与「久坐提醒」，不承接远端推送或营销。
- `src-tauri/capabilities` 不需要开放通知权限给前端；CSP 不因通知改变。

### 23.3 更新检查

- 设置键 `settings.update_check`，默认 `1`（开启）；关闭后停止定时请求、清除设置红点与托盘「发现新版本」项；重新开启后尽快检查一次。
- 自动检查节奏：应用启动约 10 秒后首次检查，此后每 24 小时一次；`--autostart` 静默启动同样生效。
- 请求：Rust 侧用 WinHTTP（`windows-sys` 增加 `Win32_Networking_WinHttp`，不新增 HTTP crate）匿名 `GET https://api.github.com/repos/drizz1ely/ScreenTime/releases/latest`，请求头 `User-Agent: ScreenTime/<version>` 与 `Accept: application/vnd.github+json`；不发送任何标识、账号或使用数据。响应由 `serde_json` 解析。
- 过滤与比较：只接受 `draft=false` 且 `prerelease=false` 的正式 Release；`tag_name` 去掉可选前缀 `v` 后按数字 `major.minor.patch` 比较，严格大于当前版本才判定 `has_update=true`；预发布后缀忽略，无法解析按失败处理。仓库/版本来源固定为官方 API 响应。
- 失败行为：自动检查失败静默（仅写日志，保留上次成功状态）；手动「立即检查」失败在「关于」分区行内显示错误原因。同一时间只允许一个进行中的检查请求。
- 成功状态：更新 `Shared.update`（`enabled`、`checking`、`has_update`、`current_version`、`latest_version`、`release_url`、`last_checked`、`last_error`），并刷新托盘菜单。
- UI 与托盘：
  - 发现新版本时设置按钮显示红点；本次运行进入设置视图后清除，下次启动若仍未升级再次显示（不持久化红点已读状态）。
  - 托盘增加「发现新版本 vX.Y.Z」项，升级前持续显示；点击该项或「关于」中的链接，用 `ShellExecuteW` 打开系统默认浏览器访问 Release 页面（优先 `release_url`，否则 `https://github.com/drizz1ely/ScreenTime/releases/latest`）。
- 永不自动下载、永不自动安装、不修改安装目录或数据库；仅提示版本与 Release 链接。
- 隐私说明与 README 必须表述为「仅更新检查联网」，并说明匿名、无标识、可关闭。

### 23.4 每日应用限额

- 设置与 schema：`settings.limits_enabled` 默认 `0`（关）；`app_limits(app TEXT PRIMARY KEY, daily_minutes INTEGER NOT NULL CHECK(daily_minutes BETWEEN 1 AND 1440))`，`app` 为规范化小写 exe 名；同一应用重复保存为更新。
- 校验：`daily_minutes` 必须为 1–1440 整数；`app` 需为合法 exe 名（缺 `.exe` 自动补全，允许从已记录应用选择或手输）；非法输入在表单字段下方行内报错且不保存。
- 统计口径：
  - 只统计当日前台使用时长 `usage_minute.fg`，不统计 `bg`；与仪表盘一致使用规则读时映射（`ignore` 不统计，`merge` 归并到目标应用，`rename`/`category` 只改展示）。
  - 累计按自然日，00:00 跨天清零；不同应用独立累计。
  - 阈值：首次超过限额（累计 > `daily_minutes × 60` 秒）立即通知 1 次；同一应用此后每再累计 30 分钟（依次越过 `daily_minutes + 30k` 分钟）再通知 1 次。
- 启动与切换：
  - 应用启动时从数据库恢复今日各应用累计，并计算“下一个尚未越过的阈值”；已经越过的阈值不补发通知。
  - 开启总开关、规则变化、修改限额后，均按当前累计为基准只对之后新越过的阈值通知，不追发历史阈值。
- 通知：仅通过 Windows 原生通知（§23.2）提醒，标题「应用使用限额提醒」，正文含应用显示名、当日累计前台时长与设定限额；**不关闭、不阻止、不锁定应用**。发送失败只写日志。
- UI：设置 → 提醒与限时 的「每日应用限额」卡片包含总开关（默认关）、已有限额列表（应用名、今日累计/限额、编辑/删除）与添加表单；总开关关闭时保留配置但不触发通知。`get_limits` 返回限额与今日累计；保存/删除后刷新列表。

### 23.5 久坐提醒

- 设置：`settings.sedentary_enabled` 默认 `1`（开）；`settings.sedentary_minutes` 默认 `60`，合法范围 15–240 整数；非法输入拒绝保存并回退到合法值，表单行内报错。
- 计时：
  - 仅在用户活跃使用电脑时累加连续使用计时（与采集活跃口径一致，不把后台挂机/空闲算入）。
  - 达到阈值（默认 60 分钟）发送一次 Windows 原生通知（标题「久坐提醒」，正文含连续使用分钟数与起身活动建议），通知后计时器归零并开始下一轮，循环往复。
  - 重置为 0 的条件：键鼠空闲满 5 分钟、锁屏、进入休眠/睡眠、系统唤醒、暂停采集；修改久坐分钟数或重新开启久坐提醒也重置为 0。
  - 计时器不持久化，应用重启后从 0 开始；不依赖跨天事件。
- 失败只写日志，不阻塞采集、不锁屏、不弹应用内错误。
- UI：与每日应用限额同处「提醒与限时」分区，包含开关（默认开）与分钟数输入（默认 60，范围 15–240），即时保存并 Toast 反馈。

### 23.6 数据目录与无缝迁移

数据根与指针：

- 默认数据根 `%LOCALAPPDATA%\ScreenTimeData`；用户选择的目录直接作为数据根，内部布局不变：`screentime.db`、`backups\`、`icons\`、`logs\`、`tmp\`。
- 注册表指针 `HKCU\Software\ScreenTime` 值 `DataDir`（REG_SZ，完整路径）；未设置或为空使用默认根；安装版与便携版共用同一指针。
- 指针读取在启动早期完成；启动时若指针目录不可用（不存在且无法创建/无权限/不可写）或数据库无法打开：在显示主窗口前弹出中文原生 `MessageBoxW` 错误对话框（包含路径与失败原因），用户确认后退出进程；保留注册表指针，不静默回退默认目录、不创建新库覆盖。

迁移流程（`choose_data_dir` / `restore_default_data_dir`）：

1. 「更改目录…」经原生目录对话框选择目标；「恢复默认目录」目标为默认根。
2. 目标校验：
   - 允许目标不存在（自动创建）或为空目录；
   - 拒绝目标等于当前数据根、目标是当前根的父目录或子目录（嵌套）、目标目录非空、目标路径是文件/无权限/盘符不可用；
   - 错误返回明确中文原因，不启动迁移、不改动任何数据。
3. 通过 writer 的 `mpsc` 通道发送迁移命令：暂停执行后续写事务（采集批次、通知、设置写入排队等待），确保迁移期间数据库不再变化。
4. 在目标根执行 `VACUUM INTO '<target>\screentime.db'` 生成一致性快照；复制旧根 `backups/`、`logs/`、`icons/`、`tmp/`（忽略临时锁文件与不存在的目录，`tmp` 中系统通知库临时副本可不复制/复制后校验）。
5. 校验目标库：`PRAGMA integrity_check` 通过、`user_version` 与源库一致、关键表行数一致（至少 `usage_minute`、`active_minute`、`notifications`、`sessions`、`settings`、`app_limits`）；校验失败视为迁移失败。
6. 写入注册表指针 `HKCU\Software\ScreenTime\DataDir`（恢复默认时删除该值）；关闭旧连接并在目标根重开 writer 连接与只读连接。
7. 恢复写队列，更新内存 `data_root` 与前端路径展示；不重启应用、不重载窗口。
8. 后台/同步尝试删除旧数据根；若旧目录因文件占用/权限无法完全删除，在新数据根 `state` 表写入 `pending_cleanup_old_root=<旧路径>`，下次启动时重试删除并在成功后清除该记录（不得在新启动时删除当前根）。
9. 任何在第 6 步指针/连接切换之前的失败：关闭目标库连接、删除目标根中本次创建的文件与目录（若目标原本为空目录则恢复为空），保留旧数据根、旧指针与旧连接，恢复写队列，返回错误给前端；不丢失原数据。
10. 迁移完成后的清理失败不回滚（数据已在新根就绪），只保留清理标记并记录日志。

设置与 UI：

- 「设置 → 数据」中数据目录卡片显示当前路径（保留文本光标与可选择性，`#dataDirPath`）、「更改目录…」「恢复默认目录」「打开数据目录」；路径为默认根时「恢复默认目录」禁用或隐藏。
- 迁移中显示「正在迁移数据…」并禁用迁移相关按钮；成功 Toast 提示新路径，失败显示原因且路径不变。
- 启动坏指针场景属于启动阶段原生错误对话框（`MessageBoxW`），不进入面板；不使用静默回退或空白窗口。

卸载与残留：

- 勾选「删除应用程序数据」或 `/DELETEAPPDATA`：`--uninstall-cleanup` 与 NSIS 兜底均删除当前数据根（默认或自定义）、删除 `HKCU\Software\ScreenTime` 指针、删除 WebView2 缓存与 AUMID；被锁目录交给延迟清理脚本按路径重试。
- 未勾选或 `/keep-data`：保留当前数据根、注册表指针与 WebView2 缓存。
- `installer.nsh` 在 exe 缺失或清理失败时读取指针 `ReadRegStr $0 HKCU "Software\ScreenTime" "DataDir"`，勾选删除数据时再删除 `$0` 目录与指针。
- `tools/verify.ps1` 增加检查：`HKCU\Software\ScreenTime\DataDir` 指针存在与否、指针指向的自定义目录及默认数据根是否残留；完整删除卸载后全部为 0。

### 23.7 新装安装版默认自启

- 仅全新安装版首次启动自动开启开机自启并写入 HKCU Run（`"<exe>" --autostart`）及 `settings.autostart=1`。
- 同时满足以下条件才执行：从未写过 `autostart` 设置；当前数据根为全新数据（无任何历史记录且非迁移而来）；运行中的 exe 为安装版（安装目录 + 匹配安装/卸载标记，非便携版）。
- 升级安装（已有数据或已有 `autostart` 设置）保持原有 Run 状态与设置，不强制开启；用户显式关闭过（`autostart=0`）后永不自动重新开启；便携版不自动开启（用户仍可手动开启/关闭）。
- 自动开启失败只写日志，不影响启动；该逻辑在数据目录解析和数据库打开之后、窗口/托盘显示之前执行。

### 23.8 schema v3 迁移

- `PRAGMA user_version` 由 2 提升到 3；新增 `app_limits` 表（§5.3）。
- 升级前备份：在创建新表/更新 `user_version` 之前，通过 `VACUUM INTO` 将当前库备份到 `<data_root>\backups\pre-v3-<时间戳>.db`；备份失败则中止迁移并报错，不修改库。
- 迁移必须保留 v2 全部表与数据，保留 v1→v2 既有迁移路径（`pre-v2-*.db`）；迁移脚本幂等，已为 v3 的库直接跳过。
- 迁移在 writer 独占写连接上完成；只读连接在迁移后使用新 schema。
- 回滚/失败：迁移事务失败保留旧库与备份，应用启动失败走原生错误提示（数据未破坏）。

### 23.9 测试与验收（v1.2.0）

实现阶段必须新增/保留的自动化覆盖：

- 迁移：v2→v3 自动生成 `pre-v3-*.db` 且旧数据完整；幂等重复启动不重复建表/备份；备份失败中止迁移。
- 更新：版本比较（`v1.2.0`、`1.2.10`、带 prerelease 后缀、非法 tag）、draft/prerelease 过滤、失败保留旧状态、手动错误可见。
- 限额：阈值首次触发、+30 分钟重复、多个应用独立、跨天清零、启动从 DB 恢复且不重发已过阈值、规则映射影响、总开关关闭不通知。
- 久坐：累计到阈值触发并归零循环；空闲 ≥5 分钟、锁屏、休眠/唤醒、暂停采集、修改分钟数触发重置；重启从 0 开始；越界分钟拒绝。
- 数据目录：校验函数拒绝同目录、父/子嵌套、非空目录、文件路径；迁移成功切换根且数据一致；失败清理目标保留旧根；清理标记下次启动重试。
- 自启：全新安装版自动开启；升级、`autostart=0`、便携版不自动开启。
- 通知：AUMID 注册与卸载清理（可在隔离/临时注册表值测试下验证）；通知失败不影响采集。

发布前人工验收矩阵（与 §17.1 编号 21–30 对应）：v2→v3 升级备份、更新检查与红点/托盘项、应用限额与久坐通知实机、自定义数据目录迁移与恢复默认、坏指针启动对话框、新装默认自启、1000×860/6 分区、自定义目录卸载与 `verify.ps1` 全 0、AUMID 注册与清理。未执行项不得在交付或发布说明中声称已验证。

#### 23.9.1 当前实现与自动化验证记录（2026-12-30）

- 已实现：schema v3（`app_limits` + `pre-v3-*.db` 备份）、WinHTTP 更新检查与手动/自动状态、每日应用限额与久坐计时/通知、AUMID 注册与卸载清理、数据目录指针/启动坏指针原生错误框/无缝迁移/残留清理标记、新装安装版首次自启判定、6 分区设置 UI 与 1000×860 默认窗口、NSIS/`verify.ps1` 对应更新。
- 自动化：`cargo test --manifest-path src-tauri/Cargo.toml` 共 43 个测试全部通过（含 v2→v3 迁移与幂等/备份失败、版本比较与 Release 过滤、自动失败保留状态/手动错误、限额阈值/+30 重复/跨应用/恢复不重发/规则映射、久坐触发循环与重置/范围校验、数据目录校验与迁移成功/失败回滚、全新安装自启条件）；`node --check ui/app.js`、`node --check ui/theme-init.js` 通过；`cargo build --release` 与 `npx tauri build` 成功（release exe 约 5.42 MB，NSIS 安装包 `ScreenTime_1.2.0_x64-setup.exe` 约 2.08 MiB）。
- 未执行/待人工验收：实机 Windows 通知（限额/久坐）投递、真实网络下的 GitHub 更新检查与托盘项/红点、坏指针原生错误框、数据目录迁移对话框端到端、新装/升级/便携自启实测、卸载残留扫描与 AUMID 清理实机、1000×860 实机窗口与 6 分区截图；README 主面板截图未重拍。
