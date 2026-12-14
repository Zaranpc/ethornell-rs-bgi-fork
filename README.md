# ethornell-rs-bgi

**Ethornell / BURIKO General Interpreter（BGI）引擎的社区分支**，用于让 BGI 视觉小说在 Android 与桌面端运行。

> **这不是原版引擎，也不是官方分支。**
> - 上游项目：[xmoezzz/ethornell-rs](https://github.com/xmoezzz/ethornell-rs)（MPL-2.0）——BGI 引擎的 Rust 重实现；
> - BGI 原引擎由 **BURIKO（Buriko General Interpreter / Ethornell）** 开发；
> - 本仓库是对上述重实现的社区分支，保留上游全部版权与许可证声明，修改文件仍按 **MPL-2.0** 提供。

## 实机截图（Android · 《巧可甜恋3》）

以下截图全部来自 Android 真机，由 **[YukiHub Plus](https://github.com/Zaranpc/YukiHub-Plus)**
通过本分支构建的 `libethornell_mobile.so` 运行《巧可甜恋3》（BGI 1.678）：

![标题画面](images/ac3-android-title.jpg)

*标题画面。*

![数据读取（存读档）界面](images/ac3-android-dataload.jpg)

*数据读取：缩略图、日期、对白摘要、自动存档/数据锁定状态正常。*

![おまけ（CG/背景鉴赏）](images/ac3-android-omake.jpg)

*おまけ鉴赏：背景/CG 缩略图网格、分类与分页正常。*

**修复状态：已完成。** 标题 → 路线选择 → 剧情对白 → 存读档 → 鉴赏，
整条链路已在 Android 真机与 Windows 桌面端分别验证。

## 这个分支解决什么

上游 ethornell-rs 以桌面端为主，且对 BGI 1.678 的脚本注册方式假设了 1.622 的布局。
本分支补上 Android 宿主与 BGI 1.678 的兼容性，目标是让
**[YukiHub Plus](https://github.com/Zaranpc/YukiHub-Plus) 的 BGI 入口能够完整运行《巧可甜恋》系列**，
尤其是《巧可甜恋3》。

## 已修复的关键问题

### 1. 选择路线后返回标题（已修复）

**现象**：标题 → 选择路线（みくりアフター 等）→ 画面淡出并返回标题，无法进入剧情。

**根因**：路线名由上游脚本函数返回，存放在调用方栈帧中；解释器在复用帧内存时把这段
内存清零，游戏随后读到空文件名，判定进入剧本失败并退回标题。

**修复**：帧指针调整时不再清零复用区（与 PC 行为一致，仅做边界校验），
并补充对应的回归测试，确保返回的路线名在帧复用后仍然有效。

### 2. BCS 剧本标签与扩展指令（已修复）

- **F7 标签表**：此前只接受 `__` 前缀，导致 `AC3_01mikuri_a` 等正常标签被丢弃；
  现在接受标识符形式的标签，并排除诊断文本；
- **扩展指令 `0x40E`**：该作脚本使用了超出标准分派范围的指令，现单独允许并保持后续解析对齐；
- 移除了无操作数指令的逐条警告，避免日志噪声掩盖真正的问题。

### 3. 其它 BGI 1.678 兼容修复

- **脚本函数表**：按游戏实际打开的 `RecordTableOpen(1832, 8)` 学习 slot，不再假设 1.622 的地址
  1768（本作 1768 是无关标志位），并提供引擎自建表兜底；
- **脚本索引**：函数描述符的 `script_index` 改为按注册顺序生成；
- **跨脚本调用**：`RecordTableFetch` 支持在相同记录长度的表之间按名字查找；
- **双位图转场**：`GraphConfigureSpriteDualBitmap` 允许 4:3 画布（1920×1440）与 16:9 窗口截图
  （1920×1080）尺寸不同，缩放次图后继续，而不是让脚本致命退出。

## 性能优化（Android）

- **GPU 合批**：合并相邻且渲染状态一致的四边形，减少管线、采样与裁剪状态切换；
- **文字纹理保留**：近期使用过的文字纹理缓存复用（有界：128 条 / 8 MiB 空闲存储）；
- **静态画面**：画面无变化时跳过重复 GPU 提交，保留周期刷新与表面丢失后的重试；
- **存档读取**：配置槽先读取 64 字节头并通过同一描述符校验长度；目录索引复用，保留覆盖层
  与失效语义；
- **位图内存复用**：同尺寸克隆复用既有分配，减少整块复制与清零；
- **裁剪优化**：整行裁剪走连续拷贝，避免逐行小拷贝。

## 当前已知限制

- `ev/mov/text/ui` 使用 EVB 新容器，暂未实现，EVB 内资源不可见；
- 影片仅支持 MPEG；SWF/WMV/BMV/MP4/IME/CDDA 未实现；
- `StringsDB` 等少量查询会返回不存在（原版同样如此，不影响标题与菜单）；
- 部分字体未安装时会回退到替代字体。

## 如何反馈日志

1. 复现问题；
2. 等 5～10 秒，让日志把引擎内部记录镜像进公开日志；
3. 取出日志 `yukihub_ethornell.log`：它写在**你配置的扫描根目录**下（取包含该游戏路径的最长扫描根，
   例如扫描根 `/storage/emulated/0/Galgame` 时文件就是该目录下的 `yukihub_ethornell.log`；
   扫描根不可写时退到 `/storage/emulated/0/Download/yukihub_ethornell.log`）；
4. 一并提供：设备型号、Android 版本、游戏名与引擎版本（标题窗口或 `BGI.gdb` 中的 `1.xxx`）。

日志为追加写入、每行带时间戳；其中 `[ENGINE]` 行是引擎内部 tracing 的增量镜像，
`[WATCH]` 行每 5 秒记录一次引擎阶段，`[PERF]` 行记录超过 500ms 的帧。
需要更详细的原生调用时可同时提供 `adb logcat -s EthornellActivity` 的输出。

## 与 YukiHub Plus 的关系

本分支由 [YukiHub Plus](https://github.com/Zaranpc/YukiHub-Plus) 使用：
YukiHub Plus 用本分支构建 `libethornell_mobile.so`，其 JNI 桥（`ethornell_bridge.c`）属于
YukiHub Plus 自身代码（GPL-3.0），只通过公开的 `ethornell_android_*` C ABI 与本库交互。
本分支不包含任何游戏数据。

## 致谢（本分支新增）

以下感谢是本分支补充的，上游 README 未包含，也不代表上游作者参与或认可本分支：

- 感谢 **[ethornell-rs](https://github.com/xmoezzz/ethornell-rs)** 的作者：本分支的全部兼容性工作
  都建立在其 Rust 重实现、C ABI 与宿主框架之上；
- 感谢 **BURIKO** 设计并提供了 Ethornell / BGI 这一脚本与图形体系；
- 感谢提供日志、复现与测试反馈的玩家。

## 构建

```sh
# 桌面端
cargo build --release

# Android（aarch64）
cargo build --release -p ethornell-mobile --target aarch64-linux-android
```

Android 构建需要 NDK 工具链（clang / llvm-ar）以及
`CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER` 环境变量。
仓库不包含 `target/` 构建产物、游戏数据与本机路径信息。

## 目录结构

```
crates/ethornell-app       宿主运行时、图形、文件策略
crates/ethornell-vm        脚本 VM 与原生调用分发
crates/ethornell-script    BP/BCS 脚本解析与反编译
crates/ethornell-mobile    Android C ABI / 移动端入口
crates/ethornell-cli       命令行工具（归档、反编译、资源导出）
crates/ethornell-render    渲染后端
crates/ethornell-audio     音频
src/                       桌面/上游主程序与 ADR 文档
platform/                  Android ABI 头文件与文档
```

## 许可证

继承上游 **MPL-2.0**（见 `LICENSE`，未修改）。本分支修改的文件继续以 MPL-2.0 提供，
上游版权声明保持不变。
