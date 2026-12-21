# Velo 编程语言项目开发规范 (AGENTS.md - v3.0)

## 1. 核心架构红线（不可违背）
- **编译器与运行时零 C++ / 零 Python 依赖**：Velo 的前端、增量查询引擎、优化器、原生/Wasm/GPU 后端、运行时、标准库、LSP、DAP、文档生成器、包管理器及自举编译器，均严禁依赖 C++（禁止 LLVM、GCC、Clang、C++ 预处理器）和 Python。
  - *明确边界 1*：`benchmarks/suite/` 下的 `.cpp` / `.py` 仅作跨语言对照测速，不参与 Velo 构建。
  - *明确边界 2*：阶段 24 开放的 `extern "C"` FFI 属于**用户应用层能力**，用于让 Velo 编写的应用程序调用操作系统动态库或图形驱动；Velo 编译器与标准核心运行库自身不得反向依赖任何 C++ 库。
- **核心技术栈**：Stage 0 宿主编译器全部采用纯 Rust 编写（`cranelift` 原生后端、`wasm-encoder` Wasm 后端、`naga` + `wgpu` GPU 后端、`object` 目标文件处理、`tower-lsp` 编辑器协议）；自举分支 `compiler/velo_self/` 全部采用 Velo 语言自身编写。
- **设计哲学**：**写起来像 Python，跑起来像 C++，同时面向全平台、异构硬件与工程级可维护性**。

## 2. v3.0 新增语言与平台特性基线
- **双模式内存安全**：日常代码默认使用“逃逸分析 + 确定性 ARC”；性能极限模块或函数可标注 `@noarc` 并配合 `region` 区域作用域与编译期借用/移动检查，确保该作用域内生成的 IR 不含任何 ARC 引用计数指令。
- **异构计算语法**：支持 `@kernel` 装饰器编写数据并行 GPU 计算函数（配合 `std.gpu.Buffer[T]`），经由 `velo-gpu` 编译为 WGSL / SPIR-V 并通过 `wgpu` 在本地显卡（Vulkan / DX12 / Metal）调度执行。
- **多目标与增量编译**：统一通过 `velo-db` 查询数据库驱动编译与 LSP，支持 `--target windows-x86_64 | linux-x86_64 | macos-arm64 | wasm32-wasi`。
- **应用层 FFI 规范**：支持 `extern "C" fn ...` 声明、`@repr(C)` 结构体内存布局约束，所有外部函数调用必须在 `unsafe` 块中执行。

## 3. 目录职责划分（16 Crates + 自举目录）
- `crates/velo-db`: 基于查询与依赖追踪的增量编译核心引擎（CLI 与 LSP 共享缓存）
- `crates/velo-lexer`: 词法分析器
- `crates/velo-ast`: 抽象语法树（含 `.vlh`、`@noarc`、`region`、`@kernel`、`extern "C"` 节点）
- `crates/velo-parser`: 递归下降 + Pratt 解析器与错误恢复
- `crates/velo-sema`: 类型推导、单态化、`comptime`、`@noarc` 借用与生命周期检查、`@kernel` 合法性校验
- `crates/velo-ir`: SSA IR 降级、RAII `__drop__` 插入、ARC / `@noarc` 差异化内存指令生成
- `crates/velo-opt`: 独立 SSA 优化引擎（SROA、SCCP、GVN、LICM、内联、BCE、循环展开、SIMD、LTO、PGO）
- `crates/velo-codegen`: Cranelift 原生后端、DWARF/PDB 调试信息生成、交叉编译目标与链接编排
- `crates/velo-wasm`: 纯 Rust `wasm32-wasi` 字节码后端与轻量浏览器/OJ 沙箱运行桥接
- `crates/velo-gpu`: 纯 Rust `@kernel` IR 到 WGSL/SPIR-V 编译器（`naga`）与 `wgpu` 执行运行时
- `crates/velo-rt`: 纯 Rust 原生运行时（ARC、Arena/Region 分配器、并发调度、采样剖析器挂钩）
- `crates/velo-cli`: 统一 CLI（`new`/`run`/`build`/`test`/`fmt`/`repl`/`check`/`pkg`/`doc`/`profile`/`bench`）
- `crates/velo-lsp`: 跨编辑器语言服务器（直接复用 `velo-db` 增量查询）
- `crates/velo-dap`: 源码级调试适配器（Debug Adapter Protocol，支持断点、单步、栈帧与变量查看）
- `crates/velo-doc`: 从 `###` 文档注释自动生成静态 HTML API 文档站点
- `crates/velo-pkg`: 语义化版本解析器、锁文件管理与本地/远程轻量包注册表客户端
- `compiler/velo_self/`: **Velo 自举编译器源码**（使用 Velo 编写的前端、中端与原生/Wasm 后端）
- `stdlib/`: Velo 完整标准库（新增 `std.gpu`、`std.wasm`、`std.ffi`）
- `editors/vscode/`: VS Code 扩展（v3.0 新增 DAP 调试配置、火焰图预览面板、`.vl`/`.vlh` 与 `@kernel` 高亮）

## 4. 质量与验收门禁
- 每次修改必须运行 `cargo test --workspace` 并确保通过。
- `@noarc` 单元测试必须自动断言对应函数的 IR 中出现 0 次 `velo_arc_retain` 与 `velo_arc_release` 调用。
- 涉及多目标构建时，必须通过 `wasm32-wasi` 端到端运行测试及非宿主目标的目标文件/产物结构校验。
- 涉及 GPU 测试时，若运行环境无可用物理 GPU，允许自动回退至 `wgpu` 软件渲染适配层或仅验证 WGSL/SPIR-V 编译校验器通过。
- 自举阶段（阶段 25～26）必须通过 `bootstrap` 脚本验证：Stage 1 编译 Stage 2，Stage 2 编译 Stage 3，剥离构建元信息后 Stage 2 与 Stage 3 二进制哈希一致。

## 5. Velo v4.0 产品化与实测红线
- **内置 Prelude（零导入开箱即用）**：`print`、`println`、`input`、`input_int`、`input_ints`、`scan`、`len`、`sum`、`min`、`max`、`abs`、`sort`、`swap`、`range` 均作为默认预导入（Prelude），日常单文件无需手写任何 `import` 即可直接使用。
- **诚实压测红线**：性能基准对比（Velo vs C++ vs Python）严禁硬编码结果、严禁跳过真实计算、严禁削弱对照组算法；所有成绩必须由真实编译后的二进制文件在相同输入与相同输出校验（MD5 一致）下实测生成。
- **文档零幻觉红线**：任何写入教程或官网的 `.vl` 代码片段，必须经自动脚本调用本机 `velo run` 真实运行并通过断言后才允许写入文档。
- **v4.0 新增目录**：
  - `apps/velo-studio/`: 基于 Tauri v2（纯 Rust 后端）的 Velo 专属轻量 IDE 及 Windows `.exe` 安装包构建配置
  - `website/`: Velo 官方网站静态站点源码（展示、基准对比图、在线演练、学习教程与 `.exe` 下载页），部署至 Netlify
  - `docs/LEARN_VELO_V4.md`: 由 Codex 基于真实代码库与实跑验证生成的完整学习教程

## 6. VeloPlay 游戏库（v4.0 游戏引擎扩展）开发规范
- **零 C++ / 零 Python 底层红线延续**：游戏引擎运行时严禁依赖 SDL2、GLFW、FreeType、OpenAL、Box2D 等任何 C/C++ 库；全部采用 100% 纯 Rust 生态构建（`winit`、`wgpu`、`cpal`、`symphonia`、`image`、`fontdue`、`gilrs`、`rapier2d`、`glam`、`gltf`）。
- **双轨极简 API 设计**：
  - **新手/原型模式**：提供 `@game(...)` 装饰器与顶层 `update(dt)` / `draw(g)` 自动托管窗口、帧率与输入，代码量少于等价 Pygame。
  - **工程/中大型游戏模式**：同时提供完整 `SceneManager`、对象组件/ECS、固定时间步物理、资产管理、粒子/瓦片/UI、轻量 3D 与联机模块。
- **游戏库新增目录**：
  - `crates/velo-game`: 纯 Rust 游戏引擎核心与运行时 ABI 导出（原生桌面 + Wasm 双目标）
  - `stdlib/game/`: Velo 编写的高层极简游戏标准库（`std.game`、`std.game.physics`、`std.game.audio`、`std.game.ui`、`std.game.tilemap`、`std.game.d3`、`std.game.net`）
  - `examples/games/`: 可实际编译运行的标杆游戏合集（2D 动作/塔防、物理弹射、3D 漫游）

## 7. Velo v5.0 (最终正式版 LTS) 生态扩展与发布门禁
- **严守纯 Rust 零 C/C++ 依赖红线（特别防误引入清单）**：
  - 网络 TLS 必须使用纯 Rust `rustls`，严禁引入 `openssl-sys` / `native-tls`。
  - 本地数据库必须使用纯 Rust `redb` 或纯 Rust 存储实现，严禁引入 C 版 `rusqlite` / `libsqlite3-sys`。
  - 图像处理、表格、压缩与 PDF 必须使用纯 Rust crate（`image`、`imageproc`、`resvg`、`csv`、`calamine`、`rust_xlsxwriter`、`zip`、`flate2`、`lopdf`）。
- **语法冻结与游戏开发优先原则**：
  - 支持 `@derive(Debug, Clone, Eq, Json, Save)`、链式比较（`0 <= x < w`）、空值安全链（`a?.b ?? default`）、`@soa` 结构体数组自动内存布局优化、以及 `velo run --hot-reload` 游戏热重载。
  - v5.0 完成后冻结核心语法与公开标准库 API（进入 LTS 兼容模式）。
- **最终发布强制门禁**：
  - `cargo test --workspace` 100% 通过，零编译警告。
  - 编译器与解码器 边界条件回归测试零 Panic / 零无限循环；五后端差异对拍 100% 一致；游戏引擎 10 万帧浸泡测试零内存泄漏。
  - 教程与官网中全部 `.vl` 示例代码必须经自动实跑脚本 100% 验证通过。
- **v5.0 新增目录**：
  - `crates/velo-ext`: 扩展常用标准库纯 Rust 运行时桥接（`std.img`、`std.http`、`std.db`、`std.save`、`std.csv`、`std.excel`、`std.zip`、`std.pdf`、`std.num`、`std.ai`）
  - `tests/stability/`: 编译器前端/中端/后端与资产解码器模糊测试套件及回归语料库
  - `examples/games/velo_defender_5/`: v5.0 旗舰级完整独立游戏标杆工程
