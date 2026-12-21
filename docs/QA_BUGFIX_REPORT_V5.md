# v5.0 质量排查与修复记录

本轮在 Windows x86-64 上验证阶段 43 的编译器、标准库和运行时，并对阶段 44 的游戏发布路径单独验收。固定种子为 43，各测试也使用按模块固定的派生种子。测试入口为 [tests/stability/main.rs](../tests/stability/main.rs)，由 `velo-cli` 的 `stability` 集成测试目标收录。

**最终工作区结果**　`cargo test --workspace` 退出 0，汇总 1,507 项通过，0 失败，0 忽略，0 编译警告。稳定性套件 23 项、阶段 44 发布预设 3 项和录制回放集成测试均通过。另有 [WASI 实跑与跨目标结构校验](../crates/velo-cli/tests/stage21.rs) 覆盖 Windows 宿主上的 Linux ELF 和 macOS Mach-O。执行时设置 `CARGO_BUILD_JOBS=5`、`RUST_TEST_THREADS=5`。Windows 上曾因两次 Cargo 同时使用同名测试程序导致链接失败，最终等待上一轮退出后独立复测通过。

## 阶段 43 缺陷与回归

| 范围 | 修复及验证方式 | 永久测试 |
| --- | --- | --- |
| 词法与解析 | 增加严格词法结果转换，保留错误恢复接口。文件基址加源码长度溢出时提前报告，避免计算错误的诊断范围。多语言及组合字符的截断输入验证 UTF-8 字符边界、消息和帮助。覆盖未闭合字符串、插值、括号、宏及 64–256 层缩进。空模块和 128 KiB 合法标识符仍可通过。 | [frontend.rs](../tests/stability/frontend.rs) |
| 语义与头文件 | 验证 1、2、8、16 个头文件组成的环在冷启动和缓存命中时都给出诊断。覆盖类型无限增长的泛型递归、借用冲突和超预算编译期求值。合法 `@noarc` 对照检查 IR 中 retain 与 release 均为零。 | [frontend.rs](../tests/stability/frontend.rs) |
| 优化器 | 缓存中空函数体曾使内联成本计算下溢。内联前检查结构，清除不可达的别名环，修复分支折叠后不可达用户残留。32 组控制流图分别执行 O1、O2、O3，打开 `verify_each` 校验每个 Pass 的支配关系和块参数。另有 32 组损坏的 Phi 输入。 | [optimizer.rs](../tests/stability/optimizer.rs) |
| Wasm 与 GPU | 修复导出类型表中拼错的函数名被静默忽略的问题，校验名称、参数和结果类型。统一前端与直接 GPU IR 的工作组、缓冲区和共享内存限制。验证 vec3 对齐、16 KiB 边界及极端维度，合法输入检查 WGSL 和 SPIR-V。 | [backends.rs](../tests/stability/backends.rs) |
| 资源解码 | 修复 PNG 最后一个扫描行完整时仍可能接受截断尾块的问题。检查 IEND 及 CRC。CSV 严格检查引号和列数，覆盖跨读取块、BOM、转义与多行。另测损坏 ZIP、缺成员、截断或过深 JSON、缺字段的类型化存档、破损主档及备份校验。 | [decoders.rs](../tests/stability/decoders.rs) |
| ARC 与并发 | 统计存活强引用数。将任务等待与互斥锁等待纳入同一环路检查，避免持锁等待需要同一把锁的任务。修复旧版头文件查询晚到后覆盖新版磁盘接口缓存的问题。 | [memory.rs](../tests/stability/memory.rs) · [arc_workers.vl](../tests/stability/arc_workers.vl) |

另用纯 Rust [隔离执行器](../fuzz/src/main.rs) 按前端、语义、优化器、Wasm、GPU、扩展库各 500 次运行。首次有一个子进程在 Windows 返回拒绝访问，单例重放成功。完整复跑 3,000 次，失败 0 次。测试对非法输入接受明确拒绝，对有效输入检查成功结果。崩溃、进程超时或丢失诊断均会使测试失败。

## 五后端核对

[程序生成器](../fuzz/src/programs.rs) 以 20 类模板各生成 8 个测试程序，涵盖整数极值、负余数、深递归、可变捕获与嵌套函数、提前返回和异常路径的析构顺序、空切片、SoA 删除复用、分支和循环。每条路径单独编译运行，按字节比对 stdout，同时核对退出状态和独立计算的预期值。

| 运行路径 | 正常退出 | 预期算术错误 | 与预期一致 |
| --- | ---: | ---: | ---: |
| JIT | 120 | 40 | 160 |
| AOT `-O0` | 120 | 40 | 160 |
| AOT `--fast` | 120 | 40 | 160 |
| Wasm `wasm32-wasi` | 120 | 40 | 160 |
| Stage 2 `velo_self` | 120 | 40 | 160 |

两轮 Release 分别实测 **160/160 组，800/800 次**，两份 TSV 完全相同。参见[逐例结果](assets/qa-v5-backends.tsv)、[执行器](../fuzz/src/differential.rs)及[集成测试](../tests/stability/consistency.rs)。Wasm 由 Wasmi 运行 `_start`，每例燃料上限为 1 亿单位。普通返回记 0，客体整数溢出、除零或显式 unreachable 陷阱按 Velo 约定记 101。Wasm 陷阱自身没有操作系统退出码。其他陷阱、燃料耗尽、构建失败和宿主 panic 均算失败。

自举编译器当前生成 Windows x64 PE，因此五路集成测试限定在该宿主。另跑 [bootstrap.ps1](../scripts/bootstrap.ps1)，Stage 2 与 Stage 3 规范化后 SHA-256 均为 `8fa330adb76d9afd7f913ab668f251f6c6389cb0b7bc5b2eb83ea4ff3e83aea3`。

## 引用计数审计

开启 `VELO_AUDIT_MEM=1`，将涉及进程级审计表的核心测试串行运行。正常核心集分配和释放各 363 次，压力用例各 8,192 次和 12,933 次。故意重复释放以及故意残留一个对象、两个强引用的负例均能触发检测。

独立 Velo 进程分别在 JIT `-O0`、`-O3` 下启动 1,024 个分离任务，经容量 3 的 Channel 传递含字符串的消息，用 Mutex 验证累加结果。两轮均为 7,176 次分配与释放，退出时存活对象、强引用、非法释放和重复释放均为 0。混合等待回归执行 256 轮，数据库用 8 个线程各查询 128 轮，并核对重开后的磁盘缓存。

## 阶段 44 游戏交付

- [实测报告与原始数据](VELOPLAY_SOAK_V5.md)记录桌面、CPU 各 100,000 帧及图形路径调整前的基线。新增显式释放纹理与离屏目标。Windows 优先 DX12 后，10 个采样点专用显存为 316.18–317.31 MiB。Rust 存活字节首末相同。离线 PCM 检查不覆盖实体声卡。
- [输入与回放](../crates/velo-cli/tests/stage44_input.rs)检查录制与重放输出一致、截断录像拒绝。另测按住、失焦、聚焦、恢复时的输入边沿与音频位置。录像只记录输入和时间，游戏使用的外部状态及随机种子仍由游戏控制。
- [桌面故障报告](../crates/velo-cli/tests/stage38_desktop.rs)覆盖 VPAK、游戏版本和运行时错误。Windows 实际触发除零，弹框关闭后退出 101，本地报告含版本、系统信息、Velo 源码调用栈与原生栈。
- Linux x86-64 在 Ubuntu 26.04 的 WSLg 环境中实跑。缺少 X11 键盘库时，原有窗口初始化及提示框会先后触发 Rust panic。[启动预检](../crates/velo-game/src/window.rs)改为返回具体缺库诊断，复测记录本地报告、退出 101，无二次崩溃。仅向进程提供系统缓存解包的 X11 运行库后，真实窗口完成 50 帧，录制并无头回放成功。该环境没有默认 PCM 设备，音频使用静音回退。
- [发布预设](../crates/velo-cli/tests/stage44_bundle.rs)保护现有输出，拒绝把发布文件写入资源树，检查 ZIP 内容。用[交付验收脚本](../scripts/test-game-presets.ps1)从空目录运行 Windows GUI 程序，解压后经本机 HTTP 验证 WebGPU、WebGL2、全屏、语言切换和非静音输出。修复移动端设备像素比为 2 时触摸坐标与画布尺寸不一致，390 × 844 模拟视口的画布实际为 780 × 439。网页验收使用桌面 Chromium 模拟触屏，未上传至第三方平台。

《暮光航线》Windows、Linux 和 ZIP 三份 Release 产物的 VPAK 均为 37,788 字节，共 5 项，SHA-256 均为 `9f483f75ff55f3f826ba07af8dd79e2bc1167fa2522b4d935d11bdd0bde9287a`。Linux 另用录制和回放选项冲突触发故障，核对提示窗所属进程和标题后关闭，退出 101。Windows、Linux 各自按原生宿主构建。

## 复现

从仓库根目录执行。对拍结果写入新的 `target/qa43-<种子>-<进程号>/`，包含输入程序、各端标准输出、错误输出与汇总 TSV。游戏运行时的构建依赖见[游戏打包与验收](GAME_BUNDLE.md)。

```powershell
cargo build --release --locked -p velo-cli -p velo-rt -p velo-fuzz
.\scripts\bootstrap.ps1
.\target\release\velo-fuzz.exe --seed 43 --steps 3000 --timeout-ms 15000
.\target\release\velo-fuzz.exe --differential --seed 43 --cases 160 --timeout-ms 60000 --jobs 4
$env:VELO_AUDIT_MEM = '1'
cargo test --locked -p velo-rt -p velo-db -- --test-threads=1 --nocapture
Remove-Item Env:VELO_AUDIT_MEM
cargo test -p velo-cli --test stability
.\scripts\build-game-web.ps1
.\scripts\test-game-presets.ps1
.\scripts\soak-game.ps1 -Mode desktop
.\scripts\soak-game.ps1 -Mode cpu
cargo test --workspace
```
