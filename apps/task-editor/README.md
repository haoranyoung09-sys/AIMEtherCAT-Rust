# AIMEtherCAT TaskEditor (Web)

基于 **Vue 3 + TypeScript + Vite + Element Plus** 构建的纯静态 EtherCAT 从站与任务配置器，全面对齐官方 `AIMEtherCAT/TaskEditor`、`EcatV2_Master` 与 `AIMEtherCAT-Rust`。

## 核心功能

- **完整支持 3 种通用从站模块**：
  - `H750 Universal Module`（`0x03`, TxPDO 80 B / RxPDO 80 B）
  - `H750 Universal Module (Large PDO V.)`（`0x04`, TxPDO 112 B / RxPDO 80 B）
  - `HPM6E80 Universal Module`（`0x05`, TxPDO 80 B / RxPDO 80 B，自动限制为单路 CAN1 + DJI Motor）
- **完整支持全部 14 种官方任务**：
  - **RCs / Sensors**：`DJI RC`、`DJI VT13`、`SBUS RC`、`HIPNUC IMU (CAN)`、`SUPER CAP (CAN)`、`MS5837 (30BA)`、`PMU (CAN)`
  - **Actuators**：`DJI Motor`（含板载速度/位置串级 PID 与反馈 ID 一键填充）、`DM Motor`、`DD Motor`、`LkTech Motor`（全 8 种单机/广播模式）、`DSHOT600`、`OnBoard PWM`、`ExternalBoard PWM`
- **双模式 YAML 导出**：
  - `AIMEtherCAT-Rust 完整模式`（含 `interface` / `cycle_us` / `watchdog_timeout_ms` / `rt_cpu` / `module_type`）
  - `官方 EcatV2_Master 纯净模式`（仅输出 `slaves:`）
- **相对官方原版的增强特性**：
  - 支持**导入已有 `config.yaml`** 反向回填表单继续编辑
  - **TxPDO / RxPDO 可视化内存条**：实时查看各任务字节区间与剩余空间、溢出高亮
  - **SDO `arg_buf` 十六进制预览**：与 `ecat-cli dump-sdo` 逐字节一致
  - **冲突诊断**：检测重复 SN、PDO 溢出、CAN ID 冲突、外设冲突（TIM / UART / I2C / RC 串口）与固件限制
  - 内置 4 套预设模板 + 浏览器 `localStorage` 自动保存

## 本地开发与构建

```bash
cd apps/task-editor
npm install
npm run dev      # 启动本地开发服务器 (http://localhost:5173)
npm test         # 运行协议编译与 YAML 双向测试
npm run build    # 构建生产静态文件到 dist/
```

## 部署到 GitHub Pages（免费）

仓库根目录已内置 `.github/workflows/deploy-task-editor.yml`：

1. 将本仓库推送到 GitHub（确保仓库为 **Public**）。
2. 在 GitHub 仓库打开 **Settings → Pages → Build and deployment → Source**，选择 **GitHub Actions**。
3. 推送到 `main` 分支后自动构建发布，几分钟后即可访问 `https://<用户名>.github.io/<仓库名>/`。
