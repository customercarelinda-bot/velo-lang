# HTTP、持久化、数值计算与游戏 AI

以下模块用于本机 JIT 和 AOT。每节都链接到可独立运行的验证程序。在仓库根目录用 `velo test examples/stdlib_tests/http.vl` 运行网络用例，替换文件名即可测试其他模块。

## std.http · 排行榜和下载

[回环测试](../examples/stdlib_tests/http.vl) 在系统分配的端口启动服务，发送请求，核对排名、中文 JSON、下载内容和 WebSocket 消息。无需外部网站。

- `http.get` 和 `http.post` 返回带有 `status` 的响应。POST 的命名参数 `json` 接受实现了 `ToJson` 的值。用 `text()` 读正文，`json()` 读已知格式的 JSON。对外部数据优先用 `try_get`、`try_post` 和 `try_json` 处理失败。404 等状态仍可读到响应。
- 文本响应上限为 16 MiB。下载大文件用 `http.download`，回调依次收到已写入字节数和总字节数，未知总长度为 -1。成功写完才替换目标文件。客户端请求有 30 秒总超时。
- `HttpServer.new()` 创建路由表。`get`、`post` 的处理函数接收 `Request` 并返回 `Json`，可用 `std.http.json` 转换返回值。路径按原样匹配，忽略查询串。默认监听地址是本机回环地址。
- `listen` 在当前线程逐个处理请求。需要自控生命周期时，先 `bind(0)`，再通过监听器的 `port()` 取得端口，用 `serve_once` 处理一次请求。WebSocket 路由用 `websocket` 注册，连接上可用 `send`、`recv` 和 `close` 收发文本及关闭连接。长连接会占用当前处理线程。
- 客户端支持 HTTPS 与 WSS，使用 rustls 和 RustCrypto。内置服务端提供 HTTP 和 WS，外网部署时可由前置代理负责 TLS。

## std.db · 键值表和事务

[事务示例](../examples/stdlib_tests/db.vl) 在临时目录打开 redb 数据库，跨表更新玩家与设置，回滚修改，关闭后重开核对数据。

`LocalDb.open` 打开或创建数据库。路径可能无效时用 `try_open`。表在首次写入时创建。单次 `put`、`put_json` 或 `delete` 自动提交。多个修改要同时生效时先 `begin`，再显式 `commit` 或 `rollback`。关闭连接会撤销未提交的修改。

`get` 可区分不存在的键与读错误。`query(table, field, op, value)` 扫描 JSON 行，按键顺序返回匹配的键。字段可用顶层名称或以 `/` 开头的 JSON Pointer。比较操作支持 `==`、`!=`、`<`、`<=`、`>`、`>=`，数值按大小比较。

## std.save · 存档与恢复

[恢复示例](../examples/stdlib_tests/save.vl) 使用包含中文字符串和枚举的结构体，模拟写入中断、主档损坏和备份损坏。

- `SaveFile.save` 在同目录写入并同步临时文件，再替换主档，保留一份校验通过的上一版。编码后上限 1 MiB。支持标量、字符串、数据结构体和枚举。
- 读档会检查 SHA-256，主档损坏时尝试 `.bak`。`load_or` 读取失败会返回传入的默认状态。需要错误信息时用 `load[T]`，文件缺失和校验失败可能得到相同错误。`rollback` 用验证过的备份恢复主档。
- `key` 只提供轻量混淆。校验和用于发现损坏。敏感数据应另行保管。
- 用 `SaveFile.path` 查看实际文件名。可显式指定 `directory` 或设置绝对路径 `VELO_SAVE_DIR`。默认按顺序查找 `LOCALAPPDATA`、`APPDATA`、`XDG_DATA_HOME` 或用户文档目录，追加 `Velo/<可执行文件名>/saves`。多个项目共享同一个 JIT 启动器时，建议分别指定目录。

## std.num · 连续数组和矩阵

[数值示例](../examples/stdlib_tests/num.vl) 检查两种浮点存储精度、广播、负索引、矩阵乘法和归约。

`array`、`zeros`、`ones`、`arange`、`linspace` 默认以 f64 连续存储。选用 `array32`、`zeros32`、`ones32`、`arange32`、`linspace32` 或 `astype32()` 得到 f32 存储。仅改变变量类型标注不会重编码缓冲区。用 `dtype()` 检查实际精度。

数组按行优先排列。`reshape` 可指定一个 -1 让系统推算维度。`at` 按坐标访问，方括号按扁平下标访问。逐元素四则运算从末维对齐，相应维度必须相同或有一方为 1。`*` 逐元素相乘，`@` 与 `matmul` 执行矩阵乘法。`@` 和 `*` 同优先级，从左到右结合。

`sum`、`mean`、`min`、`max` 归约整个数组。`argmax` 返回首次出现最大值的扁平下标。求和内核使用 `@noarc` 和 `std.simd`，按精度选用 `f64x4` 或 `f32x8`。

## std.ai · 敌人决策和地形

[游戏 AI 测试](../examples/stdlib_tests/ai.vl) 提供五个独立用例。

- `FSM.on` 声明状态转移，`send` 投递事件，`state` 查看状态。
- `BehaviorTree.tick` 每次从根节点开始。`Condition` 和 `Action` 接受返回布尔值的回调。`Sequence` 遇失败即停止，`Selector` 遇成功即停止。
- `QLearningAgent` 以离散状态和动作编号训练。用 `choose_action` 探索、`train` 更新 Q 值、`best_action` 选出当前最优动作。策略可通过 `save` 和 `load` 持久化。
- `SeededRng`、`PerlinNoise` 和 `SimplexNoise` 接受种子。噪声可在二维与三维坐标上取样。`WfcGenerator` 在四邻域网格中使用 `forbid` 排除相邻组合，`pin` 固定格子，`generate` 遇到矛盾时返回错误。

在仓库根目录运行 `velo run examples/ai_terrain.vl`。[地形程序](../examples/ai_terrain.vl) 叠加两种噪声，按高度和坡度着色，用 `std.img` 在当前目录写出 `terrain.png`。下图来自种子 2026。

![种子 2026 的群岛、浅海与山脊](../docs/assets/ai-terrain.png)
