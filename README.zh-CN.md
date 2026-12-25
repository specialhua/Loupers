# Loupers

[English](README.md) | **简体中文**

轻量、快速的桌面 RAW 选片与整理工具，使用 Rust（`egui` + `wgpu`）编写——面向本地目录与外接存储卡的直接选片工作流，无需导入图库或维护数据库。

> **[下载 v0.3.0](https://github.com/specialhua/Loupers/releases/tag/v0.3.0)**：macOS Apple Silicon（`arm64`）为已实测主平台（Intel Mac 尚待验证）。Windows x64 GNU 与 Linux ARM64 GNU 发布产物由 CI 通过 `cargo-zigbuild` 交叉编译生成，尚未在目标系统完成实机运行验证。

## 界面预览

<p align="center">
  <img src="docs/screenshots/主界面-暗色.webp" alt="三栏主预览界面（深色主题）" width="100%" />
  <br />
  <sub>三栏主预览界面（深色主题）</sub>
</p>

<p align="center">
  <img src="docs/screenshots/主界面-浅色.webp" alt="三栏主预览界面（浅色主题）" width="100%" />
  <br />
  <sub>三栏主预览界面（浅色主题）</sub>
</p>

<p align="center">
  <img src="docs/screenshots/相似度为组进行选片.webp" alt="全屏连拍相似组筛选与并排对比" width="100%" />
  <br />
  <sub>全屏连拍相似组筛选与并排对比</sub>
</p>

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/大图预览.webp" alt="大网格 Space 快览大图浮层" width="100%" />
      <br />
      <sub>大网格 <code>Space</code> 快览大图浮层</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/拒绝筛选界面.webp" alt="星级、色标与已拒绝筛选界面" width="100%" />
      <br />
      <sub>星级、色标与已拒绝筛选界面</sub>
    </td>
  </tr>
</table>

## 核心功能

- **文件夹来源** — macOS 侧栏显示来源类型和卷名，便于区分同名目录。选中离线来源点 `−` 即可从列表移除，磁盘文件不受影响。
- **多根目录直连浏览** —— 直接浏览本地磁盘、外接硬盘与 SD 卡目录，无需导入或建立图库
- **实时文件监听与跨目录搜索** —— 目录与侧车变动即时同步（macOS 基于 `FSEvents`），侧栏支持跨根目录快速检索
- **常见格式支持** —— 通过内置 LibRaw 支持主流相机 RAW（`RAF`、`NEF`、`ARW`、`CR2`、`CR3`、`DNG` 等），并支持 `JPEG`、`PNG`、`HEIC`/`HEIF`/`HIF`、`TIFF`、`PSD`（视频交由外部应用打开；具体解码与写回能力取决于格式与系统）
- **RAW + 伴随图配对去重** —— 同名 RAW 与 `JPG`/`HEIC`/`HIF` 合并为单张卡片（`+JPG` 角标），移入废纸篓、复制与重命名时成组联动处理
- **预览视图与全宽大网格** —— 默认三栏（目录 + 1–3 列可调缩略图 + 主大图），按 `G` 切换全宽自适应大网格，按 `Space` 弹出快览缩放浮层，双击照片返回预览
- **RAW 预览来源** —— 点击预览、网格快览、对比或审片画面右上角的来源标识。所选偏好适用于所有照片，重启后保留。「自动」依次尝试合适的内嵌 JPEG、配对 JPEG 和半尺寸 RAW。想看相机独立保存的直出 JPG，选「配对 JPEG 优先」；想看 RAW 内的预览图，选「内嵌 JPEG 优先」；想用 LibRaw 解码，选「半尺寸 RAW」。标识显示实际来源和解码尺寸，首选不可用时提示回退。`Z` 的 1:1 以实际来源为准。
- **选片打标与 Adobe XMP 兼容** —— 支持 1–5 星评级、5 色标（Lightroom / Bridge 命名）、会话级拒绝或可选 XMP `-1` 持久化、大批量 XMP 后台写回（进度/可取消），以及 macOS 可撤销废纸篓（`Cmd+Z`）
- **并排对比与连拍筛选** —— 选中 2–4 张自动并排对比（同步/独立缩放平移），支持连拍相似组扫描与全屏 Review（`R`，`K` 键保留焦点并拒绝同组其余照片）
- 相似组扫描在后台运行。同一文件夹中再次扫描会复用未更改照片的特征，切换 50%、65%、75%、90% 阈值无需重新解码。详见[万张照片实测](docs/PHASE2.md)。
- **SD 卡双备份导入与批量重命名** —— 「复制到…」支持按日期/活动/相机/`JPG/` 目录规则同步写入主目录与备份目录；批量重命名支持后台预检、冲突拦截与取消/失败逆序无覆盖回滚
  - **校验副本（CRC32）** 默认关闭。开启后，每份副本都会额外读回一次，复制耗时会增加。主目录和备份目录中的照片、配对文件及 XMP 全部通过校验后才会提交该组。校验以从卡中读到的数据为准，无法识别这些数据本身已有的损坏。校验时取消或发现不一致会丢弃当前组，保留之前已完成的组。
- **原生主题与双语界面** —— 支持跟随系统 / 深色 / 浅色外观，内置英文与简体中文界面

## 实测表现（`v0.1.0`）

以下为 Apple M4（macOS）上使用 Release `wgpu` 构建，针对真实富士 X-T3 存储卡（两个目录共 `1,371` 对 RAW+JPG，单张约 57–59 MB `.RAF`，`--read-only`）的实测数据：

| 指标 | Loupers（`v0.1.0`） |
| --- | --- |
| Release 二进制体积 | **7.8 MB**（7.4 MiB，单文件，仅链接系统库） |
| 缩略图滚动峰值内存（897 对） | **约 156 MB**（0 慢帧 `> 33.3 ms`） |
| 缩放 / `1:1` 峰值内存（连续 5 张 `.RAF`） | **约 376 MB**（按需串行 `FullRes` 解码） |
| 静置 CPU 占用 | **< 0.3%** |

*滚动指标基于固定 4 列基准；缩放指标采用内嵌 4416 × 2944 JPEG 预览，非全尺寸传感器解拜耳。完整基准报告见 [`docs/`](docs/)。*

## 使用原片前须知

- 初次体验新目录或 SD 卡建议先加 `--read-only`。
- **批量重命名没有 `Cmd+Z` 撤销**，执行前请核对预览列表并备份原片。
- 开启 **拒绝写入 XMP (-1)** 会覆盖被拒绝照片原有的星级（取消拒绝写回 `0`）；默认会话级拒绝仅驻留内存，不改动磁盘。
- 配对 RAW 移入废纸篓会一并移动伴随图与现有侧车（`<stem>.xmp` / `<filename>.xmp`）；撤销记录仅在本次运行会话内有效。
- **像素与文件属性** —— JPEG 预览只用于显示。评分和标签仍写入 RAW 的 `<stem>.xmp`，并同步已有的 `<filename>.xmp`。RAW 原片不变，成片仅无损更新元数据。写入按文件原子替换，拒绝替换多硬链接文件。macOS 会复制并核验已有目标的扩展属性和 ACL，无法确认时在替换前停止。两个边车分别提交，第二次替换失败时会提示部分保存。

## 快捷键与鼠标操作

| 操作 | 功能 |
| --- | --- |
| `↑` `↓` `←` `→` | 切换选中照片（贴边最小滚动） |
| `Cmd+A` / `Cmd+点击` / `Shift+点击` | 全选 / 切换多选 / 连续范围选择 |
| `1`–`5` / `Cmd+0` | 设置星级（重复按键可清除）/ 清除星级 |
| `6`–`0` / `-` | 设置色标（红至紫；重复按键可清除）/ 清除色标 |
| `A` / `X`（`Del`） | 标记通过（绿色）/ 切换拒绝 |
| `Opt+1`–`5` / `Opt+6`–`0` / `Opt+X` | 按星级 / 色标 / 已拒绝筛选 |
| `C` / `G` / `Z` | 开关侧栏 / 切换大网格与预览 / 切换 `1:1` 与适应窗口 |
| `J` | 在配对 JPEG 和半尺寸 RAW 之间切换。点击来源标识可恢复「自动」。 |
| `F` | 等同于来源菜单的「以全尺寸 RAW 加载」。每次启动首次确认后不再提示，每张仍检查内存预算。加载时保持当前缩放，缩回全图仍显示全尺寸 RAW。切图或另选来源时退出，加载中按 `Esc` 取消。 |
| `Space` | 大网格空格快览浮层（`←` `→` 切图，`Z`/双击 `1:1`，`Space`/`Esc` 关闭） |
| 滚轮 / 双指捏合 / 拖动 / 双击 | 缩放 / 平移 / 切换 `1:1`（大网格下双击进入预览） |
| `R` / `[` `]` / `K` / `Esc` | 全屏对比 / 切换连拍组 / 保留焦点并拒绝其余 / 退出全屏 |
| `Return` | 用选定的外部编辑器打开所选照片 |
| `Cmd+Del` / `Cmd+Z` | 将配对文件组移入废纸篓 / 撤销上次删除 *（仅 macOS）* |

*在 Windows / Linux 上用 `Ctrl`、`Alt` 对应 `Cmd`、`Opt`（废纸篓与撤销目前仅 macOS 支持）。*

### 连拍选片

选择**连拍**扫描当前文件夹。底部「列数」可选自动或 1–5 列，会独立保存，不影响普通预览区。在封面上横向移动鼠标可浏览组内照片。需要看细节时选 1–3 列，在某一帧稍作停留即可加载更清晰的预览。点击顶部组号可直接跳转，也可以用方向键选组。按 `Space` 预览单张，双击或按 `Enter` 对比。在扫描结果中，`G` 切换总览和对比，`[`、`]` 切换分组，`Esc` 返回上一级。

点击底部帧号可跨页跳转。按 **K** 保留焦点照片并拒绝同组其他所有照片，包括其他页。可选的自动前进只在操作成功后生效。默认仅在内存中标记拒绝，在可写会话中开启**拒绝写入 XMP (-1)** 后才会保存。总览可根据当前标记和本次保留记录筛选分组。调整相似度会复用扫描结果。

## 构建与运行

### 环境要求
- Rust 工具链（`cargo` / `rustc`）
- **macOS**：Xcode Command Line Tools（内置 LibRaw `0.22.0` 通过 `cc` 编译，无需安装 `cmake` 或 `pkg-config`）

```sh
cargo build --release --locked
./target/release/loupers

# 以只读模式安全打开指定目录
./target/release/loupers --read-only --folder "/path/to/photos" --folder-b "/path/to/other"
```

常用参数：
- `--read-only` —— 禁用元数据写回、废纸篓/撤销、重命名与外部打开（「复制到…」导出至独立目标目录仍可用）
- `--workers N` —— 调整缩略图/预览解码线程数（默认 `4`；`FullRes` 细节解码始终串行）
- `--full-demosaic` —— 仅与 `--bench-zoom` 配合使用，非交互式全尺寸 RAW 基准，失败时不降级。
- OpenGL（`glow`）回退后端编译：`cargo build --release --locked -p loupers-ui --no-default-features --features backend-glow`

本地校验：

```sh
cargo fmt --all --check
cargo test --workspace --locked
```

## 平台支持差异

| 功能 | macOS（Apple Silicon） | Windows / Linux |
| --- | --- | --- |
| 原生目录选择器 | 支持 | 手动输入路径 |
| 可撤销废纸篓 | 支持 | 未实现 |
| 外部编辑器发现 | 支持 | 系统默认程序打开 |
| RAW XMP 侧车读写 | 支持 | 有跨平台实现（待运行验证） |
| JPEG / PNG 嵌入写回 | 支持（无损） | 有跨平台实现（待运行验证） |
| HEIC / TIFF / PSD 写回 | 支持（`ImageIO` 无损） | 未实现 |

## 配置与自定义 EXIF 规则

配置文件路径：
- **macOS**：`~/Library/Application Support/Loupers/settings.json`
- **Linux**：`~/.config/Loupers/settings.json`
- **Windows**：`%APPDATA%\Loupers\settings.json`

如需在本地覆盖特定机身或镜头的显示名称，可在 `settings.json` 同目录放置 `exif_rules.json`（结构参考 [`data/exif_rules.json`](data/exif_rules.json)），用户规则优先于内置规则生效。

## 架构概览

- **界面**：`egui`（`eframe` + `wgpu`，可选 `glow`），自绘矢量图标，跟随系统 / 深色 / 浅色主题
- **解码**：内置 **LibRaw 0.22.0**、`zune-jpeg` 高清内嵌图直出、EXIF/DCT 缩略图与 macOS `ImageIO`
- **元数据**：无损 XMP 写回（RAW 侧车 + JPEG/PNG/ImageIO 内嵌）及协议级 EXIF 清洗与 [`data/exif_rules.json`](data/exif_rules.json)
- **文件监听**：`notify`（macOS 底层为 `FSEvents`）

<details>
<summary>四层无环 Cargo 工作区结构</summary>

- `crates/loupers-core` —— 纯领域逻辑（目录索引、XMP、连拍聚类、归档规划、EXIF 规则）
- `crates/loupers-media` —— 解码线程池、内存/磁盘缓存、LibRaw 封装与相似度特征提取
- `crates/loupers-platform` —— 操作系统能力（目录选择器、可撤销废纸篓、ImageIO 元数据、编辑器发现、目录监听）
- `crates/loupers-ui` —— `egui` 主壳、视口渲染、主题、矢量图标与多语言字典

</details>

## 后续路线

完整的产品定位、版本规划与明确非目标请见 [`docs/ROADMAP.md`](docs/ROADMAP.md)。核心方向：
- **v0.2.0**：大网格 `Space` 快览浮层、大批量 XMP/重命名后台化与 GitHub Actions CI/发布配置已落地；40 MP+ 无内嵌图 RAW 内存优化仍待继续达标（[`docs/M3.3-MEMORY.md`](docs/M3.3-MEMORY.md)）
- **v0.3.0** 增强元数据写入保护，支持按需全尺寸 RAW 解码、增量相似度扫描与可调列数的连拍总览。
- **后续**：Windows / Linux 真机验证与原生系统能力补齐、Intel Mac 实测验证
- **后续**：macOS 原生 `AVFoundation` 视频内嵌播放、Metal HDR / EDR 显示验证

*（本地 macOS `.app` 打包可通过 `./scripts/bundle_macos.sh` 完成；推送 `v*` 标签将触发 `.github/workflows/release.yml` 构建 macOS `arm64` 打包及未实机验证的 Windows x64 GNU / Linux ARM64 GNU 交叉编译产物。）*

## 参与贡献

欢迎提交 Issue、Bug 反馈与功能建议。

如果遇到副厂镜头、转接环或机身在 EXIF 中显示不理想，欢迎直接向 [`data/exif_rules.json`](data/exif_rules.json) 提交 Pull Request——运行 `cargo test --workspace --locked` 会自动校验格式与重复项。

## 致谢

- **[Imagin RAW](https://github.com/cristibaluta/Imagin-Raw)**（作者 Cristian Baluta）—— 启发了 Loupers 的核心交互、布局理念与轻量级设计目标的原生 macOS RAW 浏览工具。
- **[LibRaw](https://www.libraw.org/)**（内置 `0.22.0`，许可协议见 `crates/loupers-media/vendor`）、**[egui / eframe](https://github.com/emilk/egui)** 与 **[wgpu](https://wgpu.rs/)**。
