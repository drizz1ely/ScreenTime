# ScreenTime 技术架构

> 用途：描述当前分支（`feat/slint-ui`）的两进程原生 Rust 架构。
> 当前版本号仍为 `1.2.0`，数据 schema 仍为 v3，产品行为（统计口径、限额/久坐、更新检查、数据目录迁移、卸载清理）与 Tauri 版一致。
> 相关文档：[PRODUCT.md](PRODUCT.md)、[DATA.md](DATA.md)、[INSTALL.md](INSTALL.md)、[TESTING.md](TESTING.md)、[LINT.md](LINT.md)。

## 1. 技术栈

- Windows 10/11 x64、Rust 2021（workspace，`rust-version = 1.77`）。
- UI：Slint `1.19`（`backend-winit` + 默认 `renderer-software` 软件渲染；保留 `renderer-femtovg` 可通过 `SLINT_BACKEND=winit-femtovg` 选择），无 WebView2 / Tauri / 前端框架 / Node 构建链。
- 常驻后台：Win32 原生消息循环 + 隐藏窗口 + `Shell_NotifyIconW` 托盘；无异步运行时。
- 存储：SQLite（`rusqlite` bundled，WAL，schema v3），全部写入由后台 writer 线程串行执行。
- 通知：`windows` crate `UI_Notifications` WinRT Toast；AUMID 仍为 `com.liyi.screentime`。
- 网络：仅更新检查，`windows-sys` WinHTTP 匿名 GET GitHub latest；无 HTTP crate。
- 许可证：GPL-3.0-only。

## 2. 进程模型

| 进程 | 二进制 | 职责 |
| --- | --- | --- |
| 后台服务 | `ScreenTimeDaemon.exe` | 单实例常驻；采集/通知/更新检查、托盘、限额/久坐通知、唯一数据库写入者、命名管道服务、数据目录迁移与恢复重启、`--uninstall-cleanup` / `--install-shortcuts` |
| 面板 | `ScreenTime.exe` | 按需启动的 Slint 原生窗口；只读 SQLite 查询、通过命名管道发送写/运行时请求、原生文件对话框、`--export` 无头导出、调试 `--snapshot` |

- 启动顺序：用户或自启启动 `ScreenTimeDaemon.exe` → 托盘常驻，不自动打开面板。托盘左键 / 「打开面板」由 daemon 启动同目录 `ScreenTime.exe`。
- 启动面板时若管道不可用，`ScreenTime.exe` 自动拉起同目录 `ScreenTimeDaemon.exe` 并等待管道就绪。
- 关闭面板窗口只退出 UI，daemon 继续采集；托盘「退出」先刷写 writer，再向同目录 UI 的 `ScreenTimeUIHost` 隐藏窗口发送 `WM_CLOSE`，随后退出。
- 面板单实例：`Local\ScreenTime.UI` 互斥量；重复启动会向已有面板发送激活消息并退出。
- 后台单实例：`Local\ScreenTime.Daemon` 互斥量。

## 3. 代码结构（Cargo workspace）

| 路径 | 职责 |
| --- | --- |
| `crates/screentime-core` | 采集、SQLite/schema 迁移、writer、规则、限额/久坐、仪表盘聚合、建议、通知库解析、Win32 封装、导出、更新检查、路径/清理/自启、`state.rs`、`ipc.rs`、`api.rs`（daemon 命令实现）、`query.rs`（UI 只读查询） |
| `crates/screentime-daemon` | `main.rs` 启动/CLI；`host.rs` 隐藏窗口/单实例/退出与重启；`tray.rs` 托盘与原生菜单；`toast.rs` WinRT 通知；`pipe.rs` 命名管道服务与请求分发 |
| `crates/screentime-ui` | `main.rs` 启动/CLI/关闭；`controller.rs` 状态、轮询、对话框流程、回调；`host.rs` UI 单实例/激活/隐藏辅助窗口/标题栏深色；`dialog.rs` `IFileOpenDialog`/`IFileSaveDialog`；`ui/main.slint` 全部界面 |
| `assets/icons/` | 应用与托盘图标资源；`crates/screentime-ui/app-logo.png` 为界面品牌图标 |
| `installer/ScreenTime.nsi` | 独立 NSIS 安装/卸载脚本 |
| `tools/` | 便携版打包、图标生成、lint、卸载残留检查 |

## 4. IPC：命名管道 + 行分隔 JSON

- 管道名：`\\.\pipe\ScreenTimeDaemon`（开发隔离时为 `ScreenTimeDaemon.<hash>`）。
- UI 每次请求新建连接：`CreateFileW` → 写一行 JSON → 读一行 JSON → 关闭。协议定义在 `core::ipc`。
- 请求 `Request`（`cmd` 为 snake_case）：`ping`、`runtime`、`system`、`set_theme`、`set_paused`、`set_autostart`、`set_title_capture`、`set_notif_paused`、`set_retention`、`prune_now`、`save_rule`、`delete_rule`、`save_category`、`delete_category`、`set_limits_enabled`、`save_app_limit`、`delete_app_limit`、`set_sedentary`、`migrate_data_dir`、`set_update_check`、`check_update`、`flush`、`backup_data`、`restore_data`、`shutdown`。
- 响应：`{ ok, result?, error? }`。
- 纯读取（dashboard 页、`app_detail`、`manage_data`、`get_limits`、图标提取、导出、数据库侧设置）由 UI 打开只读连接直接查询；运行时状态（`paused`、`today_secs`、`system`、`collector_alive`、`update`、`sedentary_*`）经管道获取。
- 恢复备份：daemon 完成自动备份与覆盖后写响应，派生 `ScreenTimeDaemon.exe --restart-after <pid>`（等待旧进程退出并释放互斥量），自身退出；UI 检测管道断开后重连并刷新。
- 风险操作失败均返回 `error`；UI 在对应表单/Toast 显示中文错误，不崩溃。

## 5. 后台服务实现

### 5.1 Shared 状态（`core::state`）

- `writer: Writer`、`rules: RwLock<Rules>`、原子标志 `paused/title_capture/notif_paused/limits_dirty/sedentary_*`、`today_secs`、`collector_beat`、`sys: Mutex<SysSnapshot>`、`update: Mutex<UpdateState>`。
- 回调注入：`tray_refresh`（daemon 安装为向隐藏窗口投递 `WM_APP_REFRESH`）、`notify_sender`（daemon 安装为 WinRT Toast 发送）。

### 5.2 托盘（`daemon/tray.rs`）

- 隐藏顶层窗口类 `ScreenTimeDaemonHost`，`Shell_NotifyIconW` + 原生右键菜单。
- 菜单项与顺序：今日时长（禁用）、CPU·内存（禁用）、分隔线、可选「发现新版本 vX.Y.Z」、打开面板、暂停/恢复采集、开机自启：开/关、分隔线、退出。
- 左键打开面板；`TaskbarCreated` 时重新添加托盘图标；5 秒刷新 tooltip（今日时长优先按规则映射查询 DB，失败回退 `today_secs`）。
- 退出时刷写 writer、关闭同目录 UI、移除托盘图标与释放图标句柄。

### 5.3 面板（`crates/screentime-ui`）

- Slint 窗口：默认 1000×860，最小 960×620，原生标题栏；`DESIGN.md` 的靛蓝 token 与浅/深色在 `main.slint` 全局 `St` 中映射。主题模式 `system/light/dark` 存 DB；系统模式读取 `AppsUseLightTheme`，主题切换同步 `DwmSetWindowAttribute` 深色标题栏。
- 数据刷新：初始加载在后台线程拉起/连接 daemon 后回到事件循环加载；随后 2 秒系统状态、5 秒面板、30 秒设置（仅在窗口可见时）；图标在后台线程提取并回填模型。
- 交互：所有按钮/开关/表单走 Slint 回调 → `controller.rs` → IPC 或只读查询；耗时操作（更新检查、迁移、恢复、备份、导出、清理）在后台线程执行并通过 `slint::invoke_from_event_loop` 回主线程更新。
- 文件/目录选择用 Win32 `IFileOpenDialog`/`IFileSaveDialog`；确认框与选择器为 Slint 模态覆盖层。
- 隐藏辅助窗口类 `ScreenTimeUIHost` 接收 daemon 的 `WM_CLOSE` 与重复启动的激活消息。

### 5.4 通知与更新

- 启动时（非开发隔离）注册 `HKCU\Software\Classes\AppUserModelId\com.liyi.screentime`（DisplayName `屏幕使用时间` + IconUri 当前 daemon exe）；卸载清理删除；Toast 通过 `ToastNotificationManager::CreateToastNotifierWithId` 发送，失败仅写日志。
- 更新检查算法/边界保持不变（`core::update`）：默认开、启动约 10 秒后及每 24 小时检查；只接受正式更高的版本；只提示不下载安装。发现新版本时托盘增加对应菜单项，UI 顶栏设置红点与关于分区提示；`open_release` 用系统浏览器打开 Release URL。

## 6. 数据目录与开发隔离

- 默认 `%LOCALAPPDATA%\ScreenTimeData`；自定义指针 `HKCU\Software\ScreenTime\DataDir`；布局不变：`screentime.db`、`backups/`、`icons/`、`logs/`、`tmp/`。
- 启动时指针目录不可用或数据库打不开：中文原生 `MessageBoxW` 报错后退出，保留指针，不回退默认目录。
- 迁移/恢复逻辑仍由 `core::datadir` + `writer` 实现：校验目标 → 暂停写入 → `VACUUM INTO` + 复制目录 → 校验 → 写指针/重开连接 → 清理旧目录（失败保留旧根并清理目标）。
- 开发隔离：设置环境变量 `SCREENTIME_DATA_DIR` 时覆盖数据根（不读写真实指针），并给互斥量、管道名、UI 辅助窗口名追加数据根 FNV-1a 哈希后缀；同时跳过 AUMID 注册与真实指针写入。正常运行时无后缀、行为与旧版一致。

## 7. 构建与检查

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release --workspace
```

- 产物：`target\release\ScreenTime.exe`（UI）与 `target\release\ScreenTimeDaemon.exe`。
- 便携包：`powershell -ExecutionPolicy Bypass -File tools\package-portable.ps1 -Version 1.2.0` → `dist\ScreenTime_1.2.0_x64-portable.zip`（含 `ScreenTime/ScreenTime.exe`、`ScreenTime/ScreenTimeDaemon.exe`、`ScreenTime/LICENSE`）。
- 安装包：`powershell -ExecutionPolicy Bypass -File tools\build-installer.ps1 -Version 1.2.0`（需本机安装 NSIS；输出 `dist\ScreenTime_1.2.0_x64-setup.exe`）。

## 8. 与旧 Tauri 版的对应关系

- Tauri/WebView2 前端 `ui/index.html`、`ui/style.css`、`ui/app.js`、`src-tauri/` 已在本分支移除；旧实现可从 `main` 历史恢复。
- 所有 v1.2.0 口径与边界保持：schema v3 与备份、规则优先级与读时映射、`today_fg`、周/月翻页与选中清除、限额阈值不补发、久坐重置、更新检查窗口、指针不可用中文报错、卸载默认保留数据仅勾选/参数删除、全新安装版首次默认自启、便携版不自动开启自启。
