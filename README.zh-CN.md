# KasaneDiff

[日本語](README.md) | [English](README.en.md) | 简体中文

基于 **Rust + GPUI** 构建的 Windows 超轻量、完全离线可视化差异对比工具。

专为快速识别机械图纸、电路原理图、PCB 版图、图片及多页 PDF（A 版 vs B 版）之间的修订差异而设计，单文件免安装即可极速运行。

![KasaneDiff 深色主题 — 红蓝叠加、差异检查清单与全局小地图](docs/images/kasanediff-overlay-dark.png)

<details>
<summary>浅色主题与卷帘对比模式（Light Theme / Swipe Mode）截图</summary>

![KasaneDiff 浅色主题 — 卷帘对比](docs/images/kasanediff-split-light.png)

</details>

---

## 主要功能

### 1. 5 种可视化对比模式（同步缩放与平移）
所有模式均支持同步滚轮缩放、拖拽平移、自适应窗口（`F` / `Ctrl+0`）与 100% 原比例显示（`Ctrl+1`）：
- **红蓝叠加（`1`）**：一致区域以中性灰显示，仅 A 存在的部分为青色，仅 B 存在的部分为红色，让图纸与 PCB 修改处一目了然。
- **卷帘对比（`2`）**：拖动垂直分割线平滑对比 A / B 画面。
- **并排对比（`3`）**：左右并排显示 A / B，支持同步缩放、平移以及联动十字准星参考线。
- **闪烁对比（`4`）**：支持 0.5 秒自动交替闪烁，或按 `Space` 键瞬间切换，轻松捕捉细微改动。
- **差异热力图（`5`）**：以热力色图呈现像素差异强度，实时显示差异像素占比（`Δ %`）并可调节灵敏度阈值（1–100）。

### 2. 图片 + 多页 PDF 同步对比（内置 PDFium）
- **支持格式**：PNG / JPEG / WebP / BMP / TIFF 与 PDF（可执行文件内置 PDFium 渲染运行时，支持 150 / 200 / 300 DPI 切换）。
- **便捷加载**：支持同时拖入 2 个文件自动分配至 A / B 槽位、文件选择对话框、命令行参数启动，以及一键互换 A / B（`S`）。
- **PDF 同步翻页**：使用 `PageUp` / `PageDown` 联动翻页，同时支持独立微调 A / B 的页码偏移。

### 3. Auto-Align 自动对齐 & 1px 像素级微调
- **一键自动对齐（`A`）**：通过粗到精金字塔搜索（±120px 范围）自动检测 A / B 图的 `(dx, dy)` 偏移并即时应用到 B 图（附带结果提示条）。
- **1px B 图偏移校正**：支持方向键（1px）或 `Shift + 方向键`（10px）实时微调，按 `0` 键重置为 `(0, 0)`，轻松应对扫描图纸或边距偏移。

### 4. 差异检查清单、全局小地图与自动跳转
- **差异检查清单（`D`）**：右侧可折叠面板列出所有自动检测的差异区域（`#1–#N`），包含裁剪缩略图、尺寸、已确认勾选（`✓`）及 `checked / total` 进度，点击即可缩放并跳转至对应位置。
- **全局小地图（`M`）**：画布右下角浮动显示缩小总览图、差异标记与当前视口框，支持点击与拖拽快速定位。
- **差异框与跳转**：基于连通域聚类显示差异数量徽章、开关高亮框（`B`），并可通过 `N` / `P` 键切换下一个 / 上一个差异点。

### 5. 3.5x 差异放大镜
- 按 **`L`** 键（或点击工具栏按钮 / 按住右键拖拽）可在光标周围显示 **3.5x 放大镜**。
- 按 **`Shift+L`** 可在 **叠加视图 / B 图 / A 图** 之间切换放大镜内容，在保持全图适应窗口的同时检查细微改动。

### 6. 一致区域淡化滑块 & 3 套配色预设（色觉友好）
- **一致区域淡化（0%–100%）**：在叠加模式下实时调节一致像素的不透明度，设为 0% 时仅突出显示变更线条。
- **3 套配色预设**：支持在 **`Red / Cyan`**、**`Magenta / Cyan`** 与 **`Orange / Blue`（色觉友好）** 之间一键切换并自动保存设置。

### 7. `Ctrl+V` 连按两次剪贴板对比 & 导出 PNG / `CF_DIB`
- **`Ctrl+V` 连续粘贴对比（`CF_DIB` / `CF_HDROP`）**：A 为空则填入 A；A 已有而 B 为空则填入 B；两者皆有时自动将 **A←旧B、B←新图** 移位并立即对比（亦支持 `Ctrl+Shift+A` / `Ctrl+Shift+B` 及槽位独立粘贴按钮）。
- **导出与复制**：按 **`Ctrl+S`** 将当前对比视图保存为 PNG，或按 **`Ctrl+C`** 以 `CF_DIB` 格式复制到 Windows 剪贴板，方便直接粘贴至聊天工具或评审报告。

### 8. 日 / 英界面、深浅主题 & SHA-256 应用内自更新
- 可在工具栏一键切换 **日语 / 英语界面** 及 **深色 / 浅色主题**（偏好设置与窗口位置自动保存于 `%APPDATA%\KasaneDiff\settings.json`）。
- 支持点击工具栏更新按钮（`↻`）或启动自动检查 GitHub Releases 最新版本，并提供 **SHA-256 校验的应用内自更新**（下次启动自动清理 `.old` 备份）。

---

## 运行环境

- **操作系统**：Windows 10 / 11 (x64)
- **外部运行时**：无需额外安装（内置 PDFium 运行时的单文件可执行程序）
- **构建环境**：Rust 工具链（支持 Edition 2024，MSVC 目标 `x86_64-pc-windows-msvc`）及 Windows SDK（资源编译器 `rc.exe`）

---

## 下载（Windows x64）

从 [Releases](https://github.com/dekunocode/KasaneDiff/releases) 下载 `kasanediff.exe` 即可直接运行（免安装单文件可执行程序）。每个版本均附带用于校验的 `SHA256SUMS.txt`。

---

## 键盘快捷键

| 快捷键 | 功能 |
| --- | --- |
| `1` / `2` / `3` / `4` / `5` | 切换对比模式（红蓝叠加 / 卷帘 / 并排 / 闪烁 / 热力图） |
| `A` | 自动对齐（Auto-Align，±120px 粗到精金字塔搜索） |
| 方向键 / `Shift + 方向键` | 微调 B 图位置偏移（1px / 10px） |
| `0` | 重置位置偏移为 `(0, 0)` |
| `L` / `Shift+L` | 开关 3.5x 差异放大镜（支持右键长按拖拽） / 切换内容（叠加 / B / A） |
| `D` | 展开 / 折叠差异检查清单面板 |
| `M` | 开关全局小地图 |
| `B` | 开关差异高亮边界框 |
| `N` / `P` | 缩放并跳转至下一个 / 上一个差异区域 |
| `Space` | 手动闪烁切换（瞬时切换 A / B） |
| `PageUp` / `PageDown` | PDF 同步翻页（上一页 / 下一页） |
| `F` / `Ctrl+0` | 自适应窗口大小 |
| `Ctrl+1` | 100% 原比例显示 |
| `+` / `-` | 放大 / 缩小 |
| `S` | 互换 A 与 B |
| `Ctrl+V` | 粘贴剪贴板图片/文件进行对比（A → B → 自动移位） |
| `Ctrl+Shift+A` / `Ctrl+Shift+B` | 从剪贴板单独粘贴至 A / B 槽位 |
| `Ctrl+S` | 将当前对比视图保存为 PNG |
| `Ctrl+C` | 将当前对比视图复制到剪贴板（`CF_DIB`） |
| `Esc` | 关闭弹窗 |

---

## 构建、测试与运行

```powershell
# 运行单元测试
cargo test

# 静态检查（警告视为错误）
cargo clippy --all-targets -- -D warnings

# 发布构建（已嵌入图标、版本信息与 PDFium 运行时）
cargo build --release

# 运行（可通过命令行参数直接传入对比文件 A 与 B）
.\target\release\kasanediff.exe [file_a] [file_b]
```

---

## 项目结构

```text
├── .github/workflows/    # Windows x64 发布自动构建工作流
├── docs/images/          # README 截图 (Overlay Dark / Swipe Light)
├── native/               # 内置 PDFium 运行时 (pdfium.dll)
├── resources/            # Win32 应用图标与版本信息 (.rc / .ico / .png)
└── src/
    ├── main.rs           # 应用启动、命令行参数与窗口状态持久化
    ├── settings.rs       # JSON 配置读写、校验与显示器边界检查
    ├── i18n.rs           # 日语 / 英语界面文案
    ├── loader.rs         # 图片与 PDF 统一加载器
    ├── pdf_runtime.rs    # 内置 PDFium 解压、高清光栅化与页码同步
    ├── diff_engine.rs    # 红蓝合成、热力图、差异率计算与连通域聚类
    ├── updater.rs        # 基于 WinHTTP / BCrypt 的 SHA-256 校验自更新模块
    ├── win32.rs          # Win32 窗口图标与 CF_DIB 剪贴板写入
    └── ui/               # GPUI 工具栏、对比画布、主题与更新弹窗
```

---

## 许可证

This project is licensed under the **MIT License** (Copyright (c) 2026 deku) — 详情请参阅 [LICENSE](LICENSE)。

※ 内置用于 PDF 渲染的 PDFium 二进制文件由 Chromium / PDFium 项目依据 BSD-3-Clause / Apache-2.0 许可证提供。
