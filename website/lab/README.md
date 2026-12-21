# 官网在线演练

页面把同一份 Velo 源文件交给对比器和演练场。访客可编辑标准输入，代码是随站点发布的三个预设。网页不会把输入传给服务器，也没有在线编译任意代码的接口。

## 从仓库根目录验证

先确保 `target/release/velo` 和同版本运行库已构建。Windows 下脚本会自动使用 `velo.exe`。另一个编译器的位置可以通过 `VELO` 指定。

```sh
node website/lab/verify.mjs
node website/lab/verify.mjs --compare
node website/lab/verify.mjs --write
```

- 默认执行全部原生 `velo run` 示例。随后按 `--target wasm32-browser -O3 --lto` 构建模块，在 Node 的 WebAssembly 引擎中用与网页相同的内存读写逻辑测试，最后检查和随站点发布的字节码是否完全一致。
- `--compare` 额外运行 [C++17 与 Python 3 的对照源码](../../benchmarks/suite/web/)，需把 g++ 和 Python 放入 PATH，或设置 `CXX`、`PYTHON` 以及所需运行库的路径。这两种语言仅用于可选对照。
- 修改示例后使用 `--write` 构建，只有全部断言通过才更新三个模块。可与 `--compare` 同时使用。
- 站点正常构建直接读取已验证的 `.wasm`，不要求 Netlify 安装 Velo。Vite 会单独打包 Worker 和带内容指纹的模块，发布时请保留整个 `dist`。

## 范围与边界

输入按十进制整数解析，单个数绝对值不超过十亿，字符串上限为 2048 个字符。A+B 接受一行两个数。快排先用哈希去重，最多接受 128 个整数，第二行输出重复项总数。矩阵输入按行展开为每行四个整数，两行对应左右矩阵。

每次点击都在独立 Worker 中启动一个新实例。模块没有宿主导入。输入规模和算法固定，额外检查模块大小、输出字节数与执行后的内存高水位。页面只允许同时运行一个实例，加载超过 12 秒或执行超过 2 秒会终止 Worker。首次下载慢时可以重试。
