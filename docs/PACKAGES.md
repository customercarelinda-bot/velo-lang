# Velo 包管理

`velo pkg`、`velo run`、`velo check` 和 `velo build` 共用 `velo-pkg` 解析器。编辑器只读取已有的本地依赖和缓存。首次获取 Git 或注册表包后，语言服务就能使用同一份依赖图。

## 第一次发布与拉取

[示例工程](../examples/stage24/packages/)包含库 `plus-one` 和使用它的程序 `consumer`。在仓库根目录执行以下命令。

```sh
cd examples/stage24/packages
velo pkg pack plus-one
velo pkg publish plus-one --registry target/registry
velo pkg consumer
velo run consumer
velo pkg consumer --offline
```

第一个命令生成 `plus-one/target/package/plus-one-1.2.0.vlpkg` 和摘要输出。发布将相同字节写入本地注册表。消费项目会生成自己的 `velo.lock` 并在 `.velo/registry/` 中保留已校验的文件。程序输出 `42`。重复运行时可跳过发布，相同版本不能覆盖。库名中的连字符导入时转成下划线。

```vl
from plus_one import plus

fn main():
    print(plus(41))
```

## 清单与版本范围

```toml
[package]
name = "consumer"
version = "0.1.0"

[registry]
path = "../target/registry"

[dependencies]
plus-one = "^1.2"
```

库入口默认是 `src/lib.vl`。可在 `[lib]` 中用 `path = "api.vl"` 修改。无库入口时可使用 `package.entry` 或 `src/main.vl`。在 `[dependencies]` 下，每个包可单独选择来源。

| 声明 | 选择规则 |
| --- | --- |
| `a = "1.2.3"` 或 `a = "=1.2.3"` | 精确版本 |
| `a = "^1.2"` | 至少 1.2.0，低于 2.0.0 |
| `a = "~0.8"` | 至少 0.8.0，低于 0.9.0 |
| `a = ">=1.1, <1.6"` | 同时满足两个比较条件 |
| `a = { version = "^1", registry = "../mirror" }` | 对此依赖使用指定注册表 |
| `a = { path = "../a", version = "^1" }` | 本地工作副本，可省略版本检查 |
| `a = { git = "../a-repo", branch = "main" }` | 本地 Git 仓库，支持一次选择 `branch`、`tag` 或 `rev` 之一 |
| `a = { git = "https://example.org/a.git", tag = "v1.2.0" }` | 远程 Git 仓库，需有 Git 命令行工具。也支持 SSH |

未明确选择预发布版时，普通版本范围不匹配预发布版。依赖名映射至单一模块名，不能让同名模块指向不同入口。注册表候选按 SemVer 从高到低尝试。后续约束冲突时回溯，直至找到所有模块共享的兼容版本或给出冲突路径。图深限制为 128，最多尝试 4096 次。

## 常用命令

一般在项目目录执行，也可用 `--project DIR` 定位项目。`add`、`remove` 会保留其他清单项和注释。依赖图解析失败时不会写入更改。

```sh
velo pkg add 'plus-one@^1.2' --registry ../target/registry
velo pkg add plus-one --version 1.2.0
velo pkg add toolkit --path ../toolkit
velo pkg add math-lib --git ../math-repo --tag v1.0.0
velo pkg remove toolkit
velo pkg update
velo pkg --offline
velo pkg pack -o local.vlpkg
```

未指定版本的注册表 `add` 使用 `*`。解析时，依赖上的 `registry` 优先于 `--registry`、根项目的 `[registry]` 和 `VELO_REGISTRY`。可将 `[registry]` 的 `path` 换成 `url = "http://127.0.0.1:8080/v1"`。清单及 `pkg add` 写入的相对路径以项目目录为基准。发布目标与 `-o` 相对于当前工作目录。显式 `pkg publish --registry ...` 才会发布。

## 锁、缓存与校验

- 建议将 `velo.lock` 纳入版本控制，忽略 `.velo/` 与 `target/`。锁文件 v2 记录来源、模块、版本、Git 提交、依赖边和 SHA-256，自动兼容旧版 v1。按模块和依赖名排序，重复解析内容不变时保留文件时间戳。
- 根项目记录清单摘要。路径依赖按当前源码重新计算，适合联调。Git 缓存位于 `.velo/git/`，注册表缓存按包摘要索引。注册表包在解包前和缓存复用时都要通过 SHA-256 校验。发现摘要不一致时先核查来源与已提交的锁文件。
- 正常构建优先复用兼容锁项。`velo pkg update` 或 `velo pkg --update` 重新选择兼容版本和 Git 引用，显式固定的 Git 提交仍不变。`--offline` 要求相关依赖已缓存，不启动 Git 或发起 HTTP 请求。
- `.vlpkg` 是按路径排序的 UTF-8 JSON，含 `format` 和 `files`。只收集根清单与 Velo 源码、头文件，跳过隐藏项、`target/` 和嵌套项目。解包拒绝绝对路径、父目录、设备名、路径冲突和链接。每包至多 4096 个文件、16 MiB，单包版本索引上限 1 MiB。
- 发布的库使用完整三段版本号。发布前将本地路径、Git 或私有镜像依赖改成版本约束，将所需包一并发布到相同注册表。下载的包不能自行切换注册表或指定用户机器上的路径依赖。

## 本地目录与 HTTP 协议

两者共享同一目录布局。用 HTTP 静态服务暴露已经发布的目录即可供读取。发布服务另需允许 PUT 和写入相应的目录。

| 相对路径 | 内容 |
| --- | --- |
| `index/plus-one.json` | 键为 SemVer 版本，值为对应包的小写十六进制 SHA-256 的 JSON 对象 |
| `packages/plus-one/1.2.0.vlpkg` | 确定性源码包字节 |

```sh
velo pkg publish --registry http://127.0.0.1:8080/v1
```

客户端用 GET 读取索引与包，缺失对象返回 HTTP 404。先 PUT 新包，再 PUT 更新后的索引。新对象使用 `If-None-Match: *`，更新已有索引优先使用响应中的 ETag 作为 `If-Match` 条件。支持并发发布的服务器应实现 ETag 与条件写入。写入冲突时客户端报错，重新读取后再试。

HTTP 适合受信任的本地网络。客户端仅支持普通 HTTP 和目录，未提供 TLS、登录、重定向或包签名。摘要能检测锁定后内容的变化，首次下载仍依赖可信的索引。请先检查第三方源码再运行。
