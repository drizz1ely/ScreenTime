# ScreenTime 从零复刻清单

> 适用分支 `feat/slint-ui`（两进程原生 Rust 架构）；产品边界见 [PRODUCT.md](PRODUCT.md)，架构与 IPC 见 [ARCHITECTURE.md](ARCHITECTURE.md)，存储/采集/查询算法见 [DATA.md](DATA.md)，安装见 [INSTALL.md](INSTALL.md)，验收见 [TESTING.md](TESTING.md)。

按顺序执行，可复现当前分支：

1. **创建 Cargo workspace**
   - `crates/screentime-core`（lib）、`crates/screentime-daemon`（bin `ScreenTimeDaemon`）、`crates/screentime-ui`（bin `ScreenTime`，`slint-build` + Slint 1.19 `backend-winit`/`femtovg`/`software`）。
   - 版本 1.2.0，edition 2021，license `GPL-3.0-only`；release profile `opt-level="s"`、LTO、`codegen-units=1`、`strip`、`panic="abort"`。
   - 图标资源 `assets/icons/`，界面品牌图标 `crates/screentime-ui/app-logo.png`。

2. **实现核心库模块（core）**
   - `paths.rs`：默认 `%LOCALAPPDATA%\ScreenTimeData` + `HKCU\Software\ScreenTime\DataDir`；`SCREENTIME_DATA_DIR` 开发隔离与 FNV-1a 实例后缀；`logs`。
   - `db.rs`：[DATA.md](DATA.md)「1.3 完整 schema」（v3 + `app_limits`）；WAL、busy_timeout、upsert、显示名/分类、valid_days、today_total、v1→v2/v2→v3 `VACUUM INTO` 备份迁移、`backup_to`/`validate_backup`。
   - `writer.rs`：单写入线程 mpsc 串行执行采集批次、通知、设置、规则/分类、限额、清理、flush/shutdown、数据目录迁移。
   - `win.rs`：前台窗口/进程名/路径、空闲、ToolHelp32 进程扫描、UWP 子进程、CPU/内存/自身开销、置前、图标提取、`message_box_error`、`open_url`。
   - `collector.rs`：事件驱动 + 1 秒 tick、2 秒 flush、3 秒后台扫描、排除列表（含 `screentime.exe`、`screentimedaemon.exe`）、打开次数、每日限额累计/SedentaryTimer、系统采样写入 `Shared.sys`。
   - `notifier.rs`：WPN 库变化才只读复制解析；`rules.rs`/`dash.rs`/`advice.rs`/`export.rs`/`limits.rs`/`datadir.rs`/`autostart.rs`/`cleanup.rs`/`update.rs`/`reg.rs`/`icons.rs`。
   - `state.rs`：共享状态与托盘/通知回调注入；`ipc.rs`：管道协议与客户端；`api.rs`：daemon 命令实现；`query.rs`：UI 只读查询。

3. **实现 daemon（`crates/screentime-daemon`）**
   - `main.rs`：`paths::init`、CLI（`--restart-after`、`--install-shortcuts`、`--uninstall-cleanup [--keep-data]`）、单实例、坏数据目录/数据库中文 `MessageBoxW` 后退出、首次启动默认自启判定、加载设置、启动 writer、`host::run`。
   - `host.rs`：隐藏窗口类 `ScreenTimeDaemonHost`、`Shell_NotifyIconW` 托盘回调、`WM_APP_REFRESH`、退出时刷写 writer + 关闭同目录 UI（向 `ScreenTimeUIHost` 发送 `WM_CLOSE`）、单实例与重启等待、启动 UI。
   - `tray.rs`：7 项菜单与 5 秒 tooltip 刷新；`toast.rs`：WinRT Toast；`pipe.rs`：命名管道服务与请求分发（恢复备份后派生 `--restart-after` 并退出）。

4. **实现 UI（`crates/screentime-ui`）**
   - `main.rs`：`--export` 无头导出、`--snapshot` 调试截图、UI 单实例/激活、隐藏辅助窗口 `ScreenTimeUIHost`、关闭退出事件循环。
   - `host.rs`：UI 单实例、重复启动激活已有面板、查找自身 Slint 窗口、`DwmSetWindowAttribute` 深色标题栏。
   - `dialog.rs`：`IFileOpenDialog`/`IFileSaveDialog`（选目录、选备份、保存备份）。
   - `controller.rs`：按需拉起 daemon、初始加载与 2/5/30 秒轮询（最小化暂停）、只读查询、IPC 写操作、后台线程耗时操作、图标异步加载、全部 Slint 回调与确认/选择器状态。
   - `ui/main.slint`：按 [../DESIGN.md](../DESIGN.md) 还原 v1.2.0 主面板（hero、时间轴、指标、应用列表/详情、系统状态、通知来源、建议）、设置 6 分区、模态确认/选择器、Toast、三态主题 token。

5. **清理与打包**
   - 删除 `src-tauri/`、旧 `ui/`、`package*.json`；`installer/ScreenTime.nsi` 保留中文快捷方式/静默参数/卸载数据复选框/兜底清理/LICENSE 行为。
   - 更新 `tools/package-portable.ps1`（两个 exe + LICENSE）、`tools/lint.ps1`、`tools/verify.ps1`、`.github/workflows/ci.yml`。

6. **验收**
   - `cargo fmt --all --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`cargo build --release --workspace`。
   - 隔离数据目录下验证：daemon 启动/托盘/采集、UI 首次加载与截图、IPC 写入与只读查询一致、数据目录迁移、备份/恢复自重启、卸载保留/删除分支（勿对真实数据操作）。
   - 人工矩阵与已知未验证项见 [TESTING.md](TESTING.md)。
