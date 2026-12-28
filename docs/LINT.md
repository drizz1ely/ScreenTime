# 代码检查（Lint）指南

ScreenTime 使用 Rust（Tauri 2）与原生 HTML/CSS/JS，不引入额外前端框架或在线依赖。

## 本地检查命令

在仓库根目录执行（PowerShell）：

```powershell
# JS 语法检查（无 ESLint 依赖，保持零构建）
node --check ui/app.js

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
- **JS**：不引入 ESLint/Prettier 依赖；新增/修改 `ui/app.js` 后用 `node --check` 保证语法正确，风格跟随现有代码（2 空格缩进、分号、双引号为主）。
- **Rust**：沿用 `edition = "2021"` 与现有模块风格；提交前建议本地运行 clippy 检查新增代码告警；release 构建需通过且体积不显著膨胀（基线约 4.9 MB）。
- **文档同步**：schema / IPC / 线程模型变更同步更新 `docs/SPEC.md`；UI tokens / 布局 / 状态变更同步更新根目录 `DESIGN.md`。
- **验收**：卸载残留扫描使用 `tools/verify.ps1`；单元测试覆盖 schema 迁移、聚合口径、规则映射、导出转义、时钟跳变与通知解析。
