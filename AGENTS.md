# AGENTS.md — AIMEtherCAT-Rust AI 开发与安全规范

所有在本仓库工作的 AI Agent 与自动化脚本必须严格遵守以下部署、网络与代码安全红线。

## 1. 强制工作流：每次修改代码后自动编译并以 `127.0.0.1` 生产模式重启生效

**每次修改代码后，必须自动执行生产编译并以 `127.0.0.1` 生产模式重启服务使改动生效，不得仅依赖 dev 热更新或跳过编译验证：**

- **Web 前端（`apps/task-editor`）**：
  - 每次修改 `apps/task-editor/` 下任何代码后，必须执行：
    ```bash
    cd apps/task-editor
    npm run restart:prod
    ```
    （该命令会自动运行 `npm test` → `npm run build` 生成生产产物 `dist/` → 停止旧进程 → 通过 `scripts/serve-prod.mjs` 严格在 `127.0.0.1:4173` 以生产模式重启并完成健康检查。）
  - 如仅需前台启动生产服务，运行 `npm start`（`npm run build && node scripts/serve-prod.mjs`）。
- **Rust 工作区（`crates/*`、`apps/ecat-cli` 及未来新增的 `apps/ecat-daemon` 等服务）**：
  - 每次修改 Rust 代码后，必须运行 `cargo test` 及生产构建 `cargo build --release`。
  - 若运行了常驻守护进程/服务，修改代码后必须重新编译 Release 版本并以 `127.0.0.1` 生产模式重启生效。

## 2. 严禁暴露开发服务器（Dev Server）

- **严禁**将任何 dev 开发服务器（如 `vite` / `npm run dev`、`next dev`、`flask run --debug`、`cargo run` debug 模式等）暴露在公网或内网穿透端口上。
- 生产环境、对外演示或内网穿透入口**只允许**运行编译后的生产产物（`apps/task-editor/dist` + `serve-prod.mjs` / 静态托管 / Release 二进制），且前端生产构建必须保持 `sourcemap: false`。

## 3. 网络监听与内网穿透地址红线（严格锁定 `127.0.0.1`）

- 所有本地 HTTP / WebSocket / RPC / 静态文件服务与内网穿透代理（`frpc`、`cloudflared`、`ngrok`、Nginx 反代上游等）的监听与转发目标地址**必须严格锁定为 `127.0.0.1`**。
- **严禁监听 `0.0.0.0` 或 `::`**（禁止使用 `vite --host`、`--host 0.0.0.0`、`HOST=0.0.0.0` 或在 Rust 中绑定 `0.0.0.0:<port>`）。
- 仅允许通过受控反代或鉴权隧道转发 `127.0.0.1` 上的生产服务端口。

## 4. 鉴权、密钥、后门与 `.env` 安全红线

- **严禁未鉴权的管理/控制接口**：未来若新增后端 API、WebSocket 或 `ecat-daemon` 远程控制接口，凡涉及状态修改、配置写入、重启或硬件执行器控制（如电机点动/下发）的端点，必须强制鉴权与权限校验，禁止裸奔暴露。
- **严禁硬编码密钥与凭据**：禁止在源码、配置文件、脚本或 Git 历史中写入任何 API Key、Token、密码、私钥或穿透隧道凭据。
- **严禁调试后门**：禁止保留跳过鉴权的调试开关、隐藏管理路由、测试后门或可执行任意代码/命令的接口。
- **`.env` 与敏感文件保护**：
  - `.env`、`.env.*`（除不含真实密钥的 `.env.example`）、`*.pem`、`*.key`、`.run/` 及本地穿透配置（`frpc.toml`、`ngrok.yml`、`cloudflared*.json` 等）必须始终保留在 `.gitignore` 中，严禁提交到版本库。
  - 修改代码或新增配置前，应检查 `git status` 确保无敏感文件被意外追踪。
