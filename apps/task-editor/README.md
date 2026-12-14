# AIMEtherCAT TaskEditor (Web)

基于 **Vue 3 + TypeScript + Vite** 构建的轻量级静态 EtherCAT 拓扑与任务配置工作台，无第三方 UI 组件库依赖，严格对齐官方 `AIMEtherCAT/TaskEditor`、`EcatV2_Master` 与 `AIMEtherCAT-Rust`。

## 核心功能

- **双标签页工程工作台**：
  - **模块配置 (`Module Settings`)**：一键添加从站模块与 14 种外设任务，支持多从站/多任务同时展开编辑、可点击定位的 Tx/Rx PDO 内存字节标尺、表格化大疆电机 PID 矩阵以及 ROS 2 消息结构速查。
  - **配置生成 (`Config Generator`)**：支持 `分从站视图` / `完整 YAML` 切换、可按任务分段高亮的 `SDO arg_buf` 十六进制字节流抽屉，以及可一键跳转定位的实时冲突诊断列表（SN 重复、PDO 溢出、CAN ID 冲突、外设冲突与 HPM6E80 固件约束）。
- **完整支持 3 种通用从站模块与全部 14 种官方任务**：
  - `H750 Universal Module`（`0x03`, 80/80B）
  - `H750 Universal Module (Large PDO V.)`（`0x04`, 112/80B）
  - `HPM6E80 Universal Module`（`0x05`, 80/80B，自动约束单路 CAN1 + DJI Motor）
- **双向 YAML 兼容**：
  - 支持拖放或粘贴导入已有 `config.yaml`（完整解析 `!uint8_t`、`!uint16_t`、`!uint32_t`、`!float`、`!std::string` 标签）。
  - 支持切换 `Rust 完整模式` 与 `官方 EcatV2 纯净模式` 导出（快捷键 `Ctrl+S`）。
- **浅色 / 深色工程主题切换** + 浏览器 `localStorage` 自动保存。

## 本地开发与生产运行

```bash
cd apps/task-editor
npm install
npm test              # 运行协议编译与 YAML 双向测试
npm run build         # 类型检查并构建生产静态文件到 dist/
npm start             # 编译并以生产模式启动静态服务 (仅监听 http://127.0.0.1:4173)
npm run restart:prod  # 测试 + 重新编译并重启本地 127.0.0.1 生产服务
npm run dev           # 仅限本机开发调试 (仅监听 http://127.0.0.1:5173，严禁对外或穿透暴露)
```

> **安全说明**：公网部署或内网穿透（如 `frpc` / `cloudflared` / `ngrok` / Nginx 反代）**只能**转发已编译的生产服务（`127.0.0.1:4173`）或直接托管 `dist/` 静态文件，严禁将 `npm run dev`（Vite 开发服务器）或 `0.0.0.0` 监听地址暴露在公网或穿透端口上。

## 部署到 GitHub Pages

仓库已内置 `.github/workflows/deploy-task-editor.yml`，推送 `apps/task-editor/**` 到 `main` 分支后自动运行协议测试并部署至 GitHub Pages。
