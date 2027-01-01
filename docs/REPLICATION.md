# ScreenTime 从零复刻清单

> 用途：按顺序从空目录复刻当前版本行为，供独立实现与交叉验收使用。  
> 相关文档：产品边界见 [PRODUCT.md](PRODUCT.md)；架构与接口见 [ARCHITECTURE.md](ARCHITECTURE.md)、[DATA.md](DATA.md)、[INSTALL.md](INSTALL.md)；验收见 [TESTING.md](TESTING.md)。

按顺序执行，可复现当前版本：

1. **创建 Tauri 2 工程**
   - Rust edition 2021，binary 名 `ScreenTime`
   - `tauri.conf.json` 使用 [ARCHITECTURE.md](ARCHITECTURE.md)「1.4 tauri.conf.json 关键字段」的配置
   - `productName=ScreenTime`，窗口标题中文，`visible:false`
   - 准备 `icons/` 多尺寸资源

2. **实现路径和数据库**
   - `paths.rs`：默认 `%LOCALAPPDATA%\ScreenTimeData` + `HKCU\Software\ScreenTime\DataDir` 指针解析 + icons/logs/tmp；目录校验与迁移
   - `db.rs`：[DATA.md](DATA.md)「1.3 完整 schema」（v3，含 `app_limits`）；WAL；busy_timeout；upsert；显示名/分类；valid_days；today_total；v2→v3 `pre-v3-*.db` 备份迁移

3. **实现 Win32 封装**
   - 前台窗口、pid、进程名/路径
   - 空闲时间
   - ToolHelp32 进程列表（名称 + 路径映射）
   - UWP 子进程
   - CPU/内存/自身开销
   - 置前（ShowWindow + BringWindowToTop + SetForegroundWindow，不合成 Alt）
   - exe 图标提取

4. **实现采集线程**
   - [DATA.md](DATA.md)「2.1–2.6」全部规则
   - 事件驱动 + 1 秒 tick 对账，2 秒 flush，3 秒后台扫描，跨天重置
   - 排除列表、白名单、打开次数
   - 后台扫描同时刷新 exe 路径，供纯后台应用出图标
   - 每 tick 写 `collector_beat` 心跳

5. **实现通知线程**
   - 复制 WPN 库 + WAL
   - 探测字段、解析 toast、AUMID、标题、去重
   - UWP family → 采集端 exe 名的映射
   - 3 秒轮询，但源库 (len, mtime) 指纹未变时跳过复制与解析

6. **实现仪表盘**
   - [DATA.md](DATA.md)「4.1–4.7」的范围、桶、选中、应用、指标、来源、详情
   - 保证 `today_fg` 和 Hero 口径

7. **实现建议引擎**
   - [DATA.md](DATA.md)「5.1–5.3」的门槛、基线、7 条规则、最多 4 条

8. **实现 IPC**
   - [ARCHITECTURE.md](ARCHITECTURE.md)「3. Tauri IPC 契约」的完整命令表
   - `Shared` 状态、`SysSnapshot`、`UpdateStatus` 与当前 `data_root`

9. **实现前端**
   - `index.html` / `style.css` / `app.js`
   - [ARCHITECTURE.md](ARCHITECTURE.md)「4.1–4.9」的布局、状态、刷新、时间轴、应用详情、系统环、通知、建议
   - 无 CDN

10. **实现托盘和窗口**
    - 菜单、左键、关闭隐藏
    - 单实例、CLI 分支
    - `--autostart`
    - [ARCHITECTURE.md](ARCHITECTURE.md)「5.3 白屏修复」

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
    - [TESTING.md](TESTING.md) 发布前检查与功能验收矩阵全量验证
    - `tools/verify.ps1` 全 0
    - 连续两轮安装/卸载

14. **实现通知与更新检查**
    - 接入 `tauri-plugin-notification` 与启动时 AUMID 注册；限额/久坐通知发送与失败日志
    - `update.rs`：WinHTTP 匿名 GET latest、版本比较、自动/手动检查状态、托盘项、设置红点、系统浏览器打开 Release
    - 注册表/设置键默认值（`update_check=1`）

15. **实现提醒与限时**
    - 采集线程内每日限额累计（仅 `fg`、规则映射、跨天重置、启动从 DB 恢复、阈值不回补）与久坐计时（重置条件、循环、不持久化）
    - 设置页「提醒与限时」分区与 IPC 校验（1–1440、15–240）

16. **实现数据目录迁移与新装默认自启**
    - writer 迁移命令：校验 → 暂停写入 → `VACUUM INTO` + 复制 → 校验 → 写指针 → 重开连接 → 恢复 → 清理旧目录/清理标记
    - 坏指针/数据库失败的原生 `MessageBoxW` + 退出；设置页「更改目录…」「恢复默认目录」
    - 全新安装版首次启动默认自启判定（升级/显式关闭/便携版不启用）

17. **验收当前版本**
    - [TESTING.md](TESTING.md) 功能验收矩阵编号 21–30 与发布前检查追加项
    - 隔离环境（独立 `LOCALAPPDATA`、备份 HKCU 指针/Run/AUMID）验证迁移、通知、更新检查与卸载清理
