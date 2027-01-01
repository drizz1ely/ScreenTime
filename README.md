<p align="center">
  <img src="./assets/readme/hero.svg" width="100%" alt="屏幕使用时间 ScreenTime：用真实的本机数据，看看时间都花在了哪里">
</p>

<p align="center">
  <img src="https://img.shields.io/badge/Windows-10%2F11-0078D4?logo=windows&logoColor=white&style=flat-square" alt="Windows 10/11">
  <img src="https://img.shields.io/badge/Rust-2021-000000?logo=rust&logoColor=white&style=flat-square" alt="Rust 2021">
  <img src="https://img.shields.io/badge/Slint-1.19-5856D6?style=flat-square" alt="Slint 1.19">
  <img src="https://img.shields.io/badge/License-GPLv3-34C759?style=flat-square" alt="GPL-3.0 License">
  <a href="https://github.com/drizz1ely/ScreenTime/releases/latest"><img src="https://img.shields.io/github/v/release/drizz1ely/ScreenTime?style=flat-square&color=5856D6" alt="最新版本"></a>
</p>

**屏幕使用时间（ScreenTime）** 是一个只在本机运行的 Windows 屏幕时间工具。它用事件驱动方式记录前台 / 后台使用、打开次数和系统通知，数据只写入本机 SQLite——不上传、不需要账号，联网仅限可关闭的版本更新检查。

<p align="center">
  <img src="./assets/readme/panel.png" width="100%" alt="ScreenTime 主面板：使用时长、时间轴、应用列表、系统状态、通知来源与本地建议">
</p>
<p align="center"><sub>主面板 · 示例数据</sub></p>

## 快速开始

- 系统要求：Windows 10/11 x64；原生 Rust + Slint 界面，无需 WebView2 或浏览器运行时。
- 从 [Releases](https://github.com/drizz1ely/ScreenTime/releases/latest) 下载：安装版 `ScreenTime_1.2.0_x64-setup.exe`，或免安装便携版 `ScreenTime_1.2.0_x64-portable.zip`（解压后运行 `ScreenTime/ScreenTime.exe`，同目录 `ScreenTimeDaemon.exe` 为常驻后台，自动拉起）。
- 安装版和便携版默认使用同一份本地数据目录（可在「设置 → 数据」更改并迁移），共用单实例锁，同一时间只能运行一个 ScreenTime，选一个使用即可。
- 安装包未做代码签名，Windows 可能弹出 SmartScreen 提示；确认来源后选择「更多信息 → 仍要运行」。
- 安装版卸载默认保留当前数据目录（默认或自定义）；仅在卸载确认页勾选「删除应用程序数据」后才会删除，历史数据不可恢复，卸载前可在「设置 → 数据」导出或备份。

## 开发与构建

```powershell
cargo build --release --workspace
```

生成便携包：

```powershell
powershell -ExecutionPolicy Bypass -File tools\package-portable.ps1 -Version 1.2.0
```

生成 NSIS 安装包（需本机安装 NSIS）：

```powershell
powershell -ExecutionPolicy Bypass -File tools\build-installer.ps1 -Version 1.2.0
```

产品边界见 [docs/PRODUCT.md](docs/PRODUCT.md)，架构与 IPC 契约见 [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)，采集/存储/查询算法见 [docs/DATA.md](docs/DATA.md)；UI 设计系统见 [DESIGN.md](DESIGN.md)。

## 为什么是 ScreenTime

- **数据不离开本机**：没有账号、遥测和云同步，所有记录都在本地 SQLite，可随时导出、备份、按保留期清理或迁移到自选目录；除匿名更新检查外不联网。
- **按事件采集，不靠高频轮询猜时长**：WinEvent 前台切换钩子 + WTS 会话/电源事件 + 1 秒 tick；空闲、锁屏、休眠时自动停表。
- **按日历回看**：今天 / 本周（周一至周日）/ 本月（自然月）切换，整页可翻到历史周期；固定刻度时间轴方便比较同一时段，翻页或切回当前会清除选中。
- **提醒与限时**：可为单个应用设置每日使用限额，也可开启久坐提醒；只发 Windows 通知，不强制关闭应用；空闲、锁屏或休眠后久坐计时自动重置。
- **不打包浏览器内核**：常驻后台 + 原生 Rust/Slint 面板两进程架构，面板按需启动、关闭即退出，后台独立常驻托盘。
- **结论克制，口径由你决定**：至少 3 天真实记录才给本地建议，不编造；应用规则可忽略、改名、合并或改分类，立即生效。

## 性能与常驻设计

- **轻量体积**：不内置 Electron 或浏览器内核；后台 daemon 常驻，Slint 面板按需启动，关闭面板即退出 UI 进程；便携包包含 `ScreenTime.exe`、`ScreenTimeDaemon.exe` 与 `LICENSE`。
- **低 CPU 采集**：WinEvent 前台切换钩子、WTS 会话/电源事件和 1 秒 tick 驱动采样；进程名缓存 15 秒，后台进程扫描只在活跃时每 3 秒进行一次。暂停采集、锁屏、休眠或键鼠空闲满 5 分钟时停止计时。
- **低磁盘写入**：按分钟聚合使用数据，采集线程先累积，每 2 秒或未落库条目超过 200 条时交给独立 writer 线程批量写入 SQLite（WAL）；查询走只读连接，不阻塞写入。
- **通知按变化读取**：每 3 秒只检查 Windows 通知数据库主库与 WAL 文件的大小和修改时间；只有变化时才复制并读取一次，读完立即删除临时副本，通知采集可单独暂停。
- **面板按需**：关闭窗口直接退出面板进程；面板可见时按 2/5/30 秒刷新，最小化时暂停刷新；后台采集不受影响。
- **后台常驻**：托盘常驻、单实例运行，新安装的安装版首次启动默认开启开机自启（可在设置或托盘关闭）；面板关闭后 daemon 继续写入，不中断记录。
- **准确且可恢复**：前台、后台分开计时；键鼠空闲满 5 分钟停表；系统时钟跳变超过 5 秒不补记；心跳落表便于面板判断采集状态；v1 旧数据库首次启动先用 `VACUUM INTO` 备份再自动迁移到 schema v2，v1.2.0 迁移到 schema v3 前同样先备份（`pre-v3-*.db`）。
- **数据完全本地化**：不上传、无账号、无遥测、无云同步；唯一联网是默认开启且可关闭的匿名更新检查（只读取 GitHub Releases 版本信息，不携带设备或使用数据）；只读复制系统通知库，不修改通知数据；不记录键盘输入或网页内容，窗口标题默认不采集。

> 后台 daemon 为原生 Win32 消息循环且不加载 UI 框架，常驻内存与 CPU 开销很小；面板只在打开时占用资源。

## 它怎么工作

<p align="center">
  <img src="./assets/readme/architecture.svg" width="100%" alt="架构：Win32 事件驱动采集 → writer 线程 → 本机 SQLite → 命名管道 → Slint 面板，除可关闭的更新检查外不联网">
</p>

1. **采集**：WinEvent 前台切换钩子 + WTS 会话/电源消息 + 1 秒 tick 驱动采样；通知库变化时才只读复制一次。
2. **落库**：独立 writer 线程按分钟批量写入本机 SQLite（WAL）前台、后台、打开次数和通知；读连接只读，心跳落表供面板判断采集状态。
3. **展示**：面板只读 SQLite 查询聚合结果，写入与运行时状态经命名管道交给后台；关闭面板即退出 UI，采集不中断。
4. **更新检查**：默认启动约 10 秒后检查一次，此后每 24 小时匿名读取 GitHub Releases 最新版本号；发现新版本只在设置按钮和托盘提示，不自动下载或安装。

## 数据与隐私

- 数据默认保存在本机 SQLite：`%LOCALAPPDATA%\ScreenTimeData\screentime.db`。可在「设置 → 数据」更改数据目录：应用会暂停写入，把数据库、备份、图标与日志无缝迁移到新目录（目录布局不变，安装版与便携版共用注册表指针 `HKCU\Software\ScreenTime\DataDir`）。
- 更新检查默认开启、可关闭：仅向 `https://api.github.com/repos/drizz1ely/ScreenTime/releases/latest` 匿名发起 GET（`User-Agent: ScreenTime/<版本>`），不携带设备标识或使用数据，也不自动下载安装；可在「设置 → 关于」关闭。
- 支持导出全部历史（`summary.csv`、`sessions.csv`、`export.json`，另有 `ScreenTime.exe --export` 无头导出）、SQLite 一致性快照备份 / 恢复，以及 0（永久）或 ≥30 天的数据保留期。
- 通知数据来自 `%LOCALAPPDATA%\Microsoft\Windows\Notifications\wpndatabase.db`，仅在通知库变化时只读复制到临时目录，读完即删。
- 只读取前台窗口所属进程和进程信息，不注入、不挂钩、不修改其他程序。
- 不记录窗口内容、键盘输入或网页内容；窗口标题默认不采集，开启后也仅保存在本机。
- 从 v1.0.0 升级到 v1.0.2 时，旧数据库会在首次启动自动备份到 `backups\pre-v2-*.db` 后迁移；升级到 v1.2.0（schema v3）前同样先备份到 `backups\pre-v3-*.db`。

默认数据目录结构（自定义目录沿用同一布局）：

```text
%LOCALAPPDATA%\ScreenTimeData\
  screentime.db       SQLite 数据库（WAL）
  backups\            迁移前备份与手动备份
  icons\              应用图标缓存
  logs\               本机日志
  tmp\                通知库临时副本
```

## 已知限制

- 仅支持 Windows 10/11 x64
- 同一进程名的多个窗口 / 实例会合并统计；开启窗口标题采集后会话按标题变化切段（默认关闭）
- 通知解析依赖 Windows 通知数据库结构，不同系统版本可能需要适配；未映射的 UWP 通知来源仍会显示在「通知来源」
- 安装版卸载默认保留当前数据目录（默认或自定义）；仅勾选「删除应用程序数据」后才会删除历史数据（不可恢复）与注册表指针；便携版删除程序目录不会删除数据目录（需先结束后台 daemon）
- 更新检查仅提示新版本（可关闭），不自动下载或安装；没有账号或跨设备同步
- 每日应用限额与久坐提醒只通过 Windows 通知提示，不会阻止或关闭应用；应用限额按当日前台时长累计并跨天重置
- 建议引擎需要至少 3 天有效记录，数据不足时不会编造结论

## License

[GPL-3.0-only](LICENSE) © 2026 drizz1ely

v1.1.0 及之后版本以 GPL-3.0-only 发布；v1.0.2 及更早版本仍按 MIT 发布。对应源码见 [GitHub 仓库](https://github.com/drizz1ely/ScreenTime) 及对应版本 tag；安装包与便携版压缩包均随附 `LICENSE`。

## 版本

当前版本：`1.2.0` · 更新记录见 [Releases](https://github.com/drizz1ely/ScreenTime/releases)
