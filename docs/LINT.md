# ScreenTime 检查与门禁

> 当前分支（`feat/slint-ui`）已移除 Tauri 前端与 Node 构建链；`node --check` 不再适用。

## 本地检查

在仓库根目录：

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release --workspace
```

或运行：

```powershell
powershell -ExecutionPolicy Bypass -File tools\lint.ps1
```

- `tools/lint.ps1` 依次运行 `cargo fmt --all --check` 与 `cargo clippy --workspace --all-targets`。
- `cargo test --workspace`：当前有 44 个 `screentime-core` 单元测试（含 dash、db 迁移、导出兼容、规则、限额/久坐、更新检查、数据目录迁移、清理等回归）；daemon/UI 无独立单测，由实机/隔离验证覆盖。

## CI

`.github/workflows/ci.yml` 在 Windows 上依次执行：`cargo fmt --all --check`、`cargo test --workspace`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo build --release --workspace`。

## 说明

- CI 门禁以 `cargo test --workspace` 与 `cargo build --release --workspace` 为核心；格式化与 clippy 已在当前分支修至通过。
- 安装包（NSIS）与便携包打包不在 CI 中生成，需本地/发布前按 `docs/INSTALL.md` 执行。
