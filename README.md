<p align="center">
  <img src="./assets/readme/hero.svg" width="100%" alt="屏幕使用时间 ScreenTime：用真实的本机数据，看看时间都花在了哪里">
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Windows-10%2F11-0078D4?logo=windows&logoColor=white&style=flat-square" alt="Windows 10/11">
  <img src="https://img.shields.io/badge/Rust-2021-000000?logo=rust&logoColor=white&style=flat-square" alt="Rust 2021">
  <img src="https://img.shields.io/badge/Tauri-2-24C8DB?logo=tauri&logoColor=white&style=flat-square" alt="Tauri 2">
  <img src="https://img.shields.io/badge/License-MIT-34C759?style=flat-square" alt="MIT License">
  <a href="https://github.com/drizz1ely/ScreenTime/releases/latest"><img src="https://img.shields.io/github/v/release/drizz1ely/ScreenTime?style=flat-square&color=5856D6" alt="最新版本"></a>
</p>

**屏幕使用时间（ScreenTime）** 是一个 Windows 常驻桌面工具，用 Rust + Tauri 2 编写，界面仿 iOS「屏幕使用时间」。它只读取本机的窗口、进程和系统通知数据，不使用云服务，也不上传任何记录。

> 想知道自己一天到底在哪些软件上花了时间，又不想把使用记录交给云端。

<p align="center">
  <img src="./assets/readme/panel.png" width="100%" alt="ScreenTime 主面板：今日使用时长、24 小时时间轴、应用列表、系统状态、通知来源与本地建议">
</p>
<p align="center"><sub>主面板 · 示例数据</sub></p>

## 它能记录什么

- **前台与后台，分开计时。** 按进程名合并同一软件的多个窗口和实例，前台算前台，进程在跑但不在前台算后台。
- **打开次数。** 应用从其他应用切到前台时记一次；同一应用持续前台不重复计数。
- **离开就暂停。** 键鼠离开超过 5 分钟停止计时，回来后的时间不会补记离开期间的空档。
- **通知只读。** 只读复制 Windows 通知数据库，统计每天的通知条数、来源和最新标题，不修改通知库。

## 你能看到什么

- **24 小时 / 7 天 / 30 天时间轴**：点击任意柱子，只看该时段的指标、应用列表和通知来源；再点一次取消。
- **应用详情**：点击应用行展开该应用在当前范围内的分时或分日分布。
- **系统状态**：实时 CPU / 内存环形仪表、60 秒迷你曲线，以及本工具自身的开销。
- **本地建议**：至少 3 天有效记录后，根据真实数据给出最多 4 条建议；不足 3 天只提示还需几天。
- **托盘常驻**：关闭窗口只隐藏，不退出；托盘左键打开面板，右键可暂停采集、切换开机自启、退出。
- **低占用后台**：面板隐藏到托盘后停止前端轮询和图表重绘，采集线程继续写库；再次打开立即刷新。
- **更稳的采集与存储**：事件驱动采集前台切换，独立 writer 线程批量落库 + 只读连接查询，时钟跳变保护与心跳落表，v1 数据库自动迁移到 v2（迁移前自动备份）。

### 设置、主题与数据管理

- **通用**：主题切换（跟随系统 / 浅色 / 深色，默认跟随系统，手动模式同步 Windows 标题栏）、采集状态开关（开 = 采集中，关 = 暂停）、开机自启。
- **采集与通知**：窗口标题采集默认关闭，开启后只在本机 `sessions` 表保存标题；可单独暂停通知采集，不影响时长统计。
- **数据**：设置保留期（0 = 永久，或 ≥30 天并立即清理一次）、导出全部历史（`summary.csv`、`sessions.csv`、`export.json`）、SQLite 一致性快照备份 / 恢复（恢复前自动备份当前库并重启）、打开数据目录、立即清理。
- **应用管理**：应用规则（忽略应用、允许后台统计、改分类、改名、合并到），规则按 exe 名匹配、读时映射、立即生效；内置分类固定，自定义分类可增删改并带颜色。
- **关于**：查看版本与本机隐私说明。

<p align="center">
  <img src="./assets/readme/settings.png" width="100%" alt="ScreenTime 设置页：数据保留期、导出全部历史、备份数据、打开数据目录与危险操作">
</p>
<p align="center"><sub>设置 · 数据管理 · 示例数据</sub></p>

## 它怎么工作

<p align="center">
  <img src="./assets/readme/architecture.svg" width="100%" alt="架构：Win32 事件驱动采集 → writer 线程 → 本机 SQLite → WebView2 面板，全程不联网">
</p>

1. **采集**：WinEvent 前台切换钩子 + WTS 会话/电源消息 + 1 秒 tick 驱动采样；通知库变化时才只读复制一次。
2. **落库**：独立 writer 线程按分钟批量写入本机 SQLite（WAL）前台、后台、打开次数和通知；读连接只读，心跳落表供面板判断采集状态。
3. **展示**：Tauri IPC 把聚合结果交给 WebView2 面板；面板隐藏时停止轮询，采集不中断。

## 快速开始

### 系统要求

- Windows 10/11 x64
- WebView2 Runtime（Windows 11 通常已内置）
- 从源码构建需要：Rust（MSVC 工具链）、VS 2022 Build Tools（含 Windows SDK）、Node.js

### 安装版还是便携版？

到 [Releases](https://github.com/drizz1ely/ScreenTime/releases) 下载，两个版本是同一个程序，按使用习惯二选一即可：

| | 安装版（推荐） | 便携版 |
| --- | --- | --- |
| 文件 | `ScreenTime_1.0.2_x64-setup.exe` | `ScreenTime_1.0.2_x64-portable.zip` |
| 适合 | 日常长期使用，自动创建快捷方式与卸载项 | 免安装、放 U 盘或移动硬盘，解压即用 |
| 使用方式 | 双击安装，当前用户级别，不需要管理员权限 | 解压后进入 `ScreenTime/` 文件夹，双击 `ScreenTime.exe` |
| 程序位置 | 默认 `%LOCALAPPDATA%\ScreenTime`，安装时可改到其他盘 | 解压后的 `ScreenTime/` 文件夹，可随意移动 |
| 数据目录 | `%LOCALAPPDATA%\ScreenTimeData` | 相同，与安装版共用同一份数据 |
| 开机自启 | 设置里一键开启 | 同样保留开关；移动文件夹后需重新开启 |
| 卸载 / 移除 | 「设置 → 应用 → ScreenTime」或运行 `uninstall.exe` | 先在设置里关闭开机自启，再删除 `ScreenTime/` 文件夹 |

> 两个版本共用同一个单实例锁和同一份数据目录，同一时间只能运行一个 ScreenTime，建议二选一使用。

### 安装版

1. 下载 `ScreenTime_1.0.2_x64-setup.exe` 并双击安装。
2. 默认安装目录为 `%LOCALAPPDATA%\ScreenTime`，安装向导里可以点「浏览」改到 D 盘等其他位置。
3. 「设置 → 应用」和开始菜单显示 `ScreenTime`，桌面快捷方式显示「屏幕使用时间」。
4. 安装包未做代码签名，Windows 可能弹出 SmartScreen 提示；确认来源后选择「更多信息 → 仍要运行」。

### 便携版

1. 下载 `ScreenTime_1.0.2_x64-portable.zip` 并解压。
2. 压缩包内是 `ScreenTime/` 文件夹，包含 `ScreenTime.exe`、`README.md` 和 `LICENSE`；不包含安装器、卸载器和源码。
3. 双击 `ScreenTime/ScreenTime.exe` 即可使用，不写快捷方式、卸载项；运行数据仍保存在 `%LOCALAPPDATA%\ScreenTimeData`，删除便携文件夹不会删除数据。
4. 如果开启过开机自启，移动 `ScreenTime/` 文件夹后请在「设置 → 通用 → 开机自启」重新开启一次。

### 开机自启

两个版本都在「设置 → 通用 → 开机自启」提供开关，只写入一个 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\ScreenTime` 启动项。移动程序位置或切换安装版 / 便携版后，需要重新开启一次。

### 卸载与清理

- **安装版**：在「设置 → 应用 → ScreenTime」中卸载，或运行安装目录下的 `uninstall.exe`。卸载会删除数据目录、WebView2 缓存、快捷方式、自启项和安装目录；历史数据会一起清空，需要保留请在卸载前到「设置 → 数据」导出或备份。
- **便携版**：先退出托盘程序并在设置里关闭开机自启，再删除 `ScreenTime/` 文件夹；数据仍保留在 `%LOCALAPPDATA%\ScreenTimeData`，如确认不再使用请手动删除该目录。

### 从源码构建

```powershell
npm install
npx tauri build
```

产物：`src-tauri\target\release\bundle\nsis\ScreenTime_1.0.2_x64-setup.exe`。开发调试用 `npx tauri dev`。

生成便携包：

```powershell
powershell -ExecutionPolicy Bypass -File tools\package-portable.ps1 -Version 1.0.2
```

产物：`dist\ScreenTime_1.0.2_x64-portable.zip`（内含 `ScreenTime/ScreenTime.exe`、`README.md`、`LICENSE`）。

## 数据与隐私

- 所有数据只保存在本机 SQLite：`%LOCALAPPDATA%\ScreenTimeData\screentime.db`
- 不联网、不上传、不做遥测、不需要账号
- 通知数据来自 `%LOCALAPPDATA%\Microsoft\Windows\Notifications\wpndatabase.db`，只在通知库变化时只读复制到临时目录，读完即删
- 只读取前台窗口所属进程和进程信息，不注入、不挂钩、不修改其他程序
- 不记录窗口内容、键盘输入或网页内容；窗口标题默认不采集，开启后也仅保存在本机
- 从 v1.0.0 升级到 v1.0.2 时，旧数据库会在首次启动自动迁移到 schema v2，迁移前先用 `VACUUM INTO` 备份到 `%LOCALAPPDATA%\ScreenTimeData\backups\pre-v2-*.db`

数据目录结构：

```text
%LOCALAPPDATA%\ScreenTimeData\
  screentime.db       SQLite 数据库（WAL）
  backups\            迁移前备份与手动备份
  icons\              应用图标缓存
  logs\               本机日志
  tmp\                通知库临时副本
```

## 技术栈

| 部分 | 技术 |
| --- | --- |
| 桌面框架 | Tauri 2 + WebView2 |
| 后端 | Rust 2021、windows-sys 0.52 |
| 采集 | WinEvent 前台切换钩子 + WTS 会话/电源消息 + 1 秒 tick；通知库只读复制 |
| 存储 | SQLite（rusqlite bundled，WAL，schema v2）；独立 writer 线程 + 只读连接 |
| 前端 | 原生 HTML / CSS / JavaScript，无框架、无 CDN、无外部字体 |
| 主题 | 跟随系统 / 浅色 / 深色；`localStorage` 预置 + 数据库持久化，同步原生标题栏 |
| 安装包 | NSIS（currentUser）；另提供便携 zip |
| 图标 | 多尺寸 ICO + PNG，Win32 `PrivateExtractIconsW` 提取 exe 图标 |

## 项目结构

<details>
<summary>展开目录</summary>

```text
ScreenTime/
  README.md
  LICENSE
  DESIGN.md                    UI 设计系统规范（tokens / 布局 / 关键状态）
  assets/readme/               README 视觉素材
  docs/
    SPEC.md                    完整设计与复刻方案
    LINT.md                    代码检查（Lint）指南
  ui/                          面板前端
  src-tauri/
    src/                       采集、数据库、IPC、托盘、清理
    icons/                     多尺寸图标
    capabilities/              Tauri 权限配置
    installer.nsh              NSIS 安装/卸载钩子
    tauri.conf.json
  tools/
    make-icon.ps1              生成图标
    verify.ps1                 卸载残留扫描
    lint.ps1                   本地 lint 脚本
    package-portable.ps1       生成便携版 zip
  .github/workflows/ci.yml     Windows 测试 + release 构建
```

</details>

## 已知限制

- 仅支持 Windows 10/11 x64
- 同一进程名的多个窗口/实例会合并统计，不做单窗口维度；开启窗口标题采集后会话按标题变化切段（默认关闭）
- 通知解析依赖 Windows 通知数据库的结构，不同系统版本可能需要适配
- UWP 应用通知只能对已核实的 family→exe 映射计入应用列表；未映射的 UWP 来源仍会显示在「通知来源」
- 安装包未做代码签名，Windows 可能显示 SmartScreen 提示
- 卸载会删除历史数据（卸载前会提示先在「设置 → 数据」导出/备份）；便携版删除文件夹不会删除 `%LOCALAPPDATA%\ScreenTimeData`
- 便携版与安装版共用同一个单实例锁和数据目录，不能同时运行
- 目前没有自动更新、账号或跨设备同步
- 建议引擎需要至少 3 天有效记录，数据不足时不会编造结论

## 设计文档

完整架构、采集算法、数据库结构、IPC 契约、安装卸载流程和复刻清单见 [docs/SPEC.md](docs/SPEC.md)；UI 设计系统（tokens、布局骨架与关键状态）见 [DESIGN.md](DESIGN.md)。

## License

[MIT](LICENSE) © 2026 drizz1ely

## 版本

当前版本：`1.0.2` · 更新记录见 [Releases](https://github.com/drizz1ely/ScreenTime/releases)
