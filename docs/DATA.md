# ScreenTime 数据与统计

> 用途：描述数据存储、采集、通知解析、仪表盘聚合与本地建议的当前实现口径。  
> 相关文档：产品边界见 [PRODUCT.md](PRODUCT.md)；IPC、前端与窗口见 [ARCHITECTURE.md](ARCHITECTURE.md)；安装卸载见 [INSTALL.md](INSTALL.md)；验收见 [TESTING.md](TESTING.md)。

## 1. 数据存储

### 1.1 路径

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
- 指针存在但目标目录不可用或数据库无法打开时，启动阶段弹中文原生 `MessageBoxW` 错误对话框后退出；保留指针，不静默回退默认目录（见 1.7）。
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

### 1.2 SQLite 初始化

```rust
Connection::open(paths::db_path(&data_root))?;
conn.busy_timeout(Duration::from_secs(5))?;
pragma journal_mode = WAL;
pragma synchronous = NORMAL;
conn.execute_batch(SCHEMA)?;
```

数据库路径随当前数据根解析；写连接由 writer 独占，迁移时先暂停并关闭写连接，完成切换后在新数据根重开。

### 1.3 完整 schema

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
  app         TEXT PRIMARY KEY,
  display     TEXT,
  exe         TEXT,
  category    TEXT,
  first_seen  TEXT,
  last_seen   TEXT,
  merged_into TEXT
);

CREATE TABLE IF NOT EXISTS settings(k TEXT PRIMARY KEY, v TEXT);
CREATE TABLE IF NOT EXISTS state(k TEXT PRIMARY KEY, v TEXT);
CREATE TABLE IF NOT EXISTS heartbeat(id INTEGER PRIMARY KEY CHECK(id=1), ts TEXT, pid INTEGER, epoch INTEGER);

-- schema v2
CREATE TABLE IF NOT EXISTS sessions(
  id         INTEGER PRIMARY KEY,
  app        TEXT NOT NULL,
  title      TEXT,
  started_at INTEGER NOT NULL,
  ended_at   INTEGER,
  fg_secs    REAL NOT NULL DEFAULT 0,
  source     TEXT NOT NULL DEFAULT 'win'
);
CREATE INDEX IF NOT EXISTS idx_sessions_app_time ON sessions(app, started_at);

CREATE TABLE IF NOT EXISTS categories(
  id    INTEGER PRIMARY KEY,
  name  TEXT UNIQUE NOT NULL,
  color TEXT
);

CREATE TABLE IF NOT EXISTS app_rules(
  id      INTEGER PRIMARY KEY,
  kind    TEXT NOT NULL,
  pattern TEXT NOT NULL,
  action  TEXT NOT NULL,
  value   TEXT,
  UNIQUE(kind, pattern)
);

-- schema v3
CREATE TABLE IF NOT EXISTS app_limits(
  app           TEXT PRIMARY KEY,              -- 规范化小写 exe 名
  daily_minutes INTEGER NOT NULL CHECK(daily_minutes BETWEEN 1 AND 1440)
);
```

说明：

- `settings` 用于 `paused`（启动时恢复暂停状态）、`title_capture`、`notif_paused`、`retention_days`、`autostart`、`theme`（`system/light/dark`）、`update_check`（默认 `1`）、`limits_enabled`（默认 `0`）、`sedentary_enabled`（默认 `1`）、`sedentary_minutes`（默认 `60`）。`autostart` 记录最近一次用户/首次启动选择，实际是否自启仍以 HKCU Run 为准。
- `state` 用于待重试清理标记等内部状态（如迁移后旧目录未删净时的 `pending_cleanup_old_root`）；`heartbeat` 由 writer 在启动/flush/退出时写入 `ts/pid/epoch`。
- 当前 `PRAGMA user_version` 为 3：v2 新增 `sessions`、`categories`、`app_rules` 与 `app_meta.merged_into`，并支持保留期清理；v3 新增 `app_limits`。
- 规则仅按 exe 名小写匹配，`pattern` 为小写 exe 名（缺 `.exe` 自动补全）；`kind` = `ignore` | `allow_bg` | `category` | `rename` | `merge`。`sessions` 仅记录前台会话；开启标题采集后标题变化切段；启动时收尾崩溃遗留的未关闭会话。内置 8 个分类（浏览器/工作/工具/系统/社交/娱乐/游戏/其他）固定不可改删；自定义分类存 `categories`；删除被引用的自定义分类时同步清理对应 `category` 规则。合并/撤销同步维护 `app_meta.merged_into`；`ignore` 与 `merge` 互斥，禁止自合并、链式合并、合并到已被合并的目标。
- 不建 `web_usage_minute`，不做任何网站/域名统计。
- 保留期：`retention_days` 默认 0（永久）；可设 ≥30 天；清理 `usage_minute` / `active_minute` / `sessions` / `notifications`，启动时、跨天、修改设置后立即执行。
- 迁移与备份：
  - v1→v2：旧库（`user_version=0` 且存在 `usage_minute`）启动时自动迁移，迁移前 `VACUUM INTO` 备份到 `<data_root>\backups\pre-v2-*.db`。
  - v2→v3：升级前通过 `VACUUM INTO` 备份到 `<data_root>\backups\pre-v3-<时间戳>.db`；备份失败中止迁移并报错，不修改库。迁移保留 v2 全部表与数据及 v1→v2 既有路径（`pre-v2-*.db`），幂等且已为 v3 的库直接跳过；迁移在 writer 独占写连接上完成，只读连接在迁移后使用新 schema；事务失败保留旧库与备份，应用启动失败走原生错误提示（数据未破坏）。

### 1.4 写入规则

- `usage_minute`：`INSERT ... ON CONFLICT(ts, app) DO UPDATE SET fg=fg+excluded.fg, bg=bg+excluded.bg, opens=opens+excluded.opens`
- `active_minute`：同样累加 `seconds`。
- `app_meta`：首次写入 display/exe/category/first_seen/last_seen；冲突时只更新 `last_seen` 和 `exe`。
- `app_limits`：按 `app` upsert `daily_minutes`；删除按 `app`。写入经 UI → 命名管道 → daemon → writer；读取由 UI 打开只读连接直接查询，不从前端直连写库。
- 规则/分类/保留期清理/导出/备份/恢复等操作经 writer 或受控路径串行执行；规则在读取时映射，仪表盘、应用详情、建议、通知来源、托盘今日总时长、导出统一经 `Rules` 映射（`ignore` 隐藏统计与通知，`merge` → `rename` → `category` 可共存）。
- 采集线程每 2 秒或累计超过 200 条提交一次事务；锁屏/睡眠/时钟跳变/跨天/退出强制 flush；跨天时先 flush 再重置累加器与当日限额累计基准。
- 数据目录迁移期间 writer 暂停接收/执行写事务，迁移完成在新数据根重开连接后恢复；写失败只记日志，不阻塞采集循环。

### 1.5 显示名和分类

- `db::display_name(app)` 查 `NAME_MAP`；未命中时去掉 `.exe` 并把首字母大写。
- `db::category(app)` 查 `NAME_MAP`；未命中返回「其他」。
- 分类包括：浏览器、工作、工具、系统、社交、娱乐、游戏、其他。
- `is_entertainment` 仅当分类为「娱乐」或「游戏」。

### 1.6 有效天数

```sql
SELECT COUNT(*) FROM (
  SELECT substr(ts,1,10) AS day
  FROM active_minute
  GROUP BY substr(ts,1,10)
  HAVING SUM(seconds) >= 600
);
```

即：某天“在电脑前”累计 ≥ 10 分钟才算有效记录日。建议引擎用这个值判断 3 天门槛。

### 1.7 数据目录指针与迁移

数据根与指针：

- 默认数据根 `%LOCALAPPDATA%\ScreenTimeData`；用户选择的目录直接作为数据根，内部布局不变：`screentime.db`、`backups\`、`icons\`、`logs\`、`tmp\`。
- 注册表指针 `HKCU\Software\ScreenTime` 值 `DataDir`（REG_SZ，完整路径）；未设置或为空使用默认根；安装版与便携版共用同一指针。
- 指针读取在启动早期完成；启动时若指针目录不可用（不存在且无法创建/无权限/不可写）或数据库无法打开：在显示主窗口前弹出中文原生 `MessageBoxW` 错误对话框（包含路径与失败原因），用户确认后退出进程；保留注册表指针，不静默回退默认目录、不创建新库覆盖。

迁移流程（`choose_data_dir` / `restore_default_data_dir`）：

1. 「更改目录…」经原生目录对话框选择目标；「恢复默认目录」目标为默认根。
2. 目标校验：允许目标不存在（自动创建）或为空目录；拒绝目标等于当前数据根、目标是当前根的父目录或子目录（嵌套）、目标目录非空、目标路径是文件/无权限/盘符不可用；错误返回明确中文原因，不启动迁移、不改动任何数据。
3. 通过 writer 的 `mpsc` 通道发送迁移命令：暂停执行后续写事务（采集批次、通知、设置写入排队等待），确保迁移期间数据库不再变化。
4. 在目标根执行 `VACUUM INTO '<target>\screentime.db'` 生成一致性快照；复制旧根 `backups/`、`logs/`、`icons/`、`tmp/`（忽略临时锁文件与不存在的目录，`tmp` 中系统通知库临时副本可不复制/复制后校验）。
5. 校验目标库：`PRAGMA integrity_check` 通过、`user_version` 与源库一致、关键表行数一致（至少 `usage_minute`、`active_minute`、`notifications`、`sessions`、`settings`、`app_limits`）；校验失败视为迁移失败。
6. 写入注册表指针 `HKCU\Software\ScreenTime\DataDir`（恢复默认时删除该值）；关闭旧连接并在目标根重开 writer 连接与只读连接。
7. 恢复写队列，daemon 更新内存 `data_root`，UI 根据迁移响应同步更新自身只读连接的 `data_root`；不重启应用、不重载窗口。
8. 尝试删除旧数据根；若旧目录因文件占用/权限无法完全删除，在新数据根 `state` 表写入 `pending_cleanup_old_root=<旧路径>`，下次启动时重试删除并在成功后清除该记录（不得在启动时删除当前根）。
9. 任何在指针/连接切换之前的失败：关闭目标库连接、删除目标根中本次创建的文件与目录（若目标原本为空目录则恢复为空），保留旧数据根、旧指针与旧连接，恢复写队列，返回错误给 UI；不丢失原数据。
10. 迁移完成后的清理失败不回滚（数据已在新根就绪），只保留清理标记并记录日志。

## 2. 采集设计

### 2.1 前台采样

采集线程采用事件驱动 + 1 秒 tick 对账：

- 通过 `SetWinEventHook(EVENT_SYSTEM_FOREGROUND)` 监听前台切换；用隐藏消息窗口接收 `WTSRegisterSessionNotification` 会话事件与 `WM_POWERBROADCAST` 电源事件；定时 1 秒 tick 对账。
- 锁屏/睡眠/暂停/空闲关闭当前会话；`elapsed > 10s` 仍按 1 秒计，不补记空档；`dt = clamp(elapsed, 0, 3)`。
- 时钟跳变（墙钟与单调钟偏差 > 5 秒）：关闭当前会话、按跳变前时间落盘、重置日/缓存并写日志。
- 采集线程每次 tick 写入 `collector_beat` 心跳；writer 在启动、每次 flush、退出时写 `heartbeat` 表。

每次事件唤醒或 1 秒 tick 对账时：

1. 取 `GetForegroundWindow()`。
2. `GetWindowThreadProcessId` 得到 pid。
3. 如果 pid 是自身或 0，跳过。
4. `process_exe_name(pid)` 得到小写进程名，如 `msedge.exe`。
5. 如果进程是 `applicationframehost.exe`，尝试 `uwp_child_pid(hwnd)` 找到真正承载内容的子进程，避免所有 UWP 都算成 `ApplicationFrameHost`。
6. 如果进程名在排除列表，跳过。
7. 记录进程名到 `last_fg`，并缓存 exe 路径到 `app_meta`。

进程名缓存 15 秒；缓存超过 400 条时，在第 60 个 tick 清空。

### 2.2 空闲与离开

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

### 2.3 后台扫描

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

### 2.4 打开次数

- 只对前台应用计数。
- 当前台应用与 `last_fg` 不同时，`opens += 1`。
- 同一应用持续前台，`opens` 不增加。
- 前台为空（桌面、锁屏、自身面板、排除进程）时把 `last_fg` 置空；之后回到应用会重新计一次“打开”。
- 空闲超过 5 分钟也会导致前台为空，恢复后重新计一次。

### 2.5 自身和系统壳处理

- 自身进程 `ScreenTime.exe`、`ScreenTimeDaemon.exe` 及旧版本遗留的 WebView2 子进程不统计。
- 桌面、任务栏、开始菜单、搜索、输入法、锁屏、登录界面等系统壳不统计。
- 自身面板显示时不记录自己的前台时长；但“在电脑前”仍然计时（因为用户确实在用电脑）。

### 2.6 跨天与刷新

- 每 tick 检查 `Local::now()` 日期。
- 日期变化：
  1. flush 当前累加器；
  2. 新建空累加器；
  3. 清进程缓存；
  4. `last_fg=None`；
  5. `today_secs=0`；
  6. 从数据库加载新一天的 `today_apps`；
  7. 重置每日应用限额的当日累计与已触发阈值（见 2.8），久坐计时按连续使用规则继续或重置（见 2.9）。
- 每 2 秒 flush 一次：
  - `usage` 写入 `usage_minute`；
  - `active` 写入 `active_minute`；
  - `paths` 写入 `app_meta`。
- SQLite 事务提交失败只写日志，不阻塞采集循环。

### 2.7 CPU / 内存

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

### 2.8 每日应用限额

配置与存储：

- 总开关 `settings.limits_enabled`，默认 `0`（关）。
- 应用限额存 `app_limits(app, daily_minutes)`；`app` 为规范化小写 exe 名（缺 `.exe` 自动补全），`daily_minutes` 为 1–1440 整数。重复添加同一应用时更新分钟数。
- 校验：`daily_minutes` 必须为 1–1440 整数；`app` 需为合法 exe 名（缺 `.exe` 自动补全，允许从已记录应用选择或手输）；非法输入在表单字段下方行内报错且不保存。
- 限额仅对已启用开关后生效；关闭总开关保留规则与今日累计但不发通知。

累计与阈值口径：

- 只统计前台使用时长（`usage_minute.fg`），不含后台 `bg`；规则读时映射与仪表盘一致（`ignore` 不统计，`merge` 归并到目标应用，`rename`/`category` 只影响展示名/分类，不改变应用键）。
- 按自然日累计，跨天清零；同一应用按累计分钟数设置递增阈值：首次超过限额（累计 > `daily_minutes × 60` 秒）立刻通知 1 次，此后每再累计 30 分钟（即依次越过 `daily_minutes + 30k` 分钟，`k = 1, 2, …`）再通知 1 次；不同应用各自独立计数。
- 启动时从数据库恢复今日各应用累计并换算“下一个尚未越过的阈值”；已经越过的阈值不补发通知。总开关从关到开、规则变更或修改限额分钟数后同样以当前累计为基准，仅对之后新越过的阈值通知。
- 阈值判断由采集线程按 1 秒 tick 的 `dt` 驱动（并参考 `usage_minute.fg` 的落库累计，避免重启/跨天丢失）；发送通知走 daemon 侧 WinRT Toast（`core::notify` 回调注入），不经过 UI。
- 通知内容：标题「应用使用限额提醒」，正文包含映射后的应用显示名、当日累计前台时长与设定限额；仅发 Windows 原生通知，**不关闭、不阻止、不锁定应用**。通知发送失败只写日志。

### 2.9 久坐提醒

配置：

- `settings.sedentary_enabled` 默认 `1`（开）；`settings.sedentary_minutes` 默认 `60`，合法范围 15–240 整数（越界/非法拒绝保存并回退合法值）。

计时语义：

- 维护连续活跃使用计时器，仅在用户活跃使用电脑时累加（与采集活跃口径一致）。
- 以下任一情况将计时器重置为 0：键鼠空闲满 5 分钟（`idle_ms ≥ 300_000`）、锁屏、进入休眠/睡眠、系统唤醒、暂停采集（`paused=true`）、修改久坐分钟数或重新开启久坐提醒。
- 达到 `sedentary_minutes` 阈值时发送一次 Windows 原生通知（标题「久坐提醒」，正文提示已连续使用 N 分钟并建议起身活动），随后计时器重新从 0 开始下一轮；不依赖跨天清零。
- 计时器只保存在内存中，不写入数据库或设置；应用重启后从 0 开始。
- 发送失败只写日志，不影响采集；不阻断、不锁屏。

## 3. 通知采集

### 3.1 源文件和复制策略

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

### 3.2 表结构探测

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

### 3.3 过滤和去重

- `Type` 存在且非空、且不等于 `toast`（大小写不敏感）时跳过。
- `Id` 为空跳过。
- `ArrivalTime <= 0` 跳过。
- 去重键：`BootId:Id`，写入 `notifications.id` 主键，`INSERT OR IGNORE`。

### 3.4 时间转换

Windows `FILETIME` 是 100ns 单位、从 1601-01-01 开始：

```text
unix_seconds = arrival_time / 10_000_000 - 11_644_473_600
```

用 `Local.timestamp_opt(seconds, 0).single()` 转成本地时间，格式：

```text
YYYY-MM-DD HH:MM
```

### 3.5 AUMID 解析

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

### 3.6 通知来源显示名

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

### 3.7 标题提取

`Payload` 是 XML/类 XML 文本。简化解析：

1. 找到第一个 `<text`、`<Text` 或 `<TEXT`；
2. 找到其后的第一个 `>`；
3. 取到 `</text>`、`</Text>` 或下一个 `<`；
4. 反转义 `&amp; &lt; &gt; &quot; &#39; &apos;`；
5. 超过 80 个字符截断并加 `…`。

解析失败不报错，标题为空。

## 4. 仪表盘查询

### 4.1 范围与桶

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

### 4.2 选中时段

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

- 选中仅对当前显示页有效；UI 翻页、回到当前、切换范围时清空 `sel`，后端若收到不属于当前页的 `sel` 则按原规则过滤（UI 刷新时会检测 `sel` 不在当前页桶中并清除重取）。
- 选中会过滤下方指标、应用列表、通知来源与建议窗口（建议传入 `day_from..day_to`）。
- **不改变 Hero 的总时长**：Hero 始终是当前显示页（当前或历史周期）的总和。
- Hero 副标题同样使用整页的 `active_text` 和 `total_bg_text`，不与选中时段的指标混用。
- `today_bucket` 仅在当前显示页包含真实今天时存在对应的 `current=true` 桶；历史页为 `null`。
- `today_fg` 是真实今天所有前台时长（经规则映射），独立查询，不受 `sel` 与当前页影响。

### 4.3 总量

- `total` = 当前显示页所有桶的 `total` 之和（小时/日桶的前台）。
- `total_active` = 当前显示页所有桶的 `active` 之和。
- `total_bg` = 当前显示页所有桶的 `bg` 之和，用于 Hero 副标题保持「整页未过滤」口径。
- `total_notif` = 当前显示页所有桶的通知数之和。
- `today_fg` = 单独查询 `usage_minute WHERE day=今天`（按规则映射并过滤 ignore），不随页/`sel` 变化。

### 4.4 应用列表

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
- `color`：分类颜色
- `fg` / `bg` / `total`（total=fg）
- `fg_text` / `bg_text` / `total_text`
- `opens`
- `notif`：同窗口内该应用通知数
- `background_only`：fg ≤ 0 且 bg > 0
- `pct`：`fg / max_fg * 100`

进度条按最大前台时长归一化，不按总和。

### 4.5 指标行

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

### 4.6 通知来源

- 按 `notifications.app` 分组计数；
- 排序取前 8；
- 每个来源取最新 2 条非空标题；
- 返回 `app`、`name`、`count`、`titles`。

### 4.7 应用详情

`app_detail(app, range, anchor?)`（与 `dashboard` 共用 `resolve_page`，使用相同周期/边界/钳制）：

- `week` / `month`：
  - 取该页自然周（周一至周日 7 天）或自然月（整月 28–31 天），按 `day` 分组；
  - 返回 `mode="day"`，points 按页内每天补零，字段 `{key: YYYY-MM-DD, label, value: fg}`；
  - `week` 的 `label` 为 `周一`…`周日`；`month` 仅在 1 日及 5 的倍数日给数字标签，其余为空字符串。
- `today`：
  - 该页对应自然日 24 个小时，按小时分组；
  - 返回 `mode="hour"`，points 为 `{key: "YYYY-MM-DD HH:00", label, value: fg}`，仅 0/3/6/…/21 时给数字标签；
  - 没有数据的小时补 0。

应用详情图只画前台 `value`，高度 96px，由 Slint 柱形布局绘制（今天 24 柱、周/月按页内每天补零）。

## 5. 建议引擎

### 5.1 门槛

`valid_days = db::valid_days()`（见 1.6）。

- `< 3`：
  - `locked=true`
  - `items=[]`
  - 文案：`再用 N 天才能给建议（已记录 x / 3 天）`
  - 绝不生成虚构建议。

### 5.2 基线

- 统计窗口：`day_from..day_to`。
- 基线窗口：`day_from` 前 7 天。
- `base_app[app]` = 基线窗口内该应用 `SUM(fg)`。
- `base_days` = 基线窗口内 `active_minute` 有正记录的不同日期数。
- `base_div = max(base_days, 1)`。
- 应用基线均值 = `base_app[app] / base_div`。

### 5.3 规则与顺序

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
