# 在同一个 Velo 文件中运行 CPU 和 GPU 代码

原生 JIT 和 AOT 都能调度计算内核。编译器在检查阶段生成和验证着色器，机器上没有显卡也能使用 `velo check` 和着色器导出。实际调度需要能打开支持计算的硬件或软件适配器。

## 从向量加法开始

将下列程序保存为 `add.vl`。完整的断言版本在 [stdlib_tests/gpu.vl](../examples/stdlib_tests/gpu.vl)。

```velo
from std.gpu import GpuDevice, GpuBuffer, available

@kernel
fn add(a: Buffer[i32], b: Buffer[i32], mut result: Buffer[i32]):
    let i = gpu.global_id().x
    if i < result.len():
        result[i] = a[i] + b[i]

fn main():
    if not available():
        print("No compute adapter")
        return
    let device = GpuDevice.default()
    print(device.name())
    let a = GpuBuffer.from_slice([1, -2, 3])
    let b = GpuBuffer.from_slice([4, 5, 6])
    let c = GpuBuffer.from_slice([0] * 3)
    add.dispatch(1, a, b, c)
    let values = c.to_vec()
    print(values[1])
```

```sh
velo check add.vl --sema
velo run add.vl
velo build add.vl -O3 --emit-wgsl --emit-spirv -o target/add
```

有可用适配器时程序打印设备名称和 `3`。默认每组 64 个线程。上例只调度一组，因此内核用 `i < result.len()` 保护尾部。一般长度为 `n` 时用 `(n + 63) / 64` 个工作组。各输入至少要覆盖读取范围，不同线程应写不同的输出元素。

## 宿主 API

| 接口 | 语义 |
| --- | --- |
| `available() -> Bool` | 首次调用尝试打开设备。进程内复用选择结果。 |
| `GpuDevice.default() -> GpuDevice` | 取得共享设备。无可用适配器时报告运行时错误。 |
| `device.name() -> String` | 返回名称、后端和设备类别。 |
| `device.sync()` | 等待当前提交完成。只需读回数据时可以直接调用 `to_vec()`。 |
| `GpuBuffer.from_slice(values: Vec[T]) -> GpuBuffer[T]` | 将宿主向量复制到独立的存储缓冲区。后续宿主更改不会自动上传。 |
| `buffer.len() -> Int` | 元素数量。 |
| `kernel.dispatch(grid, buffers...)` | 按声明顺序绑定并提交。可以连续调度多个内核再回读。 |
| `buffer.to_vec() -> Vec[T]` | 等待前序工作完成，复制回新的宿主向量。 |

`grid` 表示工作组个数，接受整数、一到三个整数的元组或列表。省略的维度补 1。任意一维为零时跳过调度。负数、超出设备限制的数量、将空缓冲区用于非空调度、重复绑定同一个可写缓冲区都会报错。两个只读绑定可以共享一个缓冲区。

| 宿主向量 | 设备缓冲区 | 上传转换 |
| --- | --- | --- |
| `Vec[Float]` | `Buffer[f32]` | 从 f64 舍入，拒绝有限值溢出为无穷大 |
| `Vec[Int]` | `Buffer[i32]` | 检查有符号 32 位范围 |
| `Vec[UInt]` | `Buffer[u32]` | 检查无符号 32 位范围 |

宿主可从 `std.gpu` 导入 `Buffer` 作为 `GpuBuffer` 的别名。可以写 `GpuBuffer[u32].from_slice([0, 0])` 来消除整数推导歧义。32 位元素名仅在 GPU 边界和内核中有效。当前跨设备存储按标量排列，向量用于内核局部计算和工作组数组。

## 内核与同步

- `@kernel` 等价于 `@kernel(workgroup = [64, 1, 1])`。工作组各维必须为正，第三维最多 64，乘积最多 256。每个内核最多 8 个存储缓冲区。
- 参数可以写成 `Buffer[T]`、`GpuBuffer[T]` 或使用 `gpu.`、`std.gpu.` 前缀。未标注时由写入推断访问方式。`ref` 强制只读，`mut` 声明可写。宿主调用必须使用 `.dispatch`。
- 使用 `let`、`var`、`if/elif/else`、区间 `for`、`while`、`loop`、`break`、`continue` 和无值 `return`。支持标量转换、`vec2/3/4` 构造、分量选择和重排。例如 `vec3[f32](1.0, 2.0, 3.0).yx` 得到前两个分量的逆序。设备代码不能调用宿主函数、分配堆对象、使用 ARC、递归或进行系统 I/O。
- `gpu.global_id()`、`gpu.local_id()`、`gpu.workgroup_id()`、`gpu.num_workgroups()` 返回 `vec3[u32]`，可通过 `.x`、`.y`、`.z` 或传入常量轴号 0、1、2 选取分量。`gpu.local_index()` 返回组内线性序号。
- `let tile = gpu.shared[f32](256)` 声明每个工作组独享的定长数组。每组共享存储合计最多 16 KiB。在读取其他线程写入的共享内存前调用 `gpu.barrier()`，复用同一块存储前也应同步。屏障只协调同一工作组，跨组数据依赖应拆成多次调度。
- 组内所有线程须以相同的顺序经过屏障。检查器保守看待缓冲区读取、局部线程号和全局线程号。对于矩阵边缘，应条件写入零值并让所有线程抵达屏障，避免部分线程提前返回。检查器无法证明任意下标表达式没有写冲突。

## 设备选择与无显卡验证

运行时依次优先考虑独立显卡、集成显卡、虚拟设备和其他可用适配器，最后可选择软件设备。Windows 启用 Vulkan 和 DX12，Linux 使用 Vulkan，macOS 使用 Metal。需要平台提供对应的驱动。软件适配器也需要本机提供。

在启动进程前设置环境变量。PowerShell 下可用 `$env:VELO_GPU_BACKEND = 'dx12'`，恢复默认时用 `Remove-Item Env:VELO_GPU_BACKEND`。

| 变量 | 可选值 |
| --- | --- |
| `VELO_GPU_BACKEND` | `auto`、`vulkan`、`dx12`、`metal`、`none`。最后一个用于模拟无设备。 |
| `VELO_GPU_ADAPTER` | 名称子串，忽略大小写。用 `software` 限定为 CPU 适配器。 |

### 离线编译与产物

```sh
velo check examples/gpu_matmul.vl --ir
velo build examples/gpu_matmul.vl -O3 --emit-wgsl --emit-spirv -o target/compute
```

第二条命令产生原生程序和两组独立着色器，文件名分别为 `compute.matmul.wgsl`、`compute.matmul.spv`、`compute.vector_add.wgsl`、`compute.vector_add.spv`。单内核文件省略内核名。只含内核且没有宿主入口或导出函数时，请求着色器输出会跳过原生链接。原生调度目前不适用于 Wasm 目标。

`velo-sema` 产生带类型的结构化设备 IR。`velo-gpu` 直接构造 Naga 模块，运行完整的模块验证和屏障一致性检查，再由同一个模块生成两种格式。每个文件的入口均为 `main`，资源位于第 0 组，绑定编号从 0 开始。原生调度引用的 WGSL 字节与小端 SPIR-V 字紧邻存放在只读段。运行时从 WGSL 前缀恢复模块和绑定信息，交给 wgpu 创建管线。后续调用复用进程内管线缓存，执行时无需旁边的着色器文件。

可用 `cargo test -p velo-gpu` 复验两种着色器的解析和验证，用 `cargo test -p velo-cli --test stage22` 复验无设备构建、错误拦截、JIT、AOT 和更改内核后的缓存失效。完整矩阵实验见[实测报告](../benchmarks/GPU_REPORT.md)。
