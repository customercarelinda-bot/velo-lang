# 输入输出与系统模块

下面的程序读取数量、指定个数的整数和一个单位，输出总和。输入 `3 50 -9 1 kg` 时，结果为 `42 kg`。这些调用在 JIT 和独立程序中使用同一套运行时原语。

```velo
from std.io import FastScanner, println

fn main():
    let scan = FastScanner.stdin()
    let count = scan.next_int()
    let numbers = scan.ints(count)
    var total = 0
    for n in numbers:
        total = total + n
    let unit = scan.next_string()
    println(f"{total} {unit}")
```

## std.io

固定列数的整数输入可以直接解包。输入 `2 3 4 9` 时，下例输出 `18`。

```velo
from std.io import FastScanner, FastWriter

fn main():
    sc = FastScanner.stdin()
    out = FastWriter.stdout()
    a, b, c, d = sc.next_i64(4)
    out.writeln_i64(a + b + c + d)
    out.flush()
```

预导入的 `print(value)` 和 `std.io.println(value)` 都接受实现 `Display` 的值，输出后换行。`std.io.write(value)` 不换行并立即刷出。大量短输出可使用 `BufferedWriter` 合并写入。

| 类型 | 创建 | 常用方法 |
| --- | --- | --- |
| `FastScanner` | `new()` 或 `stdin()`、`from_string(text)`、`open(path)?` | `next_i64()`、`next_i64(count)`、`next_int()`、`next_uint()`、`next_float()`、`next_string()`、`ints(count)`、`read_line()?` |
| `FastWriter` | `new()` 或 `stdout()`、`memory()`、`open(path)?` | `write(text)`、`write_i64(n)`、`writeln_i64(n)`、`flush()`、`contents()` |
| `BufferedReader` | `stdin()`、`from_string(text)`、`open(path)?` | `read_line()?`、`lines()?` |
| `BufferedWriter` | `stdout()`、`memory()`、`create(path)?` | `write(text)?`、`write_int(n)?`、`writeln(value)?`、`flush()?`、`contents()?` |

- `next_i64()` 与 `next_i64(1)`、`next_int()` 都返回一个 `Int`。`next_i64(n)` 的数量必须是 1 到 32768 的编译期整数。数量大于 1 时返回固定长度的元组，直接解包只加一次锁，首项按值返回，其余项写入调用方的栈槽。保存元组本身时会分配普通元组记录。
- 词元按 ASCII 空白分隔。数量运行时才知道时，`ints(n)` 一次原生调用读取恰好 n 个有符号整数并返回 `Vec[Int]`。已知格式的快速接口遇到输入耗尽、无效词元或整数溢出会终止程序。
- 标准流和文件的快速读写使用 128 KiB 块缓冲。初始化后，正常的整数解析、直接解包和整数写出都无需逐项堆分配。即使数字跨块，扫描器也直接累积数值。写入器按四位一组查表写入缓冲区，`writeln_i64` 追加 LF。字符串结果、内存写入器增长和错误信息可能分配内存。
- `FastWriter.open(path)?` 会创建或截断文件。交互输入前、与 `print` 混用前和程序结束前调用 `flush()`。快速写入失败会终止程序，需要自行处理错误时可选用 `BufferedWriter`。仅 `FastWriter.memory()` 支持 `contents()`。
- 对不确定的输入，`try_int()` 和 `try_string()` 返回 `Result[Option[T], String]`。成功读取为 `Ok(Some(value))`，耗尽为 `Ok(none)`，解析或读取错误为 `Err(message)`。错误词元已消耗，可继续读下一个。`try_ints(n)` 返回 `Result[Vec[Int], String]`，失败后不会回退已经读过的词元。
- 标准输入共用同一读缓冲区。词元读取会留下紧随的分隔符，接着使用 `std.io.read_line()` 或扫描器的同名方法可取本行剩余内容。行读取去掉 LF 或 CRLF，保留其他空白，空行返回 `Ok(Some(""))`。
- 文件写入器的 `create` 会创建或截断文件。显式 `flush()?` 可检查系统写入错误。只有内存写入器支持 `contents()?`，该方法返回当前文本快照。

## std.fmt

`format(ref value)` 复用插值的显示规则，借用实参须为已绑定的变量。`display(value)` 接受任意可显示表达式。`fixed(value, places)` 固定小数位数，`hex(n)` 返回小写十六进制，`pad_left(value, width)` 和 `pad_right(value, width)` 按 Unicode 标量个数用空格补齐。小数位数允许 0 到 1024，宽度允许 0 到 1048576，越界会终止程序。

`template(pattern, values)` 顺序替换字符串列表，`format_args(pattern, values)` 也接受同一类型的可显示值列表。每个 `{}` 消耗一个实参，`{{` 和 `}}` 表示字面花括号。括号不配对或实参数量不符时返回 `Err(message)`。例如 `format_args("{} + {} = {}", [19, 23, 42])` 返回 `Ok("19 + 23 = 42")`。

## std.fs 和 std.os

路径及文件文本接口使用 UTF-8 字符串。文件系统的读写、建删和遍历返回 `Result[T, String]`，可在 `try` 块或返回相应 `Result` 的函数中使用 `?`。示例见 [fs.vl](../examples/stdlib_tests/fs.vl)。

| 模块 | 接口 | 行为 |
| --- | --- | --- |
| `std.fs` | `join`、`parent`、`filename`、`extension` | 按宿主系统规则处理路径。 |
| `std.fs` | `exists`、`is_file`、`is_dir` | 返回布尔值。 |
| `std.fs` | `read_text`、`write_text`、`append_text`、`read_lines`、`write_lines` | 写入覆盖原内容，追加保留原内容。按行写入时每项后附加 LF。 |
| `std.fs` | `read_bytes`、`write_bytes` | 二进制文件用 `Vec[Int]` 表示。写入前先校验所有元素在 0 至 255 范围内。 |
| `std.fs` | `list_dir`、`walk` | 返回带基路径的有序列表。`walk` 递归遍历，跳过子符号链接的目标。 |
| `std.fs` | `create_dir_all`、`make_temp_dir`、`remove_file`、`remove_dir` | 临时目录由调用者清理。`remove_dir` 仅删除空目录。 |
| `std.os` | `getenv(name)`、`env_or(name, fallback)` | 未设置时返回 `none` 或默认值，空字符串保留。 |
| `std.os` | `cwd()?`、`temp_dir()`、`platform()`、`arch()`、`pid()`、`separator()`、`path_join(base, child)` | 读取当前环境和平台信息。 |

## std.cli

`args()` 按原顺序返回用户参数，省略可执行文件名。即时运行时用 `velo run app.vl -- --name Velo -n 3` 传递参数。独立程序直接接收 `--name Velo -n 3`。

`parse_args()` 解析程序参数，`parse(tokens)` 接受已有的 `Vec[String]`。返回的 `Arguments` 支持 `has("name")`、`get("name")`、`value_or("name", "default")` 和 `positionals`。键名不带前导短横线。支持 `--key=value`、`--key value` 和 `-k value`，重复赋值以最后一次为准。裸选项后若跟普通词元或负数，该词元会作为选项值。无值开关和位置参数之间可用 `--` 分隔，后续所有词元按原样保留。

## std.time

`timestamp()` 和 `timestamp_ns()` 返回 Unix 纪元以来的整秒和纳秒。系统时钟可能受校时影响。测量耗时可使用单调计数 `monotonic_ns()`，或保存 `let start = time.now()` 再调用 `start.elapsed_ns()`、`start.elapsed_ms()`。对应的模块函数也可直接接收 `start`。时间读数为 `UInt`。

`benchmark(iterations, run)` 对无参、返回 `Unit` 的函数或闭包执行指定次数并返回总纳秒数。`sleep_ms(duration)` 阻塞当前线程。纳秒是计量单位，实际分辨率取决于系统时钟。
