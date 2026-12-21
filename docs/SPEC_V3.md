# Velo v3.0 语言增补

## 阶段 22 GPU 计算内核

```ebnf
kernel_attribute = "@kernel" [ "(" "workgroup" "=" "["
                   decimal "," decimal "," decimal [ "," ] "]" ")" ] ;
kernel_parameter = [ "ref" | "mut" ] identifier ":" buffer_type ;
buffer_type      = [ [ "std." ] "gpu." ] ( "Buffer" | "GpuBuffer" )
                   "[" device_scalar "]" ;
device_scalar    = "f32" | "i32" | "u32" ;
dispatch         = qualified_name ".dispatch" "(" grid { "," buffer } ")" ;
```

`@kernel` 仅修饰同步顶层函数。返回类型省略或为 `Unit`，不能有泛型、默认实参、移动形参或宿主导出。每组默认 64 × 1 × 1 个线程。各维是正整数常量，乘积不超过 256，z 不超过 64。形参顺序定义第 0 组的绑定顺序，最多八项。写入未标注的参数会将其推断为可写，`ref` 禁止写入。

设备局部类型包括上述标量、布尔值和 2 至 4 分量的同类型向量。未指定分量类型的向量默认使用 f32。无类型上下文的非负整数默认 u32，负整数默认 i32。允许条件、循环、索引、局部赋值、向量运算与设备内建调用。内核不捕获宿主环境，不允许 ARC、动态分配、递归、系统 I/O 或任意宿主函数调用。

`gpu.shared[T](n)` 声明每组独立的定长共享数组，长度必须能静态计算。每组总量不超过 16 KiB。每个 `gpu.barrier()` 必须位于一致控制流中，各线程以相同顺序抵达同一组内的屏障。

宿主以工作组数量和位置实参调用 `dispatch`。网格是 1 至 3 个整数，缺省维度为 1。可写存储不允许与同次提交的其他绑定重叠。队列按提交顺序执行。`to_vec()` 在前序工作完成后返回宿主副本。内核绑定、宽度转换与示例详见 [GPU 指南](GPU.md)。

## 阶段 20 所有权与区域

普通 Velo 文件沿用默认 ARC。函数和方法可标注 `@noarc`，文件开头的 `@noarc module` 为整个文件选择该模式。`@noarc` 装饰 `mod graph` 时对子模块生效。关键字 `region` 引入词法区域。

```velo
@noarc
fn main():
    region arena:
        let xs = arena.alloc([1, 2, 3])
        print(xs[1])
```

### 选择内存模式

`@noarc` 以函数为检查和生成代码的单位。文件指令应放在注释以后的首个声明位置。修饰单个函数时可与函数签名同行，也可独占一行。子模块指令传播到对应的模块树。相邻的普通函数和未选中的兄弟模块保持默认 ARC。头文件和实现应使用相同的内存模式和所有权签名。

```ebnf
file_mode       = "@noarc" "module" NEWLINE ;
mode_attribute  = "@noarc" [ NEWLINE ] ;
region_stmt     = "region" identifier ":" NEWLINE INDENT statement { statement } DEDENT ;
allocation      = identifier "." "alloc" "(" expression ")" ;
borrow_type     = "ref" [ "mut" ] [ "[" identifier "]" ] type ;
borrow_expr     = "ref" [ "mut" ] place ;
owned_parameter = "move" identifier ":" type ;
transfer        = "move" place ;
```

这里的 `place` 表示有存储位置的表达式。移动必须以完整的局部绑定为目标。区域名是词法作用域内的分配能力。仅当 `region` 引入区域语句时才将其解释为关键字，已有的同名函数、变量仍然合法。

### 所有者与借用

- 数值等标量按值使用。在 `@noarc` 函数内，局部新建的容器、记录等资源有唯一所有者。将已命名的资源交给另一绑定、拥有型字段或返回值需要 `move`。原绑定在重新初始化之前不可再用。所有能到达使用点的分支都必须保证绑定有效。
- 容器、记录等资源形参默认只读借用。显式写法为 `x: ref T`。可写形参使用 `mut x: T` 或 `x: ref mut T`。局部可用 `let r = ref x` 或 `let w = ref mut x`。独占局部借用要求可写的局部变量，不能借用临时计算结果。
- 一个位置允许多个同时活跃的只读视图，或一个独占视图。独占期间只能通过该视图访问原位置。检查覆盖同一调用的所有参数。局部借用通常止于最后一次使用。跨循环迭代和 `defer` 捕获会延长借用。分析按根绑定保守处理，两个不同字段也可能冲突。
- 借用返回值必须能追溯到唯一的输入借用。有歧义时在形参和返回类型上使用相同标签，例如 `fn view(x: ref[a] Vec[Int]) -> ref[a] Vec[Int]`。不能返回指向本函数栈帧或本地分配区域的数据，也不能通过外层变量、堆容器或逃逸闭包带走它们。
- 可变借用返回值必须来自相应的独占输入。比如 `fn edit(x: ref mut[a] Vec[Int]) -> ref mut[a] Vec[Int]` 可返回 `ref mut x`，调用方写入返回的向量视图会更新原数据。标量可在函数内部独占借用，跨调用写回标量请使用可变参数。当前不支持直接返回标量的可变引用。
- 拥有型参数用 `move x: T` 声明，调用时必须显式传入 `move value`。转移在所有实参求值成功后生效。已有普通 ARC 代码仍能使用共享绑定。

```velo
@noarc fn main():
    var n = 41
    let w = ref mut n
    w = w + 1
    let r = ref n
    print(r)
```

### 区域与析构

1. 进入 `region g:` 时保存线程局部分配标记。允许嵌套，每个深度有独立游标。只允许在最内层活动区域调用 `g.alloc(...)`。内层可以读取仍然存活的外层值。
2. 支持原地构造的 `struct`、`class`、向量字面量、`Vec[T].new()`、重复初始化、列表推导式和标量。标量读取按值复制。区域向量扩容仍在其所属区域内。已有堆句柄、独立字符串、`Map` 和需要 `__drop__` 的资源不接受直接区域分配。普通构造表达式保留其所在函数的内存模式。
3. 存储非拥有的记录或向量引用时，字段须标注 `ref[g] T` 或 `ref mut[g] T`。字段标签是记录构造时绑定到区域的形式参数。含此类字段的记录和被引对象必须属于同一实际区域。独占字段要求可写的区域变量。已绑定的指针不能改指，借用持续至区域退出。区域向量中的记录按共享视图读取。
4. 所有正常退出、提前返回、跳出或继续循环以及 Velo 异常传播均执行相应的作用域清理。`defer` 在依赖的对象仍然有效时执行。仍由当前作用域拥有的局部资源按逆序析构，已经移出的值由新所有者负责。禁止手动调用 `__drop__`。
5. 退出区域通过标记回退游标，耗时 O(1)，不按对象遍历。此复杂度仅指区域回退。用户编写的 `defer`、区域外的 RAII 清理和向量扩容另计。已申请的内存块留给同线程后续同深度区域复用，在线程结束或分配器销毁时释放。运行时有快速重置原语，Velo 源码通过词法退出终止区域。

参见[加权图](../examples/stage20/graph.vl)和[表达式树](../examples/stage20/ast.vl)。二者的执行结果均为 `42`。

### ARC 互操作与可检查的保证

[互操作示例](../examples/stage20/interop.vl)先调用 `first(data)` 零拷贝读取，再调用 `consume(move data)` 转交所有权。ARC 调用方在交付时用 `velo_unique_check` 检查实际唯一性。已有其他共享所有者时，运行时拒绝这次转交。只读调用无需这项检查。普通 ARC 资源不能跨边界直接出借为独占视图。

从 `@noarc` 向普通函数交付堆资源也须使用显式接收所有权的参数。禁止将区域指针作为拥有值交给 ARC。普通 ARC 函数返回的堆对象可能仍有别名，应先在 ARC 调用方获取，再按上述协议转交。

零引用计数保证适用于标记函数自身的 SSA，包括优化和 LTO 后的代码。调用的普通 ARC 函数内部保持原语义。优化器禁止把 ARC 操作内联到 `@noarc` 函数。校验器检查 `Retain`、`Release` 以及相应的直接运行时调用。唯一所有者使用确定性的 `velo_unique_destroy`，区域对象使用批量回退。增量缓存会跟踪函数接口的内存模式，变更后重新检查相关调用方。

```sh
cargo test -p velo-sema --test noarc
cargo test -p velo-ir --test noarc
cargo test -p velo-codegen --test e2e noarc
cargo test -p velo-cli --test stage20
```

## 阶段 21 目标选择与对外导出

```ebnf
export_attribute = "@export" "(" string_literal ")" [ NEWLINE ] ;
```

`@export("name")` 修饰顶层同步函数。外部名称须非空且在同一构建单元内唯一，不能包含控制字符或占用运行时保留名称。参数和返回值可以使用整数、浮点、布尔、字符等标量，返回值也可以是 `Unit`。禁止泛型、借用、拥有型传递、异步、外部绑定和测试函数签名。导出不会改变源语言的模块访问权限。

```velo
@export("add")
fn sum(a: Int, b: Int) -> Int:
    return a + b
```

导出函数和 `main` 都是 SSA 可达性根。即使本程序没有调用某个导出，优化器也必须保留函数且不能假定输入为固定常量。只含导出的库允许省略 `main`。WASI Preview 2 命令要求有 `main`。

- Wasm 内部 SSA 值使用 64 位槽，线性地址在访存和宿主边界转换为 32 位偏移。外部函数将浮点转换为 `f64`，整数、布尔和字符使用 `i64`。JavaScript 端分别使用 `Number` 和 `BigInt`。`Unit` 没有返回槽。
- 原生物件采用目标架构和系统调用约定。Velo 函数值槽保持 64 位，浮点使用其位模式。原生导出符号沿用 Velo 槽 ABI。Mach-O 在物件符号名前加下划线。
- 在加载源码和头文件时按目标选择 `@cfg(os = "...")` 和 `@cfg(arch = "...")`。同一份缓存可以保存多个后端的产物。目标名字、平台配置、WASI 与浏览器调用方法详见[多目标构建指南](TARGETS.md)。
