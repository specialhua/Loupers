# Loupers

轻量桌面选片工具，默认使用 Rust、egui 和 wgpu。macOS 为首发平台。直接浏览文件夹，无需导入图库。当前里程碑是 [M1 核心选片](docs/M1-SPEC.md)。

## 启动

macOS 需要 Rust 和 Xcode Command Line Tools。LibRaw 0.22.0 源码及许可在 `crates/loupers-media/vendor`，由 cc 编译。首次构建会下载 Cargo.lock 中的依赖。

```sh
cargo build --release --locked
target/release/loupers
# 指定一个或多个目录，以只读模式浏览
target/release/loupers --read-only --folder "/path/to/photos" --folder-b "/path/to/other"
```

通过左侧 **+ Add** 添加根目录，也可以粘贴路径。减号只移除侧栏记录。根目录、上次打开的目录、网格模式和编辑器保存在 macOS 的 `~/Library/Application Support/Loupers/settings.json`。侧栏搜索跨根目录查找文件和文件夹，顶部输入框筛选当前目录。

默认四个解码线程，`--workers 2` 可降低并发。使用 `--half-size` 可让 LibRaw 在深度放大时输出半尺寸图像。常规预览优先使用内嵌图。视频显示占位符，可用外部应用打开。完整分辨率解码的内存占用随照片尺寸增长。

## 操作

| 按键 | 功能 |
|---|---|
| 方向键、点击 | 移动选择，打开右侧预览 |
| Cmd+点击、Shift+点击、Cmd+A | 切换选中、范围选择、全选筛选结果 |
| 1–5、Cmd+0 | 设置星级、清星 |
| 6、7、8、9、0、减号 | 红、黄、绿、蓝、紫、清除标签 |
| A、X、退格、Delete | A 标绿，其余切换临时拒绝，切换文件夹时清空拒绝状态 |
| Option+数字、Option+X | 切换相应星级、颜色或拒绝筛选 |
| C、G、Z | 侧栏、紧凑与大网格切换、原尺寸与适配切换 |
| 滚轮或捏合、拖动、双击 | 缩放、平移、切换原尺寸与适配 |
| Return | 使用 Editor 菜单选定的应用打开所选文件 |
| Cmd+退格或 Cmd+Delete、Cmd+Z | 移入系统回收站、撤销最近一批移动 |

Windows/Linux 对应使用 Ctrl 和 Alt。可逆回收站、ImageIO 写回、应用发现和原生目录选择目前依赖 macOS。其他平台可输入目录路径并用系统默认程序打开文件。

**写入行为**　RAW 优先使用同名 `<stem>.xmp`，其次使用 `<filename>.xmp`，写入时总是更新前者，并同步已有的后者。设置菜单可切换语言、Lightroom / Bridge 色标及持久拒绝（-1）。重复按星级或颜色键可清除。JPEG 和 PNG 更新内嵌 XMP，TIFF、HEIC 系列和 PSD 调用系统无损复制接口，不支持时显示错误。非 RAW 已有侧车时也更新该侧车。单文件以同目录临时文件校验并替换，多文件操作不具备跨文件的原子性。大批量写回会占用界面线程。

**回收站**　配对 RAW、伴随图和现有两种命名的侧车会一起移动。右键菜单可批量处理当前目录中所有拒绝项，包括被筛选隐藏的项。撤销记录只在本次运行中保留，原位置已有同名文件时停止恢复。`--read-only` 禁用媒体写回、回收站、撤销及外部打开。自动基准始终只读。

## 验证

```sh
cargo test --workspace --locked
cargo build --release --locked -p loupers-ui --no-default-features --features backend-glow
./scripts/bench_m1.sh
```

详见 [实卡基准和测试记录](docs/M1-BENCHMARK.md)。[M0 基准](docs/M0-BENCHMARK.md) 为早期原型数据。

