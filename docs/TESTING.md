# ScreenTime 测试与验收

> 用途：记录自动化覆盖、当前分支验证结果、性能测量、人工验收矩阵与未验证项。
> 状态口径：本文区分「已自动验证」「本次分支已执行」「未验证」；未执行的验收不得在交付或发布说明中声称已验证。
> 相关文档：[PRODUCT.md](PRODUCT.md)、[ARCHITECTURE.md](ARCHITECTURE.md)、[DATA.md](DATA.md)、[INSTALL.md](INSTALL.md)、[LINT.md](LINT.md)、[CHANGELOG.md](CHANGELOG.md)。

## 1. 当前验证状态（feat/slint-ui 分支，版本号 1.2.0）

### 1.1 已执行并通过

- `cargo fmt --all --check` 通过。
- `cargo clippy --workspace --all-targets -- -D warnings` 通过（无 warning）。
- `cargo test --workspace`：`screentime-core` 44 个测试全部通过（含历史回归：导出 v1 无 sessions 表、`today_fg`、周/月翻页与边界、无记录禁用双箭头、选中过滤、规则映射、v1→v2 / v2→v3 迁移与备份、限额/久坐、更新检查过滤与失败状态、数据目录校验与迁移回滚、清理保留/删除分支）。daemon/UI 为二进制 crate，无额外单测（0 tests）。
- `cargo build --release --workspace`：构建成功，产物 `target\release\ScreenTime.exe`（12,527,104 字节 / 11.95 MiB）与 `target\release\ScreenTimeDaemon.exe`（2,257,408 字节 / 2.15 MiB）（性能测量见 §2）。
- `tools/package-portable.ps1 -Version 1.2.0` 执行成功，生成 `dist\ScreenTime_1.2.0_x64-portable.zip`（7,840,867 字节，SHA-256 `15c53f34a7201ed8d3ac7cfb33df6a7bde91311ee8092b6330a9f73c5c7312d4`）；zip 显式条目核对为 `ScreenTime/ScreenTime.exe`、`ScreenTime/ScreenTimeDaemon.exe`、`ScreenTime/LICENSE`；隔离目录解压启动 smoke test：UI 窗口出现、`ScreenTimeDaemon.exe` 进程存活、生成 `screentime.db`、未写入开机自启 Run 项。
- 隔离数据目录实测（`SCREENTIME_DATA_DIR` 指向临时目录，未触碰真实 `%LOCALAPPDATA%\ScreenTimeData` 与真实指针/AUMID）：
  - 启动 daemon：`logs/app.log` 记录 daemon started / collector started；托盘图标创建；`--snapshot` 启动 UI 可自动拉起/连接 daemon。
  - 命名管道 IPC 实测：`runtime`、`system`、`set_paused`、`set_theme`、`save_category`、`save_rule`、`save_app_limit`、`manage_data`、非法命令错误响应均返回正确 JSON。
  - 数据目录迁移：`migrate_data_dir` 返回 `ok:true`，目标目录生成 `screentime.db`；后续 `runtime` 仍可用。
  - 备份：`backup_data` 生成可读备份文件；恢复：`restore_data` 返回自动备份路径 `pre-restore-*.db`，旧 daemon 退出并由新 daemon 接替（`started_at` 变化、管道重连成功）。
  - UI 截图实测（Slint `--snapshot`）：主面板与设置 `general` / `limits` / `data` / `apps` / `about` 均正常渲染，检查并修正了布局宽度/徽章拉伸/列表分隔线/表单图标等问题；数据来源为隔离测试库种子数据。
- 便携包脚本 `tools/package-portable.ps1` 待 release 产物生成后执行（见 §2）。

### 1.2 本次未验证（不得宣称完成）

- **NSIS 安装包构建与实机安装/卸载**：本机未安装 `makensis`，`installer/ScreenTime.nsi` 未编译、未执行；干净安装、覆盖升级（含 v1→v2→v3）、卸载勾选/未勾选、静默 `/S` `/NS` `/UPDATE` `/DELETEAPPDATA`、`tools/verify.ps1` 全 0 均未实机验证。
- **Windows 原生通知实机投递**：限额/久坐 WinRT Toast（含 AUMID 图标/名称）未在真实桌面会话中触发验证；仅编译通过。
- **系统浏览器打开 Release / GitHub 项目**：未实机点击验证。
- **坏数据目录指针 / 坏数据库中文原生 `MessageBoxW`**：代码路径保留，未实机验证。
- **原生文件/目录对话框**（选择导出目录、备份保存、恢复选择、更改目录/恢复默认）：代码已编译，未实机点击验证。
- **托盘菜单各项点击/退出关闭 UI/左键打开面板**：代码已实现，未实机逐项点击验证（托盘图标创建已随 daemon 启动出现）。
- **UI 交互完整回归**：表单校验、下拉选择器、确认框、规则/分类/限额增删改、翻页/选中/应用详情展开、主题切换标题栏深色、最小化暂停轮询等未逐项自动化点击验证。
- **开机自启首次默认开启判定与 HKCU Run 实机写入**：逻辑保留但未在隔离安装环境验证（开发模式跳过真实指针/AUMID，不写自启）。
- **24 小时常驻与长时稳定性**、Windows 不同通知库结构、DPI 多缩放实机目视检查；便携版完整交互与关闭流程未单独复测（同二进制关闭流程已在 release 直接运行下验证）。
- **性能预算**：仅 Release 构建后一次性测量（§2）；长时间平均 CPU/内存稳定性未做 24 小时采样。

## 2. 性能预算与实测（feat/slint-ui）

预算（设计目标，非实测值）：daemon 工作集 < 8 MB、平均 CPU < 0.1%、单二进制 < 3 MB；UI 工作集 < 60 MB、冷启动 < 400 ms、关闭后为 0。以下为 Release 构建（`cargo build --release --workspace`）在本机的实测记录；测量方法：进程启动/空闲后读取 `Win32_Process` 工作集与 `ReadProcessMemory` 计数，UI 冷启动从 `CreateProcess` 到 `--snapshot` 截图落盘（含 daemon 启动与首次加载），时间为近似值。

| 指标 | 预算 | 实测 | 结论 |
| --- | --- | --- | --- |
| daemon 二进制 | < 3 MB | 2.15 MiB（2,257,408 字节） | 满足 |
| UI 二进制 | 未列（参考） | 11.95 MiB（12,527,104 字节） | 记录 |
| daemon 内存（空闲 20 秒后） | 工作集 < 8 MB | 私有工作集 2.56–3.85 MB；总工作集 13.35–18.64 MB（含共享系统 DLL 页） | 私有口径满足；总工作集偏高如实记录 |
| daemon CPU | 平均 < 0.1% | 空闲 20 秒采样 0.25 s CPU：单核 1.25%，按 16 逻辑核折算总 CPU 0.078% | 按系统总 CPU 口径 <0.1%；单核口径未达 0.1%，如实记录 |
| UI 内存（打开 2 秒后） | < 60 MB | 默认软件渲染：总工作集 35.57 MB，私有 15.37 MB | 满足 |
| UI 冷启动 | < 400 ms | 默认软件渲染：68 ms（另一次 154 ms）至主窗口句柄可见；femtovg 模式约 2178 ms | 软件默认满足 |
| UI 关闭后 | 0 进程 | 通过主窗口 `WM_CLOSE` 关闭：UI 退出，`ScreenTime` 进程数 0，daemon 仍为 1 | 满足 |

- **渲染器选择**：默认使用 Slint 软件渲染器（`winit` + `software`）：与 femtovg 截图视觉一致，显著降低启动时间与内存；仍保留 femtovg，可设置 `SLINT_BACKEND=winit-femtovg` 强制使用（本机 femtovg 实测窗口可见约 2.18 s、总工作集 184.79 MB、私有 253.98 MB，未达预算，因此不作为默认）。
- **未验证的性能项**：UI 打开后的 CPU 占用（采样窗口约 2.5% 单核，包含首次渲染/轮询，未做长时均值）、24 小时常驻平均 CPU/内存、不同 GPU/DPI 缩放环境下的启动与内存。

> 测量方法：Release 二进制、`SCREENTIME_DATA_DIR` 隔离数据目录；UI 冷启动为 `Start-Process` 到进程主窗口句柄可见的墙钟耗时；内存读取 `WorkingSet64`（总工作集）与 `PrivateMemorySize64`（私有提交）；daemon CPU 用 `TotalProcessorTime` 增量除以墙钟耗时（单核口径 100% = 1 核满载，系统总 CPU 口径按 16 逻辑核折算）。

## 3. 自动化测试与回归覆盖

基础命令与 CI 门禁见 [LINT.md](LINT.md)。提交前至少保证：

- `cargo fmt --all --check` 通过。
- `cargo clippy --workspace --all-targets -- -D warnings` 通过。
- `cargo test --workspace` 全绿（44 个 core 测试）。
- 涉及发布行为时 `cargo build --release --workspace` 通过。

必须保留的回归测试与覆盖：

- v1.0.2 基线：v1→v2 迁移、upsert、桶聚合/`sel` 过滤、规则映射、建议规则、`dt`/时钟、通知解析、CSV 转义、保留期清理、合并撤销（含 `exports_v1_database_without_sessions_table` 等导出兼容测试）。
- v1.1.0 日历与翻页：`calendar_week_and_month_pages`、`no_records_disables_both_arrows_and_ignores_anchor`、`today_fg_is_independent_of_page_and_sel`、`week_prev_next_navigation_and_boundaries`、`app_detail_fills_zero_days_and_history_anchor`、`today_fg_sums_all_hours_of_today`、`sel_filter_limits_apps`、`rules_apply_to_apps_and_metrics`。
- v1.1.1 卸载数据保护：`cleanup::tests::keep_data_preserves_history_and_cache_dirs`、`cleanup::tests::delete_data_removes_history_and_cache_dirs`。
- v1.2.0：v2→v3 备份与幂等、备份失败中止；更新版本比较/draft/prerelease 过滤/失败保留状态/手动错误可见；限额阈值/每 30 分钟重复/多应用/跨天/恢复不补发/规则映射/总开关；久坐触发循环与所有重置条件/范围；数据目录校验/迁移成功切换根/失败保留旧根与清理目标/清理标记；全新安装版自启条件；AUMID 解析；schema v3 与导出/备份/恢复校验。

## 4. 新增引擎/架构相关验证建议（实机发布前）

- 两进程：打开/关闭 UI 多次，确认 daemon 进程保持唯一且数据库持续写入；托盘「退出」后 `ScreenTime.exe` 与 `ScreenTimeDaemon.exe` 均退出。
- 恢复备份：UI 触发恢复后确认 daemon PID 变化、UI 重连成功、数据为备份内容且自动备份存在。
- 开发隔离：`SCREENTIME_DATA_DIR` 下管道/互斥量后缀生效，不读写真实指针、不写 AUMID。
- 数据迁移后重启 daemon 仍使用新指针目录（真实模式，非开发环境），UI 重建只读数据根。

## 5. 人工验收矩阵（沿用 v1.2.0 行为，状态：未验证 unless noted）

| 编号 | 测试 | 预期 |
| --- | --- | --- |
| 1 | 默认安装 | 安装至 `%LOCALAPPDATA%\ScreenTime`，两个 exe 与 LICENSE 存在，无需管理员 |
| 2 | 自定义盘安装 | 可改到 D 盘，快捷方式目标为 `ScreenTime.exe` |
| 3 | 首启 | 面板快速出现，无长时间白屏；daemon 托盘常驻；全新安装版默认自启 |
| 4 | 前台统计 | 切换应用 1–2 秒内反映 |
| 5 | 后台统计 | 白名单/今日应用后台时长增加 |
| 6 | 空闲 | 5 分钟无输入后停止计时 |
| 7 | 打开次数 | 切换应用计一次，持续前台不重复 |
| 8 | 通知 | 今日通知条数与系统通知中心一致 |
| 9 | 时间轴 | 今天/本周（周一至周日）/本月（自然月 28–31 天）切换正确 |
| 10 | 过滤 | 点击柱子过滤指标/应用/通知，再点取消；翻页/切回当前/切换范围清除选中 |
| 11 | 详情 | 点击应用展开 96px 分时/分日图；周/月按页内每天补零 |
| 11b | 翻页 | 整页随翻页切换，最早记录与当前页禁用对应箭头；无记录左右均禁用；非当前页显示「回到今天/本周/本月」 |
| 12 | 系统状态 | CPU/内存与任务管理器误差合理 |
| 13 | 托盘 | 左键开面板，右键 7 项菜单全可用（含暂停/自启/退出与可选新版本项） |
| 14 | 自启 | 开启/关闭写入/删除 HKCU Run（目标 `ScreenTimeDaemon.exe --autostart`） |
| 15 | 二次启动 | 再次启动 UI 只唤起已有面板；daemon 始终单实例 |
| 16 | 关闭面板 | UI 退出、daemon 继续采集；托盘退出全部退出 |
| 17 | 卸载 | 勾选/不勾选「删除应用程序数据」分别删除/保留历史；残留扫描全 0（安装目录含 LICENSE 已删除） |
| 18 | 重装 | 覆盖安装保留数据；卸载重装为全新数据 |
| 19 | 桌面快捷方式 | 完成页取消不创建；勾选只创建中文 `屏幕使用时间.lnk`，无英文 `ScreenTime.lnk` |
| 20 | 静默/被动/参数 | `/S`、`/P` 默认创建中文快捷方式；`/NS` 不创建；`/UPDATE` 保留已有快捷方式 |
| 21 | v2→v3 迁移 | 首次启动前自动 `VACUUM INTO` 到 `backups\pre-v3-*.db`；旧历史/规则/分类/设置保留；`user_version=3` 且存在 `app_limits` |
| 22 | 更新检查 | 默认开启；启动约 10 秒后及每 24 小时请求官方 latest；只接受正式非 draft/prerelease 更高版本；发现更高版本设置红点 + 托盘项，点击系统浏览器打开 Release；自动失败静默、手动失败提示；关闭后清除提示；不自动下载安装 |
| 23 | 每日应用限额 | 默认关；总开关开后可设 1–1440 整数；仅前台 `usage_minute.fg` 且规则映射；首次超限通知、之后每再累计 30 分钟重复；跨天清零；重启从 DB 恢复且不补发已过阈值；仅通知不阻断 |
| 24 | 久坐提醒 | 默认开 60 分钟（15–240 整数）；连续活跃达到阈值通知后重新计时循环；空闲 ≥5 分钟、锁屏、休眠/唤醒、暂停采集、改分钟重置；重启从 0 开始 |
| 25 | 数据目录迁移 | 更改到空/不存在目录：自动创建、暂停写入、快照+复制、校验、写指针、重开连接、删旧目录，无需重启且数据一致；同目录/父子嵌套/非空被拒绝；失败清理目标并保留旧目录与连接 |
| 26 | 恢复默认与坏指针 | 「恢复默认目录」迁回默认根并清除 `DataDir` 值；坏目录/数据库：中文原生 `MessageBoxW` 提示后退出，保留指针不回退 |
| 27 | 新装默认自启 | 全新安装版首次启动写入 HKCU Run 并写 `autostart=1`；升级、显式关闭 `autostart=0`、便携版不自动开启 |
| 28 | 窗口与设置布局 | 默认窗口 1000×860、最小 960×620；设置 6 分区顺序：通用 → 采集与通知 → 提醒与限时 → 数据 → 应用管理 → 关于；关于隐私文案含「仅更新检查联网」 |
| 29 | 自定义目录卸载 | 勾选删除数据或 `/DELETEAPPDATA`：删除当前数据根（含自定义）、指针、AUMID、旧版缓存；未勾选或 `/keep-data`：保留数据根、指针与旧版缓存；exe 缺失时 NSIS 兜底仍能按指针删除自定义目录；`verify.ps1` 全 0 |
| 30 | 通知 AUMID | 启动时写入 `HKCU\Software\Classes\AppUserModelId\com.liyi.screentime`（DisplayName 屏幕使用时间 + IconUri 当前 daemon exe）；限额/久坐通知显示正确应用名与图标；卸载后注册表项为 0 |
| 31 | 两进程界面 | Slint 面板全页面与设置 6 分区视觉/文案一致；关闭面板只退出 UI；daemon 托盘常驻；原生文件对话框可用；三态主题同步标题栏深色 |
| 32 | 性能 | daemon 与 UI 资源占用满足 §2 预算/实测记录，未测项如实标注 |

## 6. 发布前检查清单

- `cargo fmt --all --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`、`cargo build --release --workspace`。
- `tools/package-portable.ps1 -Version 1.2.0` 重跑，zip 包含 `ScreenTime.exe`、`ScreenTimeDaemon.exe`、`LICENSE`；隔离解压 smoke test（daemon 存活、生成 `screentime.db`、不自动开启自启）。
- NSIS 安装包在具备 `makensis` 的环境构建并完成安装/升级/卸载矩阵；`tools/verify.ps1` 全 0。
- 实机通知、更新检查、恢复备份、数据目录迁移、坏指针错误框、原生对话框与托盘逐项验收并回填本文件。
- README/docs/DESIGN 与 Release 说明一致；哈希与 `SHA256SUMS.txt` 对应。
