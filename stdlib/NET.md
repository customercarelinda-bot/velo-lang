# 网络、任务与同步

[std.net](net.vl)、[std.async](async.vl) 和 [std.sync](sync.vl) 分别提供阻塞式网络操作、线程池任务和同步句柄。以下命令在仓库根目录运行，网络测试只使用 `127.0.0.1` 和系统分配的临时端口。

```sh
cargo run -p velo-cli -- run examples/stdlib_tests/net.vl
cargo run -p velo-cli -- run examples/stdlib_tests/async.vl
cargo run -p velo-cli -- run examples/stdlib_tests/sync.vl
```

## TCP 与 UDP

连接、绑定、收发及关闭操作返回 `Result[T, String]`。可以用 `?` 传播失败，也可以通过 `match` 处理 `Err(message)`。下表列出成功值。返回的字节数按 UTF-8 编码计算。

| 操作 | 成功值与约定 |
| --- | --- |
| `tcp_listen(host, port)` 或 `TcpListener.bind(host, port)` | 返回 `TcpListener`。端口为 0 时由系统分配，用 `listener.port()` 直接取得实际端口。 |
| `listener.accept()` | 等待连接并返回 `TcpStream`。 |
| `tcp_connect(host, port)` 或 `TcpStream.connect(host, port)` | 远端端口为 1 至 65535 的 `Int`。另有接受 `UInt` 端口的 `connect`。 |
| `stream.peer()`、`stream.close()` | 读取对端地址或关闭双向传输。最后一份句柄释放时回收系统资源。 |
| `stream.send(text)`、`stream.send_bytes(data)` | 写完全部数据并返回字节数。二进制参数是元素在 0 至 255 范围的 `Vec[Int]`。 |
| `stream.recv(limit)`、`stream.read_exact(count)` | 前者最多读取给定字节数，后者读取指定字节数，提前到达流尾会失败。两者均要求结果是有效的 UTF-8 文本。 |
| `stream.recv_bytes(limit)` | 最多读取给定字节数，返回 `Vec[Int]`。用于二进制数据或可能被分段的多字节字符。 |
| `udp_bind(host, port)` 或 `UdpSocket.bind(host, port)` | 返回 `UdpSocket`。用 `socket.address()` 直接取得含端口的本地地址。 |
| `socket.send_to(peer, text)`、`socket.recv_from()` | 向对端发送一个数据报，或接收含 `peer` 和 `data` 字段的 `Datagram`。 |

TCP 每次连接尝试、已连接的 TCP 流与 UDP 套接字的单次阻塞读写均使用 10 秒超时。域名解析与 `accept()` 不受该超时约束。TCP 单次读取上限为 16 MiB。

## HTTP

`http_get(url)` 和 `http_post(url, body)` 返回 `Result[String, String]`，其中成功值是响应正文。需要区分 HTTP 状态码时调用 `http_request(method, url, body)`，成功值 `HttpResponse` 包含 `status: Int` 和 `body: String`。例如，服务器发来的 404 也是有效的 HTTP 响应。

`http_serve_once(listener, handler)` 接收并处理一个请求，成功时返回处理器指定的状态码。处理器可以读取 `HttpRequest` 的 `method`、`path` 和 `body`。多次服务可在循环中调用。完整示例见[本地 HTTP 往返](../examples/stdlib_tests/net.vl)。

```velo
from std.net import HttpRequest, HttpResponse

fn handler(request: HttpRequest) -> HttpResponse:
    if request.path == "/hello":
        return HttpResponse(200, "hello")
    return HttpResponse(404, "missing")
```

当前实现面向明文 `http://`、HTTP/1.0 和 HTTP/1.1，每个连接处理一条请求。支持 Content-Length 和分块传输。头部上限为 64 KiB，UTF-8 正文上限为 16 MiB。未实现 TLS、自动重定向及解压。

## 并发任务

`std.async.spawn(job)` 接受一个无参数函数或闭包，立即返回 `Task[T]`。`std.async.join(task)` 等待完成并消费句柄，返回任务结果 `T`。丢弃任务句柄不会取消任务。程序入口返回时会等待本次启动的全部任务结束，然后释放线程池和 JIT 代码。`sleep_ms(ms)` 使当前线程休眠给定毫秒数。

请直接传入具名函数或 `lambda` 表达式，让编译器检查捕获的变量。捕获要求只读绑定。当前任务返回值、捕获、通道消息和互斥锁内容支持标量、字符串、套接字、同步句柄及各字段均满足要求的值结构体和枚举。可变集合、类实例及来源未知的闭包不能跨线程共享。

```velo
import std.async as jobs
from std.sync import mutex

fn main():
    let total = mutex(0)
    let task = jobs.spawn(lambda () => total.update(lambda (x: Int) => x + 1))
    total.update(lambda (x: Int) => x + 1)
    jobs.join(task)
    print(total.get())
```

## 同步句柄

- `channel[T](capacity)` 创建 FIFO 通道。容量为 0 时不设上限。容量为正时，`send(value)` 在队列已满时等待，有空间时写入并返回 `true`，通道关闭时返回 `false`。
- `recv()` 返回 `Option[T]`。空且未关闭时等待。生产者应调用 `close()`，关闭后仍可收完缓存的消息，随后返回 `none`。关闭操作可重复。
- `mutex(value)` 创建共享的 `Mutex[T]`。`get()` 读取值，`set(value)` 替换值，`swap(value)` 替换并返回旧值。`update(transform)` 在同一个临界区内读取、计算、写入并返回新值。回调不得再次获取同一把锁。
- 通道和锁按句柄共享。阻塞调用会占用一个工作线程，应避免任务之间互相等待。运行时的线程池、通道与互斥原语见 [scheduler.md](../crates/velo-rt/scheduler.md)。
