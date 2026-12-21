# Velo 跨语言性能回归实验室

[完整报告](../V5_BENCHMARK_REPORT.md) 对比同一份输入下的 Velo 基线、Velo 优化版、原生 C++ 和 CPython。计时器、数据生成器、MD5 与统计逻辑都用 Rust 编写。只有显式传入 `--compare-cpp` 才会执行本目录中的独立对照。

## 复现一次测量

在仓库根目录运行以下命令，Windows 使用 PowerShell。

```powershell
cargo build --release --locked -p velo-cli -p velo-rt
.\target\release\velo.exe bench --compare-cpp --quick
.\target\release\velo.exe bench --compare-cpp
```

Linux 或 macOS 使用 `./target/release/velo`。跨语言模式需要提供支持 C++17 和线程的 g++ 以及 Python 3.10+。命令优先使用 `VELO_BENCH_CXX` 和 `VELO_BENCH_PYTHON` 指定的可执行文件，也可以从 PATH 查找。Windows 还会查找 Dev-Cpp 的 MinGW64 安装目录。非 Windows 系统默认调用 `python3`。这两个环境变量只填路径，编译参数由计时器传递。

```powershell
$env:VELO_BENCH_CXX = 'C:\Program Files (x86)\Dev-Cpp\MinGW64\bin\g++.exe'
$env:VELO_BENCH_PYTHON = (Get-Command python.exe).Source
.\target\release\velo.exe bench --compare-cpp --case matrix
```

| 命令 | 输入与产物 |
| --- | --- |
| `velo bench --generate-only` | 只生成六份完整输入，输出文件名、字节数和 MD5 |
| `velo bench` | 只测 Velo 两档，仍与已知正确的输出摘要核对 |
| `velo bench --compare-cpp` | 正式测量四个版本，通过后原子替换 `benchmarks/V5_BENCHMARK_REPORT.md` |
| `velo bench --case sort --compare-cpp` | 只测排序，报告在 `target/velo-bench/full/report.md` |
| `velo bench --quick --compare-cpp` | 小规模联调，预热一次、实测两次，写入 `target/velo-bench/quick/report.md` |

默认从当前目录的 `benchmarks/suite` 读取源码和 [outputs.md5](outputs.md5)。其他目录可使用 `--root <包含 suite 的目录>`。命令会编译并运行这里的源码，请使用受信任的本地目录。输入、可执行程序、字节码及 Velo 的 `.s` 清单放在当前目录的 `target/velo-bench/{full,quick}` 下。缩小规模、指定单项或省略对照均不会覆盖正式报告。测试失败返回非零退出码，保留上一份完整报告。

## 六组对照

| 名称 | 完整输入 | 小规模 | 算法与检查目标 |
| --- | --- | --- | --- |
| [hld](hld.vl) | 100000 个节点和 100000 次操作 | 512 和 512 | 重链分解、永久懒标记加法线段树、路径与子树读写 |
| [matrix](matrix.vl) | 两个 512 × 512 矩阵 | 32 × 32 | 转置后按行点积、binary64、连续加载与 SIMD |
| [sort](sort.vl) | 2000000 项 | 8192 项 | 双向快速排序与短段插入排序，逐项检查非降序 |
| [sieve](sieve.vl) | 上界 20000000 | 100000 | 压缩奇数位图的埃氏筛、64 位位计数与下标检查 |
| [json](json.vl) | 10485760 字节 | 65536 字节 | 固定字段的 JSON 记录流、字符串切片、哈希分组和分页 Arena |
| [ray](ray.vl) | 320 × 180，每像素 8 次采样 | 48 × 32，每像素 2 次 | 四个并行任务，射线与球面求交，灰度加权和 |

每行同名的 `.cpp` 和 `.py` 都实现相同算法。具体输入格式、算法、数值上界和预期输出见[离散算法](DISCRETE.md)和[数值计算与 JSON](NUMERIC.md)。整数按 64 位数据域设计，CPython 的整数表达式使用任意精度，依靠输入界限保证结果落在相同的 64 位范围内。光追比较渲染结果的校验值，省去图像文件编码。JSON 只解析输入生成器规定的记录格式。

## 计时与解释

1. [生成器](generate.rs) 对每个场景重新设置固定种子。各版本重开相同的只读输入作为标准输入。输出为 ASCII 十进制校验值，行尾统一为 LF。
2. Velo 对比 `-O0` 与 `-O3 --lto -C target-cpu=native`，两版均保留安全边界检查并输出汇编。原生对照使用 `g++ -O3 -march=native -ffp-contract=off -std=c++17 -pthread`，禁止隐式浮点乘加收缩以保持结果一致。脚本对照先在临时构建目录编译成字节码，再通过隔离模式启动。
3. 各场景分别预热 3 轮、计时 10 轮，每轮轮换首发版本。每个样本均启动独立进程。使用 Rust 单调时钟测量启动至捕获输出并退出的墙钟耗时，计入读入、运行时初始化和并发调度，排除编译、输入生成与 MD5 核对。
4. 每次预热和实测均核对输出字节和 MD5。摘要表依次为场景名、小规模摘要、完整规模摘要。首个版本也必须匹配已知结果，遇到非零退出码、空输出、换行差异或摘要不符就停止。MD5 仅用于回归检查。
5. 报告列出原始纳秒数，中位数取中间两项平均值，P95 使用最近秩法，十个样本时为最大值。加速比小于 1 表示优化后变慢。原生对照差距是相对耗时百分比，正值表示 Velo 耗时更多。比较编译器版本时请保持输入摘要、机器、负载和工具链一致，先保留原报告，再重复运行。

## 下钻到热点循环

```sh
velo build benchmarks/suite/matrix.vl -O3 --lto -C target-cpu=native --emit-ir --emit-clif --emit-asm -o target/matrix
```

在四个输出文件中搜索 `Velo function dot`，从 `matrix.after.ir` 的向量运算跟到 `matrix.clif`，再按相同的 `@xxxx` 标记查看 `matrix.s` 中的机器码。可在另一输出名下添加 `-C no-vectorize` 做对照。详见[机器码诊断](../../docs/NATIVE.md#对照-ir-与机器码)。
