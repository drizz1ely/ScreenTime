# 代码检查（Lint）指南

ScreenTime 使用 Rust（Tauri 2）与原生 HTML/CSS/JS，不引入额外前端框架或在线依赖。

## 本地检查命令

在仓库根目录执行（PowerShell）：

```powershell
# JS 语法检查（无 ESLint 依赖，保持零构建）
node --check ui/app.js
node --check ui/theme-init.js

# Rust 格式检查（rustfmt）
cargo fmt --manifest-path src-tauri/Cargo.toml --check

# Rust 静态检查（clippy；未安装可跳过）
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets

# 单测 + 发布构建（与 CI 门禁一致）
cargo test --manifest-path src-tauri/Cargo.toml
cargo build --release --manifest-path src-tauri/Cargo.toml
```

也可使用一键脚本：

```powershell
powershell -ExecutionPolicy Bypass -File tools/lint.ps1
```

## 约定与基线

- **CI 门禁**（`.github/workflows/ci.yml`）：Windows runner 上执行 `cargo test` 与 `cargo build --release`；不把 `rustfmt` / `clippy` 设为强制门禁，避免一次性全仓格式重排与历史告警阻塞功能迭代。
- **JS**：不引入 ESLint/Prettier 依赖；新增/修改 `ui/app.js` 或 `ui/theme-init.js` 后分别用 `node --check` 保证语法正确，风格跟随现有代码（2 空格缩进、分号、双引号为主）。`tools/lint.ps1` 目前只检查 `ui/app.js`，修改 `theme-init.js` 时需单独检查。
- **Rust**：沿用 `edition = "2021"` 与现有模块风格；提交前建议本地运行 clippy 检查新增代码告警；release 构建需通过且体积不显著膨胀（v1.1.1 基线约 4.9 MB；v1.2.0 新增 `tauri-plugin-notification` 与 WinHTTP 后 release exe 约 5.42 MB，NSIS 安装包约 2.08 MB）。
- **文档同步**：schema / 采集 / 查询变更同步更新 `docs/DATA.md`，IPC / 线程模型 / 窗口变更同步更新 `docs/ARCHITECTURE.md`，验收状态同步更新 `docs/TESTING.md`；UI tokens / 布局 / 状态变更同步更新根目录 `DESIGN.md`。
- **v1.2.0 状态**：功能已实现，自动化测试已通过（`cargo test` 共 43 个测试）；发布前人工验收矩阵待执行，未执行项不得声称已验证。
- **验收**：卸载残留扫描使用 `tools/verify.ps1`；单元测试覆盖 schema 迁移、聚合口径、规则映射、导出转义、时钟跳变与通知解析。v1.2.0 新增覆盖（实现后必须保留）：
  - schema v2→v3 迁移与迁移前 `VACUUM INTO` 备份（`pre-v3-*.db`）；
  - 更新版本号比较与 Release 响应解析（仅正式、非 draft、非 prerelease）；
  - 应用每日限额阈值触发、30 分钟重复提醒、跨天重置、启动从数据库恢复当日累计且不重复提醒已过阈值；
  - 久坐计时在空闲 ≥5 分钟、锁屏、休眠/唤醒、暂停采集时重置，重启从 0 开始；
  - 数据目录校验（同目录、父子嵌套、非空目录拒绝）与迁移成功/失败回滚；
  - 新装安装版默认自启判定（全新安装、升级、显式关闭 `autostart=0`、便携版）。
- **实机验证隔离**：测试数据目录迁移、默认自启、通知 AUMID 注册等 HKCU 状态前，先备份 `HKCU\Software\ScreenTime`、`HKCU\Software\Classes\AppUserModelId\com.liyi.screentime` 与 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\ScreenTime`，避免污染真实使用中的配置或数据；单元测试只使用临时目录，不读写真实数据目录。
