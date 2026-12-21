# 文本、正则、JSON 和字节编码

四个模块的公开接口在 `.vl` 文件里，可直接查看参数和返回类型。底层实现位于 [velo-rt](../crates/velo-rt/src/stdlib/data.rs)。在仓库根目录执行 `cargo run -p velo-cli -- run examples/stdlib_tests/json.vl` 可运行 JSON 示例，替换末尾文件名可验证其他模块。

## [std.str](str.vl)

导入 `std.str` 后可使用模块函数和 `String` 方法。字符串方法返回新值，不修改输入。

```velo
import std.str as strings

fn main():
    let fields = " 你好,Velo ".trim().split(",")
    print(strings.join(fields, " | "))
    print("、".join(fields))
```

| 操作 | 约定 |
| --- | --- |
| `split`、`split_whitespace`、`lines` | 按字面分隔符、连续 Unicode 空白或行边界分割。字面分割保留空字段。`lines` 支持 LF 和 CRLF。 |
| `find`、`rfind`、`count`、`contains` | 前两者返回相对字符串开头的 UTF-8 **字节偏移**，与切片边界一致，找不到时返回 -1。`count` 统计非重叠匹配。 |
| `trim`、`trim_start`、`trim_end` | 去除两端、左侧或右侧 Unicode 空白。 |
| `starts_with`、`ends_with`、`strip_prefix`、`strip_suffix` | 检查前后缀或去除一次指定的前后缀。 |
| `lower`、`upper`、`replace` | 使用 Unicode 大小写映射或替换全部字面匹配。 |
| `byte_len`、`char_len`、`bytes`、`chars` | 按 UTF-8 字节或 Unicode 标量值统计长度或返回向量。`from_utf8` 检查每个整数的范围和整段 UTF-8 编码，返回 `Result[String, String]`。 |

[字符串验证脚本](../examples/stdlib_tests/str.vl) 涵盖中文、表情、空字段和无效字节。

## [std.regex](regex.vl)

`compile(pattern)` 返回 `Result[Regex, String]`。模式由 Rust `regex` 引擎编译，支持 Unicode 字符类、命名捕获和内联标志。多次匹配同一模式时建议保留编译结果。

```velo
import std.regex

fn main():
    try:
        let names = regex.compile(r"([a-z]+)=(\d+)")?
        print(names.replace("x=10 y=20", "$2:$1"))
    catch detail:
        print(detail)
```

- 已编译模式的方法包括 `is_match`、`find`、`find_all`、`group`、`split` 和 `replace`。`find` 和 `group` 没有匹配时返回 `none`，第 0 组代表整个匹配。替换模板可以使用 `$1`、`$name` 和 `$$`。
- 模块级 `is_match`、`find`、`find_all`、`split` 和 `replace` 接受模式字符串作为首参，结果外层包有 `Result`，便于区分非法模式和未匹配。`escape` 将普通文本转为匹配该字面量的模式。
- [正则验证脚本](../examples/stdlib_tests/regex.vl) 包含编译失败、分组和替换示例。

## [std.json](json.vl)

`loads` 和 `parse` 返回 `Result[Json, String]`。解析错误保留行列信息。`get(key)` 与 `at(index)` 返回独立快照，缺键、越界或容器类型不匹配时返回 `none`。JSON 中显式写出的 `null` 可用 `is_null()` 区分。以下函数把缺失、越界、类型不符统一映射到 `none`。

```velo
from std.json import Json

fn score(doc: Json) -> Option[Int]:
    return doc.get("scores")?.at(1)?.as_int()
```

- `as_int`、`as_uint`、`as_float`、`as_bool`、`as_string` 返回对应的 `Option`。`kind()` 返回 `null`、`bool`、`number`、`string`、`array` 或 `object`。`len()` 统计对象成员、数组元素或字符串字节数，其他值为 0。`keys()` 返回对象键向量。
- `dumps(value)` 直接支持基本标量、`Json`、`Vec[T]`、`Map[String, T]` 和 `Option[T]`。元素类型须实现 `ToJson`，可以嵌套。非有限浮点值及 `none` 编码为 `null`。自定义记录可实现 `ToJson`，[JSON 验证脚本](../examples/stdlib_tests/json.vl) 中有完整示例。
- 用 `var doc = json.object()` 或 `var doc = json.array()` 构造文档。`doc.put(key, value)` 和 `doc.push(value)` 写入值的快照，在目标容器类型不匹配时返回 `false`。`stringify` 紧凑输出，`pretty` 缩进输出。手工构造时最多嵌套 127 层容器，超过限制会触发运行时错误。

## [std.crypto](crypto.vl)

| 输入 | 接口 | 结果 |
| --- | --- | --- |
| `String` | `sha256`、`base64_encode` | 对 UTF-8 字节求 SHA-256 小写十六进制摘要，或按带填充的标准 Base64 编码，返回 `String`。 |
| `Vec[Int]` | `sha256_bytes`、`base64_encode_bytes` | 每个元素须在 0 至 255 内，返回 `Result[String, String]`。 |
| Base64 文本 | `base64_decode_bytes`、`base64_decode` | 前者返回 `Result[Vec[Int], String]`，后者还检查 UTF-8，返回 `Result[String, String]`。 |

[编码验证脚本](../examples/stdlib_tests/crypto.vl) 包含 SHA-256 已知向量、Unicode 往返和二进制解码。
