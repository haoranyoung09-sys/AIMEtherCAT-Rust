# CLAUDE.md — Project Rules & Security Policy

> 本文件与根目录 [`AGENTS.md`](AGENTS.md) 保持一致，所有规则均为强制约束。

## 强制规则

1. **每次修改代码后自动编译并以 `127.0.0.1` 生产模式重启生效**：
   - 修改 `apps/task-editor/` 代码后，自动运行 `npm run restart:prod`（在 `apps/task-editor` 目录下执行：测试 → `vue-tsc && vite build` 编译生产产物 `dist/` → 严格在 `127.0.0.1:4173` 以生产模式重启并校验健康状态）。
   - 修改 Rust 代码后，自动运行 `cargo test` 与 `cargo build --release`；如涉及常驻服务，必须以 Release 生产模式在 `127.0.0.1` 上重启生效。
2. **严禁暴露开发服务器**：启动脚本与穿透入口只能运行编译后的生产版本（如 `vite build` + `scripts/serve-prod.mjs`、Rust `--release`），严禁将 `vite` / `npm run dev` 等 dev 服务器暴露到公网或穿透端口。
3. **严格锁定 `127.0.0.1`**：所有本地服务与内网穿透代理监听地址必须严格锁定为 `127.0.0.1`，禁止监听 `0.0.0.0` 或 `::`。
4. **鉴权、密钥与 `.env` 安全红线**：
   - 严禁未鉴权的管理/控制接口；
   - 严禁硬编码 API Key、Token、密码或私钥；
   - 严禁保留调试后门或鉴权绕过开关；
   - `.env` / `.env.*` / 私钥 / 穿透凭据必须保持在 `.gitignore` 中，严禁提交至 Git。

完整细则请参见 [`AGENTS.md`](AGENTS.md)。
