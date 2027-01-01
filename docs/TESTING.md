# ScreenTime 测试与验收

> 用途：记录当前自动化覆盖、人工验收矩阵、卸载残留验证与发布前检查。  
> 状态口径：本文区分「已自动化验证」「人工待验证」「历史记录」；未执行的人工验收项不得在交付或发布说明中声称已验证。  
> 相关文档：当前功能口径见 [PRODUCT.md](PRODUCT.md)，实现见 [ARCHITECTURE.md](ARCHITECTURE.md)、[DATA.md](DATA.md)、[INSTALL.md](INSTALL.md)；本地检查命令与 CI 门禁见 [LINT.md](LINT.md)；版本变化见 [CHANGELOG.md](CHANGELOG.md)。

## 1. 当前验证状态

截至 2026-12-30（v1.2.0）：

- 已实现：schema v3（`app_limits` + `pre-v3-*.db` 备份）、WinHTTP 更新检查与手动/自动状态、每日应用限额与久坐计时/通知、AUMID 注册与卸载清理、数据目录指针/启动坏指针原生错误框/无缝迁移/残留清理标记、新装安装版首次自启判定、6 分区设置 UI 与 1000×860 默认窗口、NSIS/`verify.ps1` 对应更新。
- 自动化：`cargo test --manifest-path src-tauri/Cargo.toml` 共 43 个测试全部通过（含 v2→v3 迁移与幂等/备份失败、版本比较与 Release 过滤、自动失败保留状态/手动错误、限额阈值/+30 重复/跨应用/恢复不重发/规则映射、久坐触发循环与重置/范围校验、数据目录校验与迁移成功/失败回滚、全新安装自启条件）；`node --check ui/app.js`、`node --check ui/theme-init.js` 通过；`cargo build --release` 与 `npx tauri build` 成功（release exe 约 5.42 MB，NSIS 安装包 `ScreenTime_1.2.0_x64-setup.exe` 约 2.08 MiB）。
- 未执行/待人工验收：实机 Windows 通知（限额/久坐）投递、真实网络下的 GitHub 更新检查与托盘项/红点、坏指针原生错误框、数据目录迁移对话框端到端、新装/升级/便携自启实测、卸载残留扫描与 AUMID 清理实机、1000×860 实机窗口与 6 分区截图；README 主面板截图未重拍。

## 2. 自动化测试与回归覆盖

基础检查命令与 CI 门禁见 [LINT.md](LINT.md)；提交前至少保证：

- `cargo test --manifest-path src-tauri/Cargo.toml` 全绿；
- `node --check ui/app.js`、`node --check ui/theme-init.js` 通过；
- 涉及发布或安装行为时 `cargo build --release --manifest-path src-tauri/Cargo.toml` 或 `npx tauri build` 通过。

必须保留的回归测试与覆盖：

- v1.0.2 基线：v1→v2 迁移、upsert、桶聚合/`sel` 过滤、规则映射、建议规则、`dt`/时钟、通知解析、CSV 转义、保留期清理、合并撤销（包含 `exports_v1_database_without_sessions_table` 等既有导出兼容测试）。
- v1.1.0 日历与翻页：`calendar_week_and_month_pages`、`no_records_disables_both_arrows_and_ignores_anchor`、`today_fg_is_independent_of_page_and_sel`、`week_prev_next_navigation_and_boundaries`、`app_detail_fills_zero_days_and_history_anchor`，以及 `today_fg_sums_all_hours_of_today`、`sel_filter_limits_apps`、`rules_apply_to_apps_and_metrics`。
- v1.1.1 卸载数据保护：`cleanup::tests::keep_data_preserves_history_and_cache_dirs`、`cleanup::tests::delete_data_removes_history_and_cache_dirs`。
- v1.2.0 新增与保留：
  - 迁移：v2→v3 自动生成 `pre-v3-*.db` 且旧数据完整；幂等重复启动不重复建表/备份；备份失败中止迁移。
  - 更新：版本比较（`v1.2.0`、`1.2.10`、带 prerelease 后缀、非法 tag）、draft/prerelease 过滤、失败保留旧状态、手动错误可见。
  - 限额：阈值首次触发、+30 分钟重复、多个应用独立、跨天清零、启动从 DB 恢复且不重发已过阈值、规则映射影响、总开关关闭不通知。
  - 久坐：累计到阈值触发并归零循环；空闲 ≥5 分钟、锁屏、休眠/唤醒、暂停采集、修改分钟数触发重置；重启从 0 开始；越界分钟拒绝。
  - 数据目录：校验函数拒绝同目录、父/子嵌套、非空目录、文件路径；迁移成功切换根且数据一致；失败清理目标保留旧根；清理标记下次启动重试。
  - 自启：全新安装版自动开启；升级、`autostart=0`、便携版不自动开启。
  - 通知：AUMID 注册与卸载清理（可在隔离/临时注册表值测试下验证）；通知失败不影响采集。

## 3. 功能验收矩阵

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
| 21 | v2→v3 迁移 | 首次启动前自动 `VACUUM INTO` 到 `backups\pre-v3-*.db`；旧历史、规则、分类、设置保留；`user_version=3` 且存在 `app_limits` |
| 22 | 更新检查 | 默认开启；启动约 10 秒后及每 24 小时请求官方 latest；只接受正式非 draft/prerelease；发现更高版本时设置按钮红点 + 托盘「发现新版本 vX.Y.Z」，点击系统浏览器打开 Release；自动失败静默、手动失败提示；关闭后停止并清除提示；不自动下载安装 |
| 23 | 每日应用限额 | 默认关；总开关开后可设 1–1440 整数；仅前台 `usage_minute.fg` 且规则映射；首次超限通知、之后每再累计 30 分钟重复；跨天清零；重启从数据库恢复当日累计且不重发已过阈值；仅通知不阻断应用 |
| 24 | 久坐提醒 | 默认开、60 分钟、15–240 整数；连续活跃达到阈值通知后重新计时并循环；空闲 ≥5 分钟、锁屏、休眠/唤醒、暂停采集时重置；重启从 0 开始 |
| 25 | 数据目录迁移 | 更改到空/不存在目录：自动创建、暂停写入、快照+复制、校验、写指针、重开连接、删旧目录，无需重启且数据一致；同目录/父子嵌套/非空目录被拒绝；失败清理目标并保留旧目录与旧连接 |
| 26 | 恢复默认与坏指针 | 「恢复默认目录」迁回默认根并清除 `DataDir` 值；启动时指针目录不可用或数据库打不开：中文原生 `MessageBoxW` 提示后退出，保留指针不回退 |
| 27 | 新装默认自启 | 全新安装版首次启动写入 HKCU Run 并 `autostart=1`；升级、显式关闭 `autostart=0`、便携版保持关闭/原状态 |
| 28 | 窗口与设置布局 | 默认窗口 1000×860、最小 960×620；设置 6 分区顺序：通用 → 采集与通知 → 提醒与限时 → 数据 → 应用管理 → 关于；关于隐私文案含「仅更新检查联网」 |
| 29 | 自定义目录卸载 | 勾选删除数据或 `/DELETEAPPDATA`：删除当前数据根（含自定义）、指针、AUMID、WebView2 缓存；未勾选或 `/keep-data`：保留数据根、指针与缓存；exe 缺失时 NSIS 兜底仍能按指针删除自定义目录；`verify.ps1` 全 0 |
| 30 | 通知 AUMID | 启动时写入 `HKCU\Software\Classes\AppUserModelId\com.liyi.screentime`（DisplayName 屏幕使用时间 + IconUri）；限额/久坐通知显示正确应用名与图标；卸载后注册表项为 0 |

## 4. 安装与卸载验证

静默安装到指定目录（`/D` 必须最后）：

```powershell
& ".\ScreenTime_1.2.0_x64-setup.exe" /S /D=D:\Program Files\ScreenTime
```

卸载残留扫描：

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tools\verify.ps1
```

`tools/verify.ps1` 检查以下项目（勾选「删除应用程序数据」或传 `/DELETEAPPDATA` 的完整卸载后所有项应为 0；未勾选时当前数据根、指针与 WebView2 缓存保留属预期）：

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

## 5. 发布前检查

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
- 默认窗口 1000×860、最小 960×620；设置 6 分区顺序正确
- 全新安装版首次启动默认开启开机自启；升级/显式关闭/便携版不自动开启
- v2→v3 升级前存在 `backups\pre-v3-*.db` 且历史数据完整
- 更新检查默认开、可关闭；有更新时设置红点与托盘项正确，点击用系统浏览器打开 Release 页面；不自动下载安装
- 每日应用限额首次超限与每 +30 分钟通知、跨天重置、启动恢复不重发；久坐提醒默认开、重置条件与循环正确；仅 Windows 通知不阻断
- 数据目录更改/恢复默认无需重启，失败保留原目录；启动时坏指针弹中文原生对话框后退出
- 卸载勾选删除数据时自定义数据根、指针、AUMID 与缓存全部清理；未勾选时数据根与指针保留；`tools/verify.ps1` 全 0

## 6. 实机验收注意

- 实机验证使用临时目录作为独立 `LOCALAPPDATA` 启动新构建，避免污染真实 `%LOCALAPPDATA%\ScreenTimeData`；验证前关闭/暂停本机旧版本进程，确认实际运行的是新构建路径和版本。
- 不要在真实数据上执行破坏性操作；验证 `HKCU\Software\ScreenTime`、`HKCU\Software\Classes\AppUserModelId\com.liyi.screentime` 与开机自启 Run 值前先导出备份，验证后恢复；卸载/安装/覆盖升级测试前保留回滚方式。
- 实机验证矩阵仍需人工覆盖的完整范围见 [AGENTS.md](../AGENTS.md) 与第 3 节功能验收矩阵；未实际执行的项目不得声称已验证。
