# Velo 头文件示例

这个项目使用多个源文件计算点 `(3, 4)` 到原点的距离平方。请使用当前仓库编译出的 `velo`，在本目录执行以下命令。

```sh
velo run --pch-stats
velo run --pch-stats -D simd
velo check --no-pch
velo test
velo build -O3 --emit-asm -D simd
```

| 文件 | 内容 |
| --- | --- |
| [velo.toml](velo.toml) | 从项目根目录查找 `include/` |
| [include/geometry.vlh](include/geometry.vlh) | 类型与函数原型、编译期泛型函数、内联提示、宏和两组互斥条件 |
| [src/geometry.vl](src/geometry.vl) | 定义 `Point` 和 `norm_squared`，再次包含自身接口 |
| [src/main.vl](src/main.vl) | 用两种写法包含同一头文件，调用表达式宏与块宏，并提供一项测试 |

无缓存时第一次执行输出如下。块宏里也有一个 `result`，外层的值仍为 `7`。

```text
25
7
28
scalar
```

第二次运行应在标准错误看到一次 `PCH hit`，标准输出最后一行变为 `simd`。此开关在示例中只用于选择字符串。已有缓存时第一次也可能命中。缓存位于 `include/geometry.vlh.pch`，重新编辑头文件会使旧快照失效。生成的本机程序位于 `target/header_demo`，Windows 使用 `.exe` 后缀。

也可以从仓库根目录直接运行当前源码版本。

```sh
cargo run -p velo-cli -- run examples/header_demo --pch-stats
cargo run -p velo-cli -- run examples/header_demo/src/main.vl -I examples/header_demo/include -D simd --pch-stats
```
