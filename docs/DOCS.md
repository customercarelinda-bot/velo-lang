# Velo 离线 API 文档

[5.0 LTS 标准库 API](../website/public/docs/index.html) 可直接在本地浏览器打开。使用 `Ctrl+K` 搜索，例如输入 `std.img.Image.split_grid` 再按回车。复制给他人时保留整个 `website/public/docs/` 目录。

在仓库根运行 `./tools/verify_all_docs.ps1` 可检查[语言规范](SPEC_V5_LTS.md)、[入门与工具教程](LEARN_VELO_V5.md)、[游戏开发手册](GAME_DEV_MASTERCLASS_V5.md)和标准库注释里的全部 Velo 示例。它会实际执行代码，并检查教程标注的输出。只在可信的源码树中运行。详见[复验步骤](VERIFICATION_V5_LTS.md)。

在含 `velo.toml` 的项目目录运行 `velo doc --open`，浏览器将打开 `target/doc/index.html`。生成文档只读取声明与注释。要验证示例代码，请在可信项目中另行运行 `velo test --doc`。

## 选择文档范围

| 命令 | 生成内容 |
| --- | --- |
| `velo doc` | 当前目录的公开 API、头文件与内置标准库 |
| `velo doc . --no-std` | 当前项目的接口，省略自动附加的标准库 |
| `velo doc include/geometry.vlh --no-std` | 单个头文件的类型原型、签名、宏与注释 |
| `velo doc std -o target/reference` | 编译器内置的标准库，可在发行环境离线使用。若有名为 `std` 的本地目录，优先读取它 |
| `velo doc stdlib -o target/site` | 在 Velo 源码仓库中直接读取磁盘上的标准库 |
| `velo doc examples/header_demo --open` | 在源码仓库中查看包含头文件的示例项目 |

路径可以是 `.vl`、`.vlh`、`velo.toml` 或目录。在 Velo 编译器仓库根目录执行 `velo doc` 会读取 `stdlib/`。目录扫描跳过隐藏目录、构建产物、`node_modules`、符号链接和拥有独立清单的嵌套项目。生成器复用 `velo-db` 的解析与头文件接口查询。项目中的语法错误会阻止生成并指向具体文件和源码行。需要检查类型时使用 `velo check`。

## 编写可验证的注释

用连续的 `###` 行描述下一个声明。注释放在装饰器之前。要在注释段内留空行，可写一行单独的 `###`。下例包含短语句、显式导入和一个会自动检查的测试。

````velo
### 计算两个整数的最大公约数。
### ```velo @test
### from std.math import gcd
### from std.test import assert_eq
### assert_eq(gcd(48, 18), 6)
### ```
pub fn common_divisor(a: Int, b: Int) -> Int:
    return std.math.gcd(a, b)
````

每个测试代码块都是独立的 Velo 程序。短语句会自动放进 `fn main()`，导入与 `include` 保留在模块级。也可以直接提供带 `fn main()` 的完整程序。若示例使用项目库，请像项目中的其他文件一样显式导入公开 API。

另两种写法也会触发测试。可以在代码围栏上一行写 `### @test`，也可以在围栏内定义一个或多个无参 `@test` 函数。后一种形式自动生成入口并按声明顺序调用它们，计为一个测试代码块。请将自定义 `main` 和 `@test` 函数放在不同代码块。普通围栏仅展示。

````velo
### ```velo
### from std.test import assert_eq
###
### @test
### fn arithmetic():
###     assert_eq(6 * 7, 42)
### ```
pub const ANSWER: Int = 42
````

```sh
velo test --doc
velo test --doc stdlib
velo test --doc std --exact "std.math.gcd#1"
```

测试仅运行所选源码中的显式测试示例。生成站点时自动附加的标准库不会跟随项目测试运行。示例失败时命令返回非零状态，测试标识使用模块名、所属条目和序号。

## 阅读与分发

模块页列出公开类型、字段、枚举变体、Trait 要求、实现和方法。`.vlh` 头文件的声明即使省略 `pub` 也能查看。点击类型或 Trait 下的实现链接可查看对应方法。侧栏可折叠项目与标准库，页面右侧可跳到当前模块的具体条目。

按 **Ctrl+K** 或 **⌘K** 检索模块、符号、签名、注释、源码文件名与示例。多个词用空格分隔。用方向键选择结果，按回车跳转，按 Esc 收起。右上角可切换深浅主题。

请把整个输出目录一起复制。每个模块都有独立 HTML 文件，CSS、脚本和图标都在本地。`search_index.json` 是可供外部工具使用的 JSON 数组，每项包含 `module`、`kind`、`name`、`signature`、`docs`、`file`、`line` 和 `url`。同目录的 `search_index.js` 包含同一份索引，直接双击打开网页时也能搜索，无需启动 HTTP 服务。
