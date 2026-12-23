# M0 基准与验收记录

2026-12-23 · macOS arm64 · 按 [M0-SPEC](M0-SPEC.md) 的十进制门槛判定

**首轮 No-Go。** wgpu 滚动 P95 超出 1.76 ms。glow 峰值 RSS 为 220,348,416 字节，超过 220 MB 上限 348,416 字节。保留默认 wgpu，未切换后端，未开始 M1。启动和体积均不构成切换理由。

## 同机 Release A/B

每轮 754 个滚动帧间隔。时间单位 ms，体积和 RSS 单位 MB。首帧为提交后的估计值。

| 运行 | 体积 | 首帧 | 空闲 CPU | P50 | P95 | P99 | 峰值 RSS | 纹理峰值 MiB | 切换 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 门槛 | ≤15 | <300 | <0.5% | — | ≤16.6 | — | ≤220 | ≤16 | 引用清零 |
| [wgpu](m0-results/wgpu.json) | 6.786 | 244.95 | 0.380% | 16.65 | **18.36** | 25.15 | 189.19 | 15.97 | 0.572 |
| [glow](m0-results/glow.json) | 4.964 | 264.46 | 0.131% | 8.38 | 12.21 | 16.70 | **220.35** | 15.97 | 0.483 |
| [wgpu 重启](m0-results/wgpu-relaunch.json) | 6.786 | 151.28 | 0.226% | 16.67 | **18.04** | 22.80 | 201.54 | 15.99 | 0.199 |
| [glow 重启](m0-results/glow-relaunch.json) | 4.964 | 205.02 | 0.209% | 8.47 | 12.59 | 16.66 | 213.40 | 15.97 | 0.236 |

重启时 glow 所有自动检查均通过。两轮复用了相同二进制，JSON 中的 SHA-256 可交叉验证。首次超标的记录保留。按契约，仅 wgpu 的体积、启动或兼容性成为障碍时才考虑切换到达标的 glow。目前没有这个依据。

**目录切换。** 两个后端首轮均完成 A 的 1,300 个任务，A、B 均无解码报错。切换前应用持有的 RAM / GPU 分别为 18,844,076 / 16,720,896 字节，切换后立即为 0 / 0。新提交的 96 个请求中 92 个在解码前取消，4 个在途任务完成后丢弃。B 稳定后活动任务为 0。缓存引用归零时进程 RSS 仍分别为 173.44 / 219.23 MB。

**解码吞吐。** [原始 CSV](m0-results/media.csv) 各列为线程数、解码次数、每秒张数。每轮对 64 张 DNG 和 64 张 JPEG 全分辨率解码四遍，含打开文件和生成 RGBA，不经过应用缓存。三个单线程样本为 771.90、774.49、777.60 张/秒，四线程为 2668.24、2634.60、2697.88 张/秒。中位数提升 **3.45 倍**。这里只验证混合批次的并行收益。

## 瓶颈与复核建议

1. wgpu 首轮 418/754 帧超过 16.6 ms，其中 28 帧超过 20 ms。两轮 P50 都接近 60 Hz 的刷新间隔 16.67 ms。glow 首轮只有 9/754 帧超过 16.6 ms。两者分别用 12.55 和 6.38 秒走完相同滚动距离。当前结果符合呈现节奏差异的表现，尚不能归因于某个 GPU 操作。下一轮应分开采样等待交换链、上传、绘制与实际呈现，并固定显示器刷新率。保留原 P95 门槛。
2. glow 首轮 RSS 峰值在滚动阶段出现。两后端纹理字节相同，RSS 相差约 31 MB，无法只用照片纹理解释。建议在同一窗口和相同照片下分档测 RAM 及 GPU 预算，记录驱动分配和暂存副本。重启后的 213.40 MB 表明需要多轮验证余量。
3. 首轮从父进程到 main / 应用构造 / 首次 update 末端 / 首帧估计，wgpu 累计 68 / 156 / 190 / 245 ms，glow 累计 56 / 177 / 212 / 264 ms。开发期间旧构建曾出现 600 ms 以上的首启，其中相当部分在 main 之前。首启离散度仍需在隔离负载下复核。
4. 独立验收时请用真实相机目录再测。缩略图文件大小、方向、厂商预览以及全分辨率回退成本均会影响结果。M0 只提供只读浏览、基础缩放平移和诊断，回收站与外部编辑器接口返回未启用。

## 构建与测试

- `cargo test --workspace --locked` 通过 9 项。覆盖优先级与两阶段取消、完成后切换、RAM 和磁盘缓存、纹理 LRU、方向 1–8、截断及非法偏移、CR3 与 RAF 合成容器、无效 JPEG 回退、真实 LibRaw 多线程解码和错误后复用。
- `cargo fmt --all --check` 通过。依赖树核对通过。core 无第三方运行依赖。media 和 platform 的工作区依赖均只有 core。只选一个渲染器可构建，同时启用或全部关闭均触发预期编译错误。
- macOS 两个 Release 二进制都已启动和测量。Rust 对间接依赖 `block 0.1.6` 发出未来版本兼容性警告，当前编译和测试成功。
- Windows x64 GNU 和 Linux ARM64 GNU 两个后端均用 cargo-zigbuild 完成 debug 交叉编译及链接，未在目标系统运行。为此安装了 Rust 的 x86_64-pc-windows-gnu 标准库目标。复测命令如下。

```sh
for t in x86_64-pc-windows-gnu aarch64-unknown-linux-gnu; do
  for b in wgpu glow; do
    cargo zigbuild --locked --target "$t" -p imagin-ui --no-default-features --features "backend-$b"
  done
done
```

## 复测

在 macOS 桌面会话中执行，保持窗口可见，测量过程中避免鼠标和键盘输入。需要 Rust、Xcode Command Line Tools、Python 3。首次构建会下载 Cargo.lock 中的依赖。无需 CMake、pkg-config 或系统 LibRaw。

```sh
./scripts/bench_m0.sh
# 或者使用两个现有照片目录。微基准仍使用生成的固定批次
./scripts/bench_m0.sh "/path/to/A" "/path/to/B"
# 手动查看。默认使用 bench_corpus/a 和 b
target/m0/wgpu --workers 4
target/m0/glow --folder "/path/to/A" --folder-b "/path/to/B"
# 对相同二进制复测，结果会更新 target/m0 下的 JSON
python3 scripts/measure.py "$PWD/target/m0" bench_corpus/a bench_corpus/b
```

脚本在 `bench_corpus` 创建或更新固定名称的合成文件，请将该目录留给生成器。真实目录仅用于浏览。输出在 `target/m0`，包括两个独立可执行文件、动态库清单、原始 JSON 和吞吐 CSV。脚本非零返回值表示构建、测试或采集失败。性能是否达标看 JSON 的 `gates` 和本报告。默认编译 wgpu，显式选择 glow 需传 `--no-default-features --features backend-glow`。

## 测量口径和局限

- Apple M4，macOS 27.2 (26B123)，arm64，rustc 1.100.1，eframe 0.31.1，Release，LTO，strip，单代码生成单元，opt-level=s。按十进制 MB 计算门槛，缓存按 MiB 配置。两个二进制均仅链接系统动态库。已安装 Swift 应用的 arm64 代码切片为 3,177,968 字节，功能范围不同。未修改或插桩 Swift 工程，未得到同口径的 Swift 运行时数据。
- 按 wgpu、glow 顺序独立启动进程。第一次运行新生成的可执行文件与随后重启分列，未清空操作系统或驱动缓存。从父进程发起启动到第二次 egui update 作为首帧提交后的时间上界估计，每帧限制一次 UI pass。记录 main、应用构造、首次 update 结束的分段计时。此方法不能确定物理显示器首次呈现时间。
- 初始 1100 × 720 逻辑点，默认呈现策略，HUD 关闭。按文件名排序，首屏解码稳定后每次 update 下移 48 点，直至最终行进入虚拟列表（含一行 overscan）。分位数使用相邻 update 开始时间差的 nearest-rank，包含事件循环、同步等待和渲染开销。不能据此得出纯 GPU 绘制耗时或逐张照片无占位帧的结论。
- A 目录 650 张 384 × 256 JPEG、585 个带内嵌 JPEG 的合成 TIFF 容器、65 张无内嵌预览的 256 × 192 CFA DNG。B 目录 16 张。重复模板、文件尺寸和缓存热度均与相机实拍不同。预览提取仅走已知容器布局，最多读 512 KiB 元数据和 32 MiB 候选 JPEG，最多 32 个 TIFF IFD，BMFF 深度上限 6。RAW 快速路径失败时交给 LibRaw。合成容器未覆盖全部厂商变体。
- 解码稳定后使用进程用户态和内核态 CPU 时间之和除以连续空闲墙钟时间，100% 对应一核。空闲期间有输入就重新计时。计时器仅用于自动模式。RSS 峰值取 getrusage，瞬时值取 Mach task_info。GPU 数字按应用持有的照片纹理 RGBA 字节数计算，未包含驱动、交换链、字体、在途上传和延迟释放资源。
- RAM LRU 18 MiB，照片纹理 LRU 16 MiB（含预览）。磁盘缓存有独立 API 和测试，窗口基准不启用。切换前向首批 96 项重新发出请求，立即切至 B。切换时间包括扫描 B 和释放应用引用。已进入 LibRaw 的任务允许完成，返回时丢弃。RSS 不保证同步下降。
- LibRaw 0.22.0 取自 [上游发布包](https://www.libraw.org/data/LibRaw-0.22.0.tar.gz)，SHA-256 为 `1071e6e8011593c366ffdadc3d3513f57c90202d526e133174945ec1dd53f2a1`。vendor 内保留原始源码子集、Makefile.am、版权与许可。cc 按上游源文件列表编译 C++17，启用线程安全构建。每个使用 RAW 的工作线程延迟初始化独占实例，每次解码后 recycle。未启用额外可选解码 SDK。

