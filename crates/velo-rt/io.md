# I/O 与时钟

## Rust 接口

`VeloScanner<R: Read>` 与 `VeloWriter<W: Write>` 默认使用 64 KiB 缓冲区，可用 `with_capacity(size, stream)` 指定容量。标准流入口为 `VeloScanner::stdin()` 和 `VeloWriter::stdout()`。整数扫描逐块累积符号、数值与溢出状态，跨块时也不拼接词元。整数输出在栈上每次编码两位十进制数。

```rust
use velo_rt::{VeloScanner, VeloWriter};

fn main() -> Result<(), velo_rt::RtError> {
    let mut input = VeloScanner::new("41 1".as_bytes());
    let mut out = VeloWriter::stdout();
    let mut sum = 0;
    while let Some(n) = input.read_i64()? {
        sum += n;
    }
    out.write_i64(sum)?;
    out.write_bytes(b"\n")?;
    out.flush()?;
    Ok(())
}
```

- `read_i64`、`read_u64`、`read_f64`、`read_token` 返回 `Result<Option<T>, RtError>`。跳过前导 ASCII 空白，保留词元后的分隔符。整数按十进制读取并检查范围，浮点数使用 Rust 的 `f64` 文本格式。遇到格式错误时消耗该词元，调用方可继续读取。
- `read_line` 从当前位置开始，去掉末尾的 LF 或 CRLF，保留单独的 CR。空行是 `Some("")`，输入耗尽是 `None`。紧接数字的换行会让下一次 `read_line` 读到空行。
- `VeloWriter` 实现 `std::io::Write`，另提供 `write_i64`、`write_u64`、`write_f64` 和 `write_bytes`。这些方法不会自动添加换行。交互提示、切换输出通道和释放句柄之前应调用 `flush` 并检查结果。`into_inner` 会先刷新，再交回底层流。

## 原生调用约定

[std.io](../../stdlib/IO.md) 的批量整数读取降级为 `velo_scanner_pack(input, rest, count)`。调用方提供 `count - 1` 个已对齐、可独占写入的 64 位栈槽，`count` 在 2 至 32768 之间。一次加锁后按输入顺序读取，首项通过返回值传递，其余项依次写入 `rest`。普通单整数仍调用 `velo_std_scanner_int`。

以下签名使用目标平台 C ABI。`S`、`W`、`T`、`B` 分别表示 `ScannerHandle`、`WriterHandle`、`VeloStr`、`VeloBytes` 的不透明句柄指针。`P` 表示 `*const u8`，`N` 表示 `usize` 字节数。`P, N` 必须是调用期间有效的只读字节范围，长度为零允许空指针。路径采用 UTF-8，不要求以 NUL 结尾。

- 返回的非空句柄和成功写入输出槽的字符串句柄各带一份所有权，用 `velo_arc_release` 释放。传入的句柄只在调用期间借用。输入、输出流每次调用都要求独占访问。标准输入有预读，同一份标准输入应复用一个扫描器。
- 状态码 `0` 表示成功，扫描器的 `1` 表示输入耗尽，负值是运行时错误码。读取操作的输出槽必须对齐、可写且与句柄不重叠，可为未初始化内存。仅在成功时覆盖输出槽。返回句柄的函数失败时返回空指针。
- `velo_write` 是既有 Cranelift 调用入口，直接写入并刷新标准输出。调用失败会记录线程局部错误。大批量输出使用下表中的缓冲写入函数。

| 原生签名 | 用途 |
| --- | --- |
| `velo_write(P, N) -> void` | 直接输出字节 |
| `velo_scanner_stdin() -> S` | 读取标准输入 |
| `velo_scanner_file(P, N) -> S` | 流式读取文件 |
| `velo_scanner_i64(S, *mut i64) -> i32` | 有符号整数 |
| `velo_scanner_u64(S, *mut u64) -> i32` | 无符号整数 |
| `velo_scanner_f64(S, *mut f64) -> i32` | 浮点数 |
| `velo_scanner_token(S, *mut T) -> i32` | UTF-8 词元 |
| `velo_scanner_line(S, *mut T) -> i32` | UTF-8 行 |
| `velo_writer_stdout() -> W` | 缓冲标准输出 |
| `velo_writer_file(P, N) -> W` | 创建或清空文件并打开输出流 |
| `velo_writer_bytes(W, P, N) -> i32` | 写入字节 |
| `velo_writer_i64(W, i64) -> i32` | 写入有符号整数 |
| `velo_writer_u64(W, u64) -> i32` | 写入无符号整数 |
| `velo_writer_f64(W, f64) -> i32` | 写入浮点数 |
| `velo_writer_flush(W) -> i32` | 刷出数据并报告底层错误 |
| `velo_file_read(P, N) -> B` | 从路径读取完整二进制文件 |
| `velo_file_write(P, N, P, N) -> i32` | 以第二组字节创建或覆盖第一组路径指定的文件 |
| `velo_file_read_text(P, N) -> T` | 读取文件并检查 UTF-8 |
| `velo_file_write_text(P, N, T) -> i32` | 以字符串内容创建或覆盖文件 |
| `velo_bytes_data(B) -> P` | 借用只读内容，失败时返回空指针 |
| `velo_bytes_len(B) -> N` | 二进制内容长度，失败时返回 `usize::MAX` |

`velo_bytes_data` 返回的地址只在持有 `B` 时有效，无需单独释放。空文件的数据地址不可解引用。文件输出的刷新将缓冲数据交给操作系统，未请求磁盘持久化。

## 时钟

| 原生签名 | 计时基准 |
| --- | --- |
| `velo_clock_unix_ns() -> u64` | 从 Unix 纪元起的系统时间，校时可能使读数倒退 |
| `velo_timer_now_ns() -> u64` | 从当前运行时首次取样起的单调时钟，线程间共享 |
| `velo_timer_elapsed_ms(u64) -> u64` | 参数来自单调时钟，返回向下取整的整毫秒数 |

三者均以 `u64::MAX` 表示失败。纳秒是返回单位，实际分辨率取决于操作系统。测量耗时时应始终使用同一运行时实例的单调时钟。

## 可复现吞吐测试

```sh
cargo test --release -p velo-rt io::tests::buffer_throughput -- --nocapture
```

发布构建按行写入从 0 到 999999 的整数到内存流，再扫描并核对总和。输出分别报告编码和解析的 MiB/s，排除了终端、管道和磁盘速度的影响。调试构建只使用 4096 个整数验证正确性，不设置与机器速度相关的测试门槛。
