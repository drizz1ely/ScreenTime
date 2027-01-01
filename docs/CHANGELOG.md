# ScreenTime 变更记录

> 用途：记录各版本的变更、迁移与验证结果。当前实现口径见 [PRODUCT.md](PRODUCT.md)、[ARCHITECTURE.md](ARCHITECTURE.md)、[DATA.md](DATA.md)、[INSTALL.md](INSTALL.md)；验收见 [TESTING.md](TESTING.md)。  
> 发布说明与安装包见 GitHub Releases 及对应版本 tag。

## 未发布 · feat/slint-ui（版本号仍为 1.2.0）

范围：架构迁移 — 从 Tauri 2 + WebView2 单进程改为「常驻后台 daemon + 按需 Slint 原生面板」两进程，产品行为、版本号（1.2.0）与 schema（v3）不变。

### 变更

- 新增 Cargo workspace：`crates/screentime-core`（核心库）、`crates/screentime-daemon`（`ScreenTimeDaemon.exe`）、`crates/screentime-ui`（`ScreenTime.exe`，Slint 1.19 winit 后端 + femtovg 渲染与软件回退）。
- 移除 `src-tauri/`、Tauri 配置/权限、`ui/` 原生 HTML/CSS/JS 与 npm/Node 构建链；图标资源迁移至 `assets/icons/`，界面品牌图标位于 `crates/screentime-ui/app-logo.png`。
- 后台 daemon：隐藏 Win32 消息循环窗口 + `Shell_NotifyIconW` 托盘（7 项菜单与动态版本项）、单实例互斥量、采集/通知/更新检查/数据目录迁移/恢复备份自重启、唯一 SQLite 写入者、WinRT Toast 通知（`windows` crate，AUMID 仍为 `com.liyi.screentime`）。
- 命名管道 IPC（`\\.\pipe\ScreenTimeDaemon`，行分隔 JSON）：UI 纯只读查询直接读 SQLite，写入与运行时状态走管道；恢复备份时 daemon 以 `--restart-after` 自我重启，UI 重连刷新。
- Slint 面板按 v1.2.0 设计 1:1 还原全部页面与设置 6 分区、三态主题与原生标题栏深色同步、危险操作确认与选择器、原生 Win32 文件/目录对话框、应用图标提取、后台线程处理耗时操作。
- 保留 v1.2.0 全部行为与边界：`today_fg`、周/月翻页与选中清除、规则读时映射、限额/久坐阈值与通知、更新检查仅提示不下载、数据目录指针与迁移失败回滚、坏指针中文原生错误框、卸载默认保留数据仅勾选/参数删除、AUMID 清理、全新安装版首次默认自启、便携版不自动开启。
- 新增开发隔离：`SCREENTIME_DATA_DIR` 覆盖数据根并为互斥量/管道/辅助窗口名追加哈希后缀，同时跳过 AUMID 注册与真实指针写入。
- 打包与 CI：`installer/ScreenTime.nsi` 独立 NSIS 脚本；`tools/package-portable.ps1` 打包 `ScreenTime.exe`、`ScreenTimeDaemon.exe`、`LICENSE`；`tools/lint.ps1`、`tools/verify.ps1`、`.github/workflows/ci.yml` 改为 workspace/原生检查。
- 验证：`cargo fmt --all --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`（44 个 core 测试）、`cargo build --release --workspace`；隔离数据目录下 IPC/迁移/备份/恢复自重启与截图实测（详见 `TESTING.md`）。安装包未在本机构建（无 NSIS），记为未验证。

## v1.2.0

范围：更新检查 / 应用限额 / 久坐提醒 / 数据目录迁移 / 新装默认自启 / 窗口宽度。

### 变更

- 信息架构与窗口：默认窗口 `1000×860`（最小 `960×620`），内容区在 960–1440 宽度自适应；设置改为 6 个固定分区「通用 → 采集与通知 → 提醒与限时 → 数据 → 应用管理 → 关于」；顶栏只保留设置按钮，新版本时显示 `--danger` 红点；关于页隐私文案统一为「仅更新检查联网」。
- 通知机制：新增 `tauri-plugin-notification = "2"`，仅 Rust 侧 `NotificationExt` 发送本机 Windows 原生通知；启动时幂等注册 `HKCU\Software\Classes\AppUserModelId\com.liyi.screentime`（DisplayName「屏幕使用时间」+ IconUri 当前 exe），`--uninstall-cleanup`（含 `--keep-data`）与 NSIS 兜底清理；发送失败只写日志。
- 更新检查：`settings.update_check` 默认 `1`；启动约 10 秒后首次、此后每 24 小时用 WinHTTP（`windows-sys` 的 `Win32_Networking_WinHttp`，不新增 HTTP crate）匿名 GET GitHub Releases latest，只接受正式非 draft/prerelease 的更高版本；自动失败静默、手动失败在关于页显示原因；只提示不自动下载/安装；设置红点与托盘「发现新版本 vX.Y.Z」项，点击用系统默认浏览器打开 Release 页面。
- 每日应用限额：`settings.limits_enabled` 默认 `0`；`app_limits(app, daily_minutes)` 校验 1–1440 整数；只统计当日前台 `usage_minute.fg`（经规则读时映射），跨天清零；首次超过限额通知一次，此后每再累计 30 分钟重复通知；启动/开关/规则/限额变化以当前累计为基准不追发已越过阈值；仅通知不阻断应用。
- 久坐提醒：`settings.sedentary_enabled` 默认 `1`、`sedentary_minutes` 默认 `60`（15–240 整数）；连续活跃达到阈值通知后归零循环；空闲 ≥5 分钟、锁屏、休眠/唤醒、暂停采集、修改分钟数或重新开启时重置；不持久化，重启从 0 开始。
- 数据目录：默认 `%LOCALAPPDATA%\ScreenTimeData`，用户级注册表指针 `HKCU\Software\ScreenTime\DataDir`（安装版与便携版共用）；支持「设置 → 数据」更改目录与恢复默认目录，校验目标（不存在/空目录允许，拒绝同目录、父子嵌套、非空目录、文件/不可写），经 writer 暂停写入 → `VACUUM INTO` 快照 + 复制 `backups/logs/icons/tmp` → 校验完整性与行数 → 写指针 → 重开连接 → 删旧目录（残留写 `pending_cleanup_old_root` 下次启动重试）；切换前失败清理目标并保留旧根；启动坏指针弹中文原生 `MessageBoxW` 错误框后退出，保留指针不静默回退。
- 新装安装版默认自启：仅当无 `autostart` 设置、全新数据根、运行于安装版时首次启动开启并写 `settings.autostart=1`；升级、显式关闭（`autostart=0`）与便携版不自动开启。
- schema v3：`user_version` 由 2 提升到 3，新增 `app_limits`；v2→v3 前 `VACUUM INTO` 备份到 `<data_root>\backups\pre-v3-*.db`，备份失败中止迁移，保留 v2 数据与 `pre-v2-*.db` 路径，迁移幂等。
- 卸载与残留清理：勾选「删除应用程序数据」或 `/DELETEAPPDATA` 时 NSIS 兜底读取 `DataDir` 指针删除自定义数据根、指针、AUMID 与 WebView2 缓存；未勾选或 `/keep-data` 保留数据根、指针与缓存；`tools/verify.ps1` 同步覆盖这些检查。
- 依赖与构建：release 产物约 5.42 MB，NSIS 安装包 `ScreenTime_1.2.0_x64-setup.exe` 约 2.08 MiB。

### 验证记录（2026-12-30）

- 自动化：`cargo test --manifest-path src-tauri/Cargo.toml` 共 43 个测试全部通过；`node --check ui/app.js`、`node --check ui/theme-init.js` 通过；`cargo build --release` 与 `npx tauri build` 成功。
- 自动化重点覆盖：v2→v3 迁移/幂等/备份失败、版本比较与 Release 过滤、自动失败保留状态/手动错误、限额阈值/+30 重复/跨应用/恢复不重发/规则映射、久坐触发循环与重置/范围校验、数据目录校验与迁移成功/失败回滚、全新安装自启条件、AUMID 注册/清理与通知失败不影响采集。
- 未执行/待人工验收：实机 Windows 通知投递、真实网络下更新检查与托盘/红点、坏指针原生错误框、数据目录迁移对话框端到端、新装/升级/便携自启、卸载残留扫描与 AUMID 清理实机、1000×860 实机窗口与 6 分区截图、README 主面板截图重拍。

## v1.1.1

范围：安装 / 卸载 / 快捷方式修复。

### 变更

- 卸载数据保护：`NSIS_HOOK_PREUNINSTALL` 读取「删除应用程序数据」勾选框状态或 `/DELETEAPPDATA`，仅此时删除数据目录与 WebView2 缓存；未勾选或静默卸载默认 `--uninstall-cleanup --keep-data`；`/UPDATE` 跳过整个清理 hook。
- 快捷方式与安装目录清理：交互式安装由完成页复选框决定是否创建中文快捷方式，不再无条件创建；静默/被动安装把 Tauri 英文快捷方式替换为中文并遵守 `/NS`、`/UPDATE`；卸载改用 `CheckIfAppIsRunning` + Restart Manager 只停止当前安装目录的 exe，不误杀便携版；`NSIS_HOOK_POSTUNINSTALL` 删除 `$INSTDIR\LICENSE` 并清理空安装目录。
- 旧版本升级保护：MUI 自定义 GUI init 在存在旧版本且版本不同时把 `$ReinstallPageCheck` 设为 2（「请勿卸载」），避免旧卸载器默认执行误删历史数据；同版本重装保持 Tauri 默认。
- 回归测试：`cleanup::tests::keep_data_preserves_history_and_cache_dirs`、`cleanup::tests::delete_data_removes_history_and_cache_dirs`；Rust 单测总计 27 个。

### 验证记录

- `cargo test --manifest-path src-tauri/Cargo.toml` 全绿；`node --check ui/app.js`、`node --check ui/theme-init.js` 通过。
- 发布前人工待覆盖：安装完成页快捷方式取消/勾选、卸载勾选/取消删除数据、`/NS` 与 `/UPDATE`、旧版本覆盖升级、`tools/verify.ps1`。

## v1.1.0

范围：日历范围 / 历史翻页 / 时间轴精修 / 96px 详情图 / 许可证变更。

### 变更

- 日历范围与翻页：范围按钮改为「今天 / 本周（周一至周日） / 本月（自然月）」；`dashboard` / `app_detail` 增加可选 `anchor`，按周期起始日对齐并钳制未来/最早记录边界；返回 `anchor`、`period_start`、`period_end`、`is_current`、`can_prev`、`can_next`、`prev_anchor`、`next_anchor`、`min_date`；整页数据随页切换，`today_fg` 仍独立取真实今天；`today_bucket` 仅真实今天/当前小时出现；翻页、回到当前、切换范围清空 `sel`；应用详情周/月按页内每天补零。
- UI 精修：固定 Y 轴（柱区右侧）+ 水杯柱、无图例；翻页箭头为与柱区同高（148px）的窄条；选中提示仅显示「已选…」；当前杯仅加深杯底；悬停/聚焦柱显示 `.bar-tooltip`；应用详情图 96px；全局非交互文本默认箭头光标且 `user-select: none`，输入区与 `#dataDirPath` 保留文本光标与选择。
- 许可证：自 v1.1.0 起由 MIT 改为 GPL-3.0-only（SPDX：`GPL-3.0-only`）；v1.0.2 及更早版本仍按 MIT。根 `LICENSE` 为 GPL v3 全文，npm/Cargo 元数据同步声明；NSIS 安装包显示许可页并写入 `LICENSE`，便携 zip 包含 `ScreenTime/ScreenTime.exe` 与 `ScreenTime/LICENSE`；源码通过公开仓库及版本 tag 提供。

### 验证记录

- 新增/保留单测：`calendar_week_and_month_pages`、`no_records_disables_both_arrows_and_ignores_anchor`、`today_fg_is_independent_of_page_and_sel`、`week_prev_next_navigation_and_boundaries`、`app_detail_fills_zero_days_and_history_anchor`，并保留 `today_fg_sums_all_hours_of_today`、`sel_filter_limits_apps`、`rules_apply_to_apps_and_metrics`。
- 前端语法检查：`node --check ui/app.js`、`node --check ui/theme-init.js` 通过。
- 发布前人工验收补充：跨年周显示两侧年份、最早/当前页箭头禁用、无记录双箭头禁用、历史页应用详情对齐、96px 详情图与键盘焦点柱 tooltip；`assets/readme/panel.png` 更新为 v1.1.0 时间轴与界面示例。

## v1.0.2

范围：事件采集 / 会话 / 读写分离 / 规则分类 / 数据管理 / 设置视图。

### 变更

- 数据模型 v2：`user_version=2`；旧库（`user_version=0` 且存在 `usage_minute`）首次启动先 `VACUUM INTO` 备份到 `backups/pre-v2-*.db` 再迁移；新增 `sessions`、`categories`、`app_rules`、`app_meta.merged_into`；仅按 exe 名小写匹配规则；内置 8 个分类固定不可改删；保留期 `retention_days` 默认 0，可设 ≥30 天并清理 `usage_minute` / `active_minute` / `sessions` / `notifications`；不建 `web_usage_minute`。
- 线程模型与采集：`SetWinEventHook(EVENT_SYSTEM_FOREGROUND)` + WTS 会话/电源事件 + 1 秒 tick 对账驱动采集；锁屏/睡眠/暂停/空闲关闭当前会话；时钟跳变（墙钟与单调钟偏差 >5 秒）关闭会话、按跳变前时间落盘、重置缓存并写日志；独立 writer 线程经 `mpsc` 串行处理所有写操作（每 2 秒或累计 >200 条落盘，异常/跨天/退出强制 flush，写 `heartbeat`）；读侧使用只读连接（WAL 并发读）；规则读时映射统一应用于仪表盘、详情、建议、通知来源、托盘与导出。
- IPC 与数据管理：新增设置/规则/分类/导出/备份/恢复/保留期清理等命令（完整清单见 [ARCHITECTURE.md](ARCHITECTURE.md) IPC 契约）；CLI 增加 `ScreenTime.exe --export [输出目录]` 无头导出；导出 `summary.csv` + `sessions.csv` + `export.json`（UTF-8 BOM、CSV 公式注入转义、通知不导出）；备份为 `VACUUM INTO` 一致性快照；恢复经完整性/版本校验、自动备份当前库后替换并重启；新增 `tauri-plugin-dialog`，CSP 从 `null` 收紧为明确最小策略。
- 设置视图与主题：支持主题三态（跟随系统/浅色/深色）并同步原生标题栏；窗口标题采集默认关闭且需显式开启；通知采集可单独暂停；规则/分类仅在设置视图管理；合并可撤销，`ignore` 与 `merge` 互斥，禁止自合并/链式合并/合并到已被合并目标。

### 验证记录

- `cargo test` 全绿：覆盖 v1→v2 迁移、upsert、桶聚合/`sel` 过滤、规则映射、建议规则、`dt`/时钟、通知解析、CSV 转义、保留期清理、合并撤销。
- `cargo build --release` 通过；`node --check ui/app.js` 通过。
- 旧库升级后历史总量/应用列表/有效日/建议口径一致（允许秒级误差），迁移前自动备份存在；事件驱动切换 <100ms 记录；休眠/锁屏不补记；时钟跳变有日志。
- 规则忽略/后台白名单/合并与撤销/改名/改分类生效；导出/备份/恢复往返一致、CSV 无公式注入、保留期清理正确、卸载前 NSIS 提示导出、`verify.ps1` 残留目标全 0；主题三态即时切换、原生标题栏同步、启动无闪烁；`Cargo.toml` 无 HTTP 客户端依赖、窗口标题默认不采集。
