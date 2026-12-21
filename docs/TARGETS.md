# Velo 多目标构建指南

从仓库根目录执行 `cargo build --release --locked -p velo-cli -p velo-rt`。以下命令的 `velo` 指向本次构建的 `target/release/velo`，Windows 下为 `target\release\velo.exe`。也可把命令开头的 `velo` 换成 `cargo run -p velo-cli --`。运行 `velo target list` 查看本机的选择和 sysroot 目录。

## 目标与条件编译

| `--target` | `@cfg(os = ...)` | `@cfg(arch = ...)` | 输出 |
| --- | --- | --- | --- |
| `windows-x86_64` | `windows` | `x86_64` | AMD64 COFF `.obj`，具备链接环境时生成 PE32+ `.exe` |
| `linux-x86_64` | `linux` | `x86_64` | ELF64 `.o` 和静态 ELF 可执行文件 |
| `macos-arm64` | `macos` | `aarch64` 或 `arm64` | ARM64 Mach-O `.o`，具备链接环境时生成 Mach-O 可执行文件 |
| `wasm32-wasi` 或 `wasm32-wasip1` | `wasi` | `wasm32` | WASI Preview 1 核心模块 |
| `wasm32-wasip2` | `wasi` | `wasm32` | 导出 `wasi:cli/run` 的 Preview 2 命令组件 |
| `wasm32-browser` 或 `wasm32-unknown-unknown` | `unknown` | `wasm32` | 零导入核心模块，供网页或嵌入式宿主调用 |

也接受 `x86_64-pc-windows-msvc`、`x86_64-unknown-linux-gnu` 和 `aarch64-apple-darwin`。目标条件在模块与头文件加载时生效。用[条件编译示例](../examples/stage21/targets.vl)构建多个目标，可以核对不同的入口符号。目标切换复用可共享的前端和 SSA 查询。后端缓存键包含目标、优化等级、程序内容和导出 ABI。打开 `--timings` 可查看命中记录。

## WASI 与浏览器

```sh
velo build examples/stage21/sum.vl --target wasm32-wasi -O3 --lto --emit-ir --emit-web-glue -o target/sum.wasm
velo build examples/stage21/sum.vl --target wasm32-wasip2 -O3 -o target/sum-p2.wasm
velo build examples/stage21/library.vl --target wasm32-browser -O3 --lto --emit-web-glue -o target/library.wasm
```

[求和程序](../examples/stage21/sum.vl)读取整数个数，随后读取相应数量的整数。输入 `4 9 15 -2 20`，应输出 `42`。Preview 1 宿主调用 `_start()`，只需提供实际用到的 `wasi_snapshot_preview1.fd_read` 和 `fd_write`。Preview 2 使用随编译器提供的命令适配器和 `wit-component` 生成标准组件，要求有 `fn main()`。宿主需要支持 WASI 组件模型。

打开 `target/sum.html`，选择 `main()` 后输入数据并运行，或选择 `add`，把 `17 25` 填入参数栏。页面通过同目录的 `sum.js` 加载内嵌的零导入模块，无需网络请求或本地 HTTP 服务。每次点击运行都会创建新实例。与 WASI 一起使用 `--emit-web-glue` 时，网页沿用本次构建已经裁剪好的 SSA，替换为浏览器输入输出。如果需要 `os = "unknown"` 分支，直接指定 `--target wasm32-browser`。

### JavaScript 调用

加载生成的 `library.js` 后，可以从页面脚本中调用[导出函数](../examples/stage21/library.vl)。

```js
const app = await Velo.instantiate()
console.log(app.exports.fib(12n))             // 144n
console.log(app.exports.midpoint(1.5, 4.5)) // 3
```

加载求和示例的 `sum.js` 后，可向一个新实例提供输入。

```js
const app = await Velo.instantiate("4 9 15 -2 20\n")
app.exports._start()
console.log(app.output()) // "42\n"
```

只需要 `.wasm` 时，使用 `wasm32-browser` 编译，直接把字节传给 `WebAssembly.instantiate(bytes, {})`。实例导出 `memory` 和以下缓冲接口。地址和字节长度均为 `i32`。内存增长后应重新读取 `memory.buffer`。

| 函数 | 行为 |
| --- | --- |
| `velo_alloc(size) -> ptr` | 为输入分配线性内存 |
| `velo_input(ptr, len)` | 使用写入指定范围的 UTF-8 数据作为标准输入 |
| `velo_output_ptr() -> ptr` | 返回累积输出的首地址 |
| `velo_output_len() -> len` | 返回 UTF-8 输出字节数 |

`std.wasm` 提供 `alloc(bytes: Int) -> Int`、`memory_pages() -> Int`、`scanner() -> std.io.FastScanner` 和 `println[T](value: T)`。每页 65536 字节。原生 JIT 的对应接口使用线程本地字节缓冲模拟线性地址。Wasm 运行时按可达性生成，支持缓冲 I/O、UTF-8、记录、区域、Vec、Map 和建立在它们之上的常用集合。文件系统、网络和线程等宿主服务未全部移植。遇到缺失的运行时符号会报告名称。浮点文本按 15 位有效数字处理，极端值的末位可能与原生结果不同。

## 原生目标与运行时

```sh
velo target list
velo target add linux-x86_64
velo build examples/stage21/sum.vl --target linux-x86_64 -O3 -o target/linux-sum
velo build examples/stage21/targets.vl --target windows-x86_64 --emit-object -o target/targets.obj
velo build examples/stage21/targets.vl --target macos-arm64 --emit-object -o target/targets-arm64.o
```

`--emit-object` 只生成原生可重定位物件。没有 `main` 的导出库也会自动使用该模式。跨宿主构建 Windows 或 macOS 时，缺少相应链接器设置会保留物件并提示所需配置。所有原生目标文件都经过格式、架构及公开代码符号校验，链接结果还会检查入口和可执行段。

### sysroot

默认根目录为 `$HOME/.velo/sysroot`。设置 `VELO_HOME` 时使用其 `sysroot` 子目录，设置 `VELO_SYSROOT` 可直接指定根目录，优先级最高。`target add` 支持离线安装，输出到 `<根>/<目标>/lib/`。静态库为 `velo_rt.lib` 或 `libvelo_rt.a`，旁边的 `.sha256` 文件用于检测损坏。使用 `--from` 时请从可信来源提供和当前编译器匹配的静态库。库的架构与 ABI 符号在安装前校验。

- Windows 和 macOS 本机构建可直接查找编译器旁的完整 `velo-rt`，也可用 `VELO_RT_LIB` 指定位置。`target add` 将它复制到 sysroot。
- 非宿主原生目标和 Linux 的默认离线安装会用 Cranelift 生成精简静态库，包含整数输入、整数和布尔输出、字符、字符串打印和拼接、数值向量及纯标量记录等。内置 Linux 链接器使用该库处理重定位并写入独立 ELF，不需要目标机器的动态加载器。即使没有运行 `target add`，默认的 Linux 链接器也能即时生成这份库。
- 使用浮点格式化、含引用字段或元素的对象、其他完整系统库功能时，需要完整目标运行时和平台链接环境。可运行 `velo target add macos-arm64 --from path/to/libvelo_rt.a` 导入已有静态库。用 `VELO_LINKER_WINDOWS_X86_64`、`VELO_LINKER_MACOS_ARM64` 或 `VELO_LINKER_LINUX_X86_64` 指定目标链接器。此路径由 Rust 驱动调用，需相应的 Rust 目标标准库和平台 SDK。Linux 完整静态库需要配套的外部链接环境。
- Wasm 的运行时代码直接写入模块，无需原生静态库。`target add wasm32-wasi` 和 `target add wasm32-wasip2` 可安装自带的 WASI 命令适配器，浏览器目标可安装 `std.wasm` 接口源码。未安装时使用编译器内嵌资源。

### 编译选项与验证

`-O0` 至 `-O3`、`--lto`、`--emit-ir` 和 `--timings` 可用于上述目标。跨平台编译采用目标基线 CPU。`-C target-cpu=native` 只适用于本机。PGO 使用默认本机管线。Wasm 从 SSA 直接编码，不提供 CLIF 或原生汇编清单。普通向量指令可以按通道降级，需要严格单次舍入的浮点向量 FMA 暂不支持。

```sh
cargo test -p velo-wasm
cargo test -p velo-codegen --test targets
cargo test -p velo-cli --test stage21
cargo test --workspace
```

端到端测试使用纯 Rust 的 Wasmi 执行 Preview 1 和零导入核心模块，使用 wasmparser 检查 Preview 2 组件及命令接口，使用 object 检查原生格式和导出符号。
