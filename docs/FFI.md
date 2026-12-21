# 在 Velo 应用中调用原生 C ABI

Velo 编译器和标准库使用 Rust 实现。应用可以声明具有标准 C 调用约定的本机动态库函数。编译器只生成调用所需的类型转换和原生指令。加载动态库会执行其中的初始化代码，请只加载来源可信、架构匹配的库。

## 从系统函数开始

下例调用系统数学函数。声明可以位于模块顶层，调用必须写在 `unsafe:` 代码块中。

```vl
from std.test import assert_near

extern "C" fn sqrt(x: f64) -> f64

fn main():
    unsafe:
        let x = sqrt(81.0)
        assert_near(x, 9.0, 0.000001)
        print(x)
```

运行[完整示例](../examples/stage24/ffi.vl)可同时检查动态加载、整数、浮点、C 字符串和原始指针。

```sh
velo run examples/stage24/ffi.vl
velo build examples/stage24/ffi.vl -O3
```

## 选择动态库

在 `unsafe:` 中调用 `DynLib.open(path)` 加载一个库，`lib.symbol("name")` 返回该导出的 `Ptr`。用具有相同导出名的 `extern "C" fn` 声明发起类型明确的调用。程序不能将任意地址当作无类型函数执行。

未指定库的声明先查找当前进程中已打开的模块，后打开的优先，然后查找系统导出。Windows 默认尝试 `ucrtbase.dll`、`kernel32.dll`，Linux 尝试 `libc.so.6`、`libm.so.6`，macOS 尝试 `libSystem`。显式指定时，编译器只使用该库。以下声明限定了 Windows 上的符号来源。

```vl
@link("ucrtbase.dll")
extern "C" fn abs(x: i32) -> i32
```

使用自定义库时建议指定绝对路径，例如 `@link(r"C:\tools\native\geometry.dll")`。该路径在程序运行时解析。库句柄保留到进程退出，避免已取得的函数或数据地址因局部句柄释放而悬垂。缺少库或导出时，运行时报告名称并终止当前程序。需要避免重名时使用 `@link`。

## 标量、结构和枚举

| C 接口声明 | Velo 计算中的类型与 ABI |
| --- | --- |
| `i8`、`i16`、`i32`、`i64` | 以声明的位宽传递，有符号返回值扩展为 `Int` |
| `u8`、`u16`、`u32`、`u64` | 按声明位宽传递，返回值零扩展为 `UInt` |
| `isize`、`usize` | 当前原生目标为 64 位，使用 Velo 的 `Int` 值槽 |
| `f32`、`f64` | 通过原生浮点参数传递，在 Velo 中提升为 `Float` |
| `Bool`、`Char` | 分别为 1 字节布尔值、4 字节 Unicode 标量。C 的单字节字符应选 `i8` 或 `u8` |
| `Unit`、`void` | 无返回值 |
| `@repr(C) enum` | 仅无载荷枚举，32 位判别值从 0 按声明顺序递增 |
| `@repr(C) struct` | 按字段声明顺序自然对齐，嵌套结构体内联，尾部填充到最大字段对齐 |

```vl
@repr(C)
struct Point:
    x: f32
    y: f32

@repr(C)
enum Status:
    Ok
    Failed

extern "C" fn translate(ref input: Point, mut output: Point) -> Status
```

默认按值传入结构体，也可以按值返回。上例的 `ref` 传递只读载荷指针，`mut` 传递可写载荷指针，调用时要提供可修改的绑定。原生函数不得保留这些临时地址。普通对象、ARC 头、容器、带载荷枚举和泛型不进入 C 布局。不要依赖 C 的 `long` 等类型在各平台具有同一宽度，调用前须按实际库的声明核对。窄整数写入和传参只保留对应位数。

## 字符串与指针

```vl
from std.ffi import CString, CStr, Ptr
from std.test import assert_eq

extern "C" fn strlen(s: CStr) -> usize

fn main():
    let owned = CString.new("Velo")
    let view = owned.as_c_str()
    let p = view.as_ptr()
    assert_eq(p.address(), owned.as_ptr().address())
    unsafe:
        assert_eq(strlen(view), 4)
```

- `CString.new(s)` 对已有单个结尾 NUL 的字符串共享原存储，否则分配带终止符的缓冲区。内部 NUL 会触发错误。
- `CStr.from_str("Velo\0")`、`CString.as_c_str()`、`as_ptr()` 共享原有存储。视图及从中取得的指针持有所有者。`len()` 以字节计数，不包含结尾的 NUL。
- `Ptr.null()`、`is_null()` 和 `address()` 不解引用内存。`Ptr.from_address(n)` 和 `CStr.from_ptr(p)` 必须在 `unsafe` 中使用。后者要求地址有效、可读且有终止符，为防外部存储失效而复制到自有缓冲区。`to_string()` 校验 UTF-8。
- 调用者负责保证符号签名、内存长度、对齐与生命周期正确。禁止通过原生代码修改只读字符串。外部返回的裸指针不会自动获得所有权，需要按库约定释放。

## 当前边界

支持本机 JIT 和具有完整运行时的 AOT。Wasm、GPU 和精简的无系统运行时目标不提供动态加载。接口采用固定参数的 C ABI，不支持可变参数、位域、压缩布局、C++ 对象和跨语言异常展开。AArch64 上若结构体参数跨过剩余寄存器边界，当前后端会拒绝该签名。只在目标库提供匹配指针接口时才可改用引用。

仓库中的 `cargo test -p velo-cli --test stage24` 会用 Rust `cdylib` 核对嵌套结构体的按值调用与返回、可变引用写回、枚举顺序、窄整数及单精度浮点转换，并实际调用系统库。
