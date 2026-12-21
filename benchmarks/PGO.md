# 阶段 16 全程序优化与性能画像实测

2026-12-16 在 Intel Core Ultra 9 275HX、Windows 10.0.26300、`x86_64-pc-windows-msvc` 上测试工作区 release 编译器。使用 Cranelift AOT 和 rustc 1.100.1。

## 10 万节点与 10 万次树操作

使用原有 [hld.vl](hld.vl) 的固定数据，对同一源码统一开启 `-O3 -C target-cpu=native --emit-asm`。每个版本构建一次，分三轮串行启动独立进程，轮换起始版本。下表仅统计程序内置的 `hld_ns`，换算为毫秒，排除启动、构造输入、建树、最终校验与打印。训练版只用于收集画像。

| 构建选项 | 第一轮 ms | 第二轮 ms | 第三轮 ms | 中位数 ms | 可执行文件字节 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 基线 | 1510.547 | 1412.599 | 1505.797 | 1505.797 | 243200 |
| `--lto` | 1400.000 | 1424.152 | 1335.877 | 1400.000 | 251904 |
| `--lto --pgo-use` | 1433.224 | 1368.266 | 1360.449 | 1368.266 | 252928 |

本次反馈版中位时间较基线减少约 9.1%，相对单独 LTO 减少约 2.3%。内联扩大了代码，反馈版可执行文件较基线增长 4.0%。训练与测量使用相同的确定性工作负载。样本仅有三轮且时间区间重叠，其他输入、机器和系统负载下应重新测量。

九次测量和训练版均通过 `checksum=811002414`、`query_sum=360492912330`、`final_sum=1542813138` 三项校验。训练版共分配 441 个计数器，对应 214 个基本块和 227 条边。反馈版有 4 个热点函数、73 个冷块，最终生成 5 个 Velo 函数。检查汇编清单，训练版出现的 `lock add` 计数指令在反馈版中为零。

## 复现步骤

在仓库根目录执行以下 PowerShell 命令。训练程序在单独的工作目录写入或替换画像。

```powershell
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
cargo build --release --locked -p velo-cli -p velo-rt
$cli = '.\target\release\velo.exe'
$flags = @('build', 'benchmarks/hld.vl', '-O3', '-C', 'target-cpu=native', '--emit-asm')
$dir = Join-Path $PWD 'target/stage16/measure'
& $cli @flags --lto --pgo-gen -o "$dir/train.exe"
Push-Location $dir
try {
    .\train.exe
} finally {
    Pop-Location
}
& $cli @flags --lto "--pgo-use=$dir/velo.profdata" -o "$dir/use.exe"
& $cli @flags -o "$dir/regular.exe"
& $cli @flags --lto -o "$dir/lto.exe"
$versions = 'regular', 'lto', 'use'
foreach ($round in 0..2) {
    foreach ($i in 0..2) {
        $name = $versions[($i + $round) % 3]
        $binary = Join-Path $dir "$name.exe"
        $result = & $binary
        foreach ($item in 'checksum=811002414', 'query_sum=360492912330', 'final_sum=1542813138') {
            if ($result -notcontains $item) { throw "Missing $item" }
        }
        "$round $name $($result -like 'hld_ns=*') $((Get-Item $binary).Length) bytes"
    }
}
```

## 功能对照

- [多文件工程](../examples/stage16/) 同时包含头文件、用户模块和 `std.math`。在 `-O2` 下，基线、LTO、LTO 加反馈版分别生成 6、4、3 个 Velo 函数，均输出 `505526` 和 `12`。LTO 去除了未启用分支的 `scores.unused_mode`，反馈进一步内联了 `scores.mix`。可运行 `cargo test -p velo-cli --test pgo` 复核汇编和计数。
- 新的 [46 行示例](../examples/hld_segtree_v2.vl) 用 [std.algo](../stdlib/ALGO.md) 接受外部输入。训练与反馈两版在[样例](../examples/hld_segtree_v2.in)上都输出 `11`、`41`、`31`、`4`、`28`。上述计时数据只适用于原有基准。
- 原始四项 `-O3` 基准单独复跑，斐波那契、排序、矩阵乘法、树链剖分的校验值依次为 `267914296`、`167009995200144485`、`-88328936`、`811002414`，均与[基准报告](REPORT.md)一致。
