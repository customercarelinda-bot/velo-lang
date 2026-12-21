# Velo 5.0 LTS 语言规范

**定稿基线　Velo 5.0.0**　适用于 `.vl` 与 `.vlh` 源码。本文定义程序的静态约束和可观察行为，包括宿主语言、设备内核、对外调用和托管游戏入口。面向初学者的使用方法见[学习指南](LEARN_VELO_V5.md)，完整的游戏工作流见[游戏开发手册](GAME_DEV_MASTERCLASS_V5.md)。

## 1. 规范范围与阅读约定

| 需要判断的问题 | 查阅位置 |
| --- | --- |
| 源码如何切词、何处构成一个块 | [词法](#lex) |
| 入口、模块、头文件、条件裁剪与宏如何组合 | [翻译单元](#units) |
| 变量、函数签名、记录、泛型与推导有哪些约束 | [声明与类型](#types) |
| 表达式如何分组、求值和短路 | [表达式](#expr) |
| 哪些位置可写、如何解包、遍历和退出 | [语句](#stmt) |
| 方法、闭包、派生、编译期计算与存储布局 | [调用](#calls) · [静态生成](#static) |
| 错误传播、析构、ARC、独占所有权与并发 | [错误与清理](#cleanup) · [内存](#memory) · [任务](#jobs) |
| FFI、Wasm、GPU 与游戏入口的边界 | [目标与 ABI](#abi) · [内核](#gpu) · [游戏](#game) |
| 默认导入、标准库分组与兼容性 | [标准库](#std) · [兼容性](#lts) |

本版把此前分散在基础规范和各版增补中的规则合并为同一份源码契约。**必须**和**禁止**给出约束，**可以**允许多种等效实现。源码合法性由词法、文法、名称解析、类型、所有权与所选目标共同决定。文法接受的组合还须满足正文中的限制。推导失败、约束冲突、已知非法的目标接口须给出诊断。运行期错误有三种不同出口。

- 数据缺失用 `Option` 表示，允许继续选择默认值。
- 可处理失败用 `Result` 表示，可检查、传播或局部处理。
- 已违反运行时前置条件的程序可能触发陷阱，不能用 `catch` 恢复。显式关闭检查或越过外部 ABI 后，未履行调用者责任的行为不受安全语义保证。

文法用 EBNF 表示。引号内是实际拼写，空白分隔相邻符号，`|` 表示选择，`[ ]` 表示可选，`{ }` 表示零次或多次，圆括号分组。一条产生式占一行，可在下一行以 `|` 接续。`NL`、`INDENT`、`DEDENT`、`EOF` 是逻辑换行、缩进、退格和输入结束。`name` 表示有效标识符，`path` 的点分隔各段。用 `vl` 标记的每个示例都是独立源文件，紧邻的隐藏标记给出实际输出，`\n` 分隔输出行。文法块只描述符号结构。

<a id="lex"></a>
## 2. 词法、布局与文本

### 2.1 物理行与逻辑行

源文件使用 UTF-8。物理行以 LF 或 CRLF 结束，最后一行可省略行终止符。源位置以原文件 UTF-8 字节偏移的半开区间记录。诊断中的行列从 1 开始。编辑器将字节位置转换为自己的字符位置时必须保留 Unicode 标量边界。

1. 缩进栈以 0 开始。一级恰为四个半角空格。行首缩进不能混入制表符。有效逻辑行首的宽度相同则不改变层级，增加时只可进入一级，减少时须退回栈中已有宽度。每次进入、退出各发出一个布局记号。
2. 空行和全注释行不改变层级。`#` 在字面量之外引入行尾注释。`###` 产生文档注释，保留正文和位置供文档工具使用，不能充当块内语句。
3. 成对的 `()`、`[]`、`{}` 内允许换行，内部行首空白不产生布局记号。不能用反斜杠续行。花括号用于映射等表达式，语句块用冒号、换行和缩进，且至少有一项。
4. 文件结束时先补足末逻辑行的 `NL`，逐层发出 `DEDENT`，再发出 `EOF`。空文件不含入口声明。可执行程序的入口要求在后续阶段检查。

### 2.2 标识符与关键字

标识符以 ASCII 拉丁字母或下划线起始，随后可含 ASCII 数字。大小写敏感。单独的 `_` 用于通配和丢弃，不能作为普通名字。Unicode 可用于文本、字符、注释和允许的文件路径。汉字不能直接作为普通变量名。

| 类别 | 拼写 |
| --- | --- |
| 绑定与控制 | `let var const static if elif else match for in while loop break continue return defer` |
| 函数与执行 | `fn await spawn yield lambda` |
| 类型与接收者 | `struct class enum trait impl type self Self` |
| 路径与可见性 | `super import from pub mod` |
| 边界与所有权 | `try raise unsafe ref move` |
| 字面量与逻辑 | `true false none and or not is` |

表中共 46 个保留字，按完整单词识别。词法器另将 **10 个上下文词**扫描为普通标识符。`case` 引入分支，`catch` 引入处理器，`async` 修饰函数，`where` 引入约束，`as` 指定别名，`mut` 修饰可写访问，`include`、`macro`、`comptime` 引入包含、宏或编译期构造，`region` 引入区域。它们在其他无歧义的位置仍可命名。`extern`、属性名和配置键在专用语法中按拼写识别。

### 2.3 常量拼写

| 种类 | 规则 |
| --- | --- |
| 整数 | 十进制，或带 `0b`、`0o`、`0x` 的二、八、十六进制。前缀后至少一位。下划线只可夹在同一段的两个有效数位间。 |
| 浮点 | 十进制整数段加小数点及至少一位小数，可再带指数。也可用整数段直接加指数。指数用 `e` 或 `E`、可选正负号及十进制数位。其余前导符号属于一元运算。 |
| 字符 | 单引号包围单个 Unicode 标量或相应转义，类型 `Char`。 |
| 文本 | 双引号包围单行文本。`r"…"` 保留反斜杠，首个双引号终止正文。三双引号包围的多行文本保留内部换行和缩进，解析普通转义。 |
| 插值 | `f"…"` 内以 `{表达式}` 插值，`{{` 和 `}}` 表示花括号。表达式按书写顺序各求值一次并格式化。空插值、未配对或跨物理行的插值非法。 |

转义包括 `\\`、`\"`、`\'`、`\n`、`\r`、`\t`、`\0` 与 `\u{…}`。Unicode 转义有 1 到 6 个十六进制数位，值须为合法标量。字面量前缀紧贴引号。标点按最长匹配处理，`0..=3` 中的点属于闭区间运算。

<!-- expect: 塔 A {3} 4 -->
```vl
let title = "\u{5854}"
let count = 0b0011
let raw = r"a\nb"
print(f"{title} A {{{count}}} {len(raw)}")
```

<a id="units"></a>
## 3. 翻译单元、名称与入口

### 3.1 程序结构

```ebnf
program      = [fileMode] {gameEntry | item | statement} EOF
fileMode     = "@noarc" "module" NL
path         = (name | "super") {"." name}
item         = {attribute} (import | include | macro | ["pub"] ["comptime"] declaration | impl | compileBlock)
import       = "import" path [alias] NL | "from" path "import" imported {"," imported} NL
imported     = name [alias]
alias        = "as" name
declaration  = "mod" name NL | global | typeAlias | function | record | enumeration | trait | foreign | prototype
global       = ("const" | "static") name ":" type "=" initializer
typeAlias    = "type" name [generics] "=" type NL
initializer  = values NL | compileBlock
compileBlock = "comptime" block
foreign      = "extern" C_ABI signature NL
```

一个源文件定义一个模块。根文件的 `mod a` 从同目录的 `a.vl` 加载子模块，`a.vl` 的 `mod b` 在 `a/b.vl` 查找。路径可从包根、标准库 `std` 或父模块 `super` 起算，根模块没有父模块。模块声明建立命名空间。导入只为当前模块引入名称，默认绑定末段，`as` 修改本地名。选择性导入允许每项独立取别名。`std.async.spawn` 等库成员允许在相应的成员和导入位置使用 `spawn`。

声明默认私有，跨模块使用须通过可见的模块路径及 `pub` 声明。导入不自动再导出。名称先在当前词法作用域和外层可见声明中解析，未绑定的预定义名按第 15 节解析。不能在同一作用域重复定义。内层显式声明可以遮蔽外层名字。模块声明签名先于函数体收集，允许函数互相调用。

普通可执行程序具有一个同步、非泛型、无参且返回 `Unit` 的 `main`。顶层可执行语句会按源码顺序组成隐式入口，其变量只属于该入口。导入、函数、类型、`const` 和 `static` 保持模块级作用域。条件裁剪后，脚本语句与显式 `main` 不能并存。只含声明的模块不自动补入口。仅导出库、测试包和 `@game` 入口分别遵循第 12、15、14 节的规则。

### 3.2 包含、原型与配置

```ebnf
include     = "include" (STRING | "<" HEADER_PATH ">") NL
condition   = "@cfg" "(" predicate ")" NL
predicate   = ("os" | "arch" | "opt" | "feature") "=" STRING
            | "not" "(" predicate ")"
            | ("all" | "any") "(" predicate {"," predicate} ")"
prototype   = (signature | nominalHead) NL
nominalHead = ("struct" | "class" | "enum" | "trait") name [generics] [bounds]
```

`.vlh` 是声明头，不接受顶层脚本语句。模块、活动头文件与配套实现共同形成翻译单元。每个文件独立解析，块、字符串和括号不能跨文件闭合。包含合并活动声明，保留原文件位置。

- 引号形式先查写出 `include` 的文件所在目录。尖括号形式直接从搜索目录开始。搜索次序为命令行 `-I`、清单 `[build].include_dirs`、项目 `include/`、工具链标准库的 `include/` 和标准库根。命令行相对目录相对于启动目录，清单目录相对于清单文件。
- 同一翻译单元按规范化路径去重。已完成的头可重复包含，仍在展开栈上的头再次出现构成循环，须诊断依赖链。每个模块单独维护包含集合。
- 头文件可给出完整定义，也可省去函数或名义类型的声明体。原型须有且只有一个匹配定义，包括未调用的原型。可以在当前模块或配套同名 `.vl` 中实现。优先查头旁的同名实现，再查对应 `src/` 路径与入口附近的实现。匹配考虑声明种类、泛型与约束、参数名称及顺序、类型、接收者、所有权、内存模式、异步标记和返回类型，泛型参数允许等价改名。
- `@cfg` 先于活动依赖解析、宏展开和语义检查生效。条件失败的部分仍须能被解析。可裁剪声明、包含、字段、变体、方法和语句等。多个条件取交集。`os` 和 `arch` 取目标平台，`opt` 取 `O0` 至 `O3`，`feature` 对应 `-D` 启用的区分大小写的名称。`-D` 不做文本替换。

下例使用默认配置输出 7，增加 `-D bonus` 时输出 9。

<!-- expect: 7 -->
```vl
@cfg(not(feature = "bonus"))
const POINTS: Int = 7

@cfg(feature = "bonus")
const POINTS: Int = 9

print(POINTS)
```

预编译头 `.vlh.pch` 与标准库镜像 `stdlib.vlib` 缓存解析结果。更改配置仍须重新选择活动项。缓存损坏或过期不能使旧声明替代新源码。

### 3.3 卫生宏

```ebnf
macro     = "macro" name "(" [name {"," name}] ")" (("=" | "=>") values NL | block)
macroCall = name "!" arguments
```

宏将调用方的表达式树代入形参。表达式宏产生表达式，块宏在语句位置展开。推荐显式 `name!(…)`，普通名称未被占用时兼容省略感叹号的调用。宏内新绑定在每次展开时具有独立身份，实参保留调用方的绑定，自由名在定义模块解析。一个形参在展开结果中出现几次，其实参就可能被求值几次。需要复用结果时先绑定一次。直接、间接递归展开均非法，5.0 的宏展开深度上限为 32。

<!-- expect: 6\n9 -->
```vl
macro twice(x):
    let item = x
    print(item + item)

let item = 9
twice!(3)
print(item)
```

<a id="types"></a>
## 4. 声明、类型和值

### 4.1 类型文法与推导

```ebnf
type       = named | "(" type "," type {"," type} ")" | fnType | borrowType
named      = (path | "Self") [typeArgs]
typeArgs   = "[" argumentType {"," argumentType} "]"
argumentType = type | dimension
dimension  = dimProduct {("+" | "-") dimProduct}
dimProduct = dimAtom {("*" | "/" | "%") dimAtom}
dimAtom    = INTEGER | name | "(" dimension ")"
fnType     = "fn" "(" [paramType {"," paramType}] ")" "->" type
paramType  = [access] type
borrowType = "ref" ["mut" | "var"] ["[" name "]"] type
access     = "ref" ["var" | "mut"] | "mut"
generics   = "[" generic {"," generic} "]"
generic    = name | "const" name ":" "usize"
bounds     = "where" bound {"," bound}
bound      = name ":" named {"+" named}
```

Velo 静态定型。先收集签名，再在各函数体内统一实际类型与期望类型。形参、字段、模块常量和静态存储须标注类型。省略函数返回类型表示 `Unit`。局部绑定、实参、返回值、容器字面量、闭包参数可以根据上下文推导。后续使用可补全同一函数内尚未确定的类型，如向初始空向量追加有明确类型的元素。结束检查时仍无法确定元素类型的空向量或孤立 `none` 均须诊断。

| 类型 | 值域及操作约定 |
| --- | --- |
| `Int` | 64 位有符号整数，−2⁶³ 至 2⁶³−1。无期望类型的整数字面量默认使用此类型。 |
| `UInt` | 64 位无符号整数，0 至 2⁶⁴−1。可用类型标注指定整数字面量的目标域。 |
| `Float` | 宿主双精度 IEEE 754 浮点。普通算术遵循浮点语义，包括无穷、NaN 和带符号零。 |
| `Bool` | 只有 `true`、`false`，条件不接受隐式真值转换。 |
| `Char`、`String` | 单个 Unicode 标量、不可变 UTF-8 文本。标量数、字节数和用户看到的字形数可能不同。 |
| `Unit` | 唯一值 `()`，表示没有有效返回载荷。 |
| `(A, B)` | 有序、定长、逐项定型的积类型。`(x)` 是分组。 |
| `Option[T]` | `Some(v)` 或 `none`。引用类型本身不以空指针表示缺失。 |
| `Result[T, E]` | `Ok(v)` 或 `Err(e)`，显式区分成功值和错误值。 |

在普通宿主类型位置，`i64`、`usize` 对应 `Int`，`u64` 对应 `UInt`，`f64`、`f32` 对应 `Float`，`str`、`bool`、`char` 对应 `String`、`Bool`、`Char`。FFI、显式 SIMD 与设备内核另规定窄位宽的转换。数字类型之间不做一般性的隐式提升。整数字面量按期望类型检查，直接带负号的最小有符号值按整体范围判断。

`type` 建立透明别名，展开后与目标类型相同。`const` 的值必须能在编译期得到。`static` 也需要常量初始化，表示具有程序生命周期的只读存储。循环别名和常量依赖环非法。

### 4.2 记录、枚举与接口

```ebnf
record      = ("struct" | "class") name [generics] [bounds] ":" NL INDENT field {field} DEDENT
field       = {condition} ["pub"] name ":" type NL
enumeration = "enum" name [generics] [bounds] ":" NL INDENT variant {variant} DEDENT
variant     = {condition} name ["(" type {"," type} ")"] NL
trait       = "trait" name [generics] [bounds] ":" NL INDENT requirement {requirement} DEDENT
requirement = signature NL
impl        = "impl" [generics] named ["for" named] [bounds] ":" NL INDENT method {method} DEDENT
method      = {attribute} ["pub"] function
```

- `struct`、`class`、`enum` 和 `trait` 按声明身份区分。两个同形记录不自动互换。泛型类型要求构造器及全部类型、常量实参相同。没有间接层且布局无限的递归值类型非法。
- 普通 `struct` 具有值语义。复制时字段按各自语义复制，引用字段仍可共享对象。含 `__drop__` 的记录具有资源身份，见第 9 节。`class` 实例具有共享身份，不支持基类继承。`is` 检查同型引用的身份。
- 记录通过类型名构造。各活动字段必须可见且恰传一次，可按声明顺序或使用字段名。枚举构造使用限定的变体名，有载荷时附参数列表。变体随枚举可见。`Some`、`Ok`、`Err` 和 `none` 有预定义拼写。
- `impl T` 给出固有方法。`impl B for T` 给出 `T` 对接口 `B` 的实现。实现须满足接口全部签名，包括接收方式、实参类型和结果。`Self` 在接口与实现中指代具体接收者类型。约束中的 `+` 要求同时满足各个接口，禁止缺少实现或重叠、歧义的实现。
- 泛型可以显式写出实参或由实参与返回上下文推导。尖括号保留给比较和头文件路径。编译器针对可达具体类型单态化并静态派发。普通点调用优先查找可见固有方法，其次要求唯一适用的接口方法。通过约束选择的接口在实例化时仍须满足原约束。

<!-- expect: 12 -->
```vl
struct Tile:
    side: Int

trait Border:
    fn length(ref self) -> Int

impl Border for Tile:
    fn length(ref self) -> Int:
        return self.side * 4

fn measure[T](x: T) -> Int where T: Border:
    return x.length()

print(measure(Tile(3)))
```

### 4.3 容器与视图

| 类型 | 语义 |
| --- | --- |
| `Vec[T]` | 可增长、同质的共享向量。字面量 `[a, b]` 在无定长上下文时产生向量。别名可观察同一容器的修改。 |
| `Slice[T]` | 连续区域的只读视图。切片不复制元素，借用不得超过底层存储的有效期。 |
| `Array[T, N]` | 固定长度值。长度参与类型检查，赋值获得独立数据。`FixedVec` 在未被用户类型遮蔽时为同义名。 |
| `Map[K, V]` | 键映射到值。字面量用 `{键: 值, …}`，重复键保留最后一次写入。查找缺键得到 `none`。 |
| `std.collections.Set[T]` | 集合成员无重复。集合和映射的哈希键须支持相应的相等及散列操作。 |

空容器必须有可推导的元素类型。`[x] * n` 从左到右各计算一次 `x` 与 `n`，动态向量在次数非正时为空。重复引用元素会共享对象。需要独立的行时，应在推导式体内构造新行。

<a id="expr"></a>
## 5. 表达式、优先级与求值

### 5.1 从低到高的结合次序

| 层 | 拼写 | 结合规则 |
| ---: | --- | --- |
| 1 | `=>` | 闭包的表达式体延伸到当前表达式末尾 |
| 2 | `\|>` | 左结合，各阶段按顺序调用 |
| 3 | `??` | 右结合，仅在缺失时求右侧 |
| 4 | `or` | 左结合，左侧为真时短路 |
| 5 | `and` | 左结合，左侧为假时短路 |
| 6 | `not` | 前缀，`not a == b` 按 `not (a == b)` 解析 |
| 7 | `== != < <= > >= is in not in` | 相邻比较构成链 |
| 8 | `.. ..=` | 起止两端，不允许无括号串联 |
| 9 | `+ -` | 左结合 |
| 10 | `* / % @` | 左结合，`@` 对应矩阵乘法方法 |
| 11 | 一元 `+ -`、`await spawn ref move` | 前缀，`move` 直接移动完整名字 |
| 12 | 调用、类型实参调用、下标、字段、`?.` 与后缀 `?` | 从左到右附加 |

```ebnf
expr       = lambda | pipeline
lambda     = ["move"] ("lambda" "(" [formals] ")" | name | "(" [formals] ")") "=>" expr
formals    = name [":" type] {"," name [":" type]}
pipeline   = coalesce {"|>" stage}
stage      = path [typeArgs] [arguments] ["?"]
coalesce   = disjunction ["??" coalesce]
disjunction = conjunction {"or" conjunction}
conjunction = negation {"and" negation}
negation   = "not" negation | comparison
comparison = interval {cmp interval}
cmp        = "==" | "!=" | "<" | "<=" | ">" | ">=" | "is" | ["not"] "in"
interval   = sum [(".." | "..=") sum]
sum        = product {("+" | "-") product}
product    = unary {("*" | "/" | "%" | "@") unary}
unary      = ("+" | "-" | "await" | "spawn" | "ref" ["mut" | "var"]) unary | "move" name | postfix
postfix    = primary {suffix}
suffix     = "." name | "?." name | [typeArgs] arguments | "[" (expr | [expr] ":" [expr]) "]" | "?"
primary    = literal | F_STRING | name | "self" | "super" "." name | "(" [values] ")" | list | mapping | macroCall
literal    = INTEGER | FLOAT | CHAR | STRING | RAW_STRING | MULTILINE | "true" | "false" | "none"
values     = expr {"," expr}
list       = "[" [expr (clause | {"," expr})] "]"
mapping    = "{" [entry (clause | {"," entry})] "}"
entry      = expr ":" expr
clause     = "for" iterationPattern "in" expr ["if" expr]
```

除短路、传播、宏实参替换及延迟执行外，操作数按源码顺序各求值一次。`=` 只用于声明初始化、赋值及部分标签等语法位置，不构成有值的赋值表达式。类型实参后的调用与下标后调用可能形似。若 `f` 解析为可实例化声明，`f[T](x)` 表示显式实例化。在函数容器上，`a[i](x)` 调用第 `i` 项，可用 `(a[i])(x)` 强制先取下标。

### 5.2 算术与比较

普通四则运算要求数值同型。前缀负号用于 `Int` 与 `Float`。整数除法向零截断，`%` 仅用于整数，非零余数与被除数同号。`divmod` 以同一规则返回商和余数。整数溢出、除零、取余除数为零和最小有符号数对 −1 做除法或取余均非法。强制编译期求值给出诊断，动态运算触发陷阱。显式向量整数运算另见第 8 节。`String + String` 产生拼接结果。

<!-- expect: -2 -1 14 -->
```vl
let q, r = divmod(-7, 3)
print(q, r, 2 + 3 * 4)
```

相等与顺序比较均产生 `Bool`。数值按所属类型比较。字符按标量值，字符串按标量序列比较。浮点 NaN 不等于自身。带有 `__eq__` 的类型通过该方法判断相等。不要将强引用身份作为文本相等的替代条件。

链式比较按相邻操作数逐对执行。中间操作数只求值一次，首次失败就跳过后续操作数。括号可把内部比较固定为独立布尔值。下面的第三次调用不会发生。

<!-- expect: false 2 -->
```vl
class Probe:
    calls: Int

impl Probe:
    fn hit(self, x: Int) -> Int:
        self.calls = self.calls + 1
        return x

var p = Probe(0)
let ok = 0 <= p.hit(2) < p.hit(1) < p.hit(3)
print(ok, p.calls)
```

`in` 对映射查键，对集合查成员，对向量、切片和定长数组逐项比较，对文本查子串。`not in` 反转本次成员检查。在映射中存在而值为零的键仍算存在。

### 5.3 下标、切片与推导式

向量、切片和定长数组的索引从 0 开始。单下标 `i` 为 `Int`，要求 `0 ≤ i < n`。向量和切片的 `a[l:r]` 先求对象，再求左右边界。左端默认 0，右端默认长度。必须满足 `0 ≤ l ≤ r ≤ n`，无负偏移折算或越界截断。空切片合法。映射单下标的键类型为 `K`，产生 `Option[V]`。

**文本长度的单位。** 对 `String` 调用 `len` 计算 Unicode 标量数。文本切片使用 UTF-8 字节偏移，端点须在标量边界上，结果是拥有所有权的 `String`。非 ASCII 文本的标量数不能直接用作字节切片的结束偏移。求字节数用 `std.str.byte_len`，逐字符读取可用 `std.text.chars`。

<!-- expect: 2 4 塔 -->
```vl
import std.str

let s = "塔A"
print(len(s), str.byte_len(s), s[0:3])
```

<!-- expect: 0 3 -->
```vl
let a = [1, 2, 3]
let empty = a[2:2]
let tail = a[1:]
print(len(empty), tail[1])
```

推导式对源求值一次。每轮先匹配模式，再求可选的布尔过滤条件。只为通过的项计算产出表达式，映射按键、值的顺序计算。迭代变量只在条件与产出表达式中可见。

<!-- expect: 16 2 true -->
```vl
let squares = [i * i for i in 0..=4 if i % 2 == 0]
let prices = {"bow": 3, "ice": 5}
let doubled = {k: v * 2 for (k, v) in prices}
print(squares[2], len(doubled), "ice" in doubled)
```

### 5.4 管道与可选字段

`x |> f |> g(a)` 将 `x` 传给 `f`，其结果作 `g` 的第一个按值实参，随后求值 `a`。方向从左到右。管道不自动拆开结果容器。阶段后的 `?` 按第 9 节传播，传播时跳过后续阶段。

<!-- expect: 9 16 -->
```vl
let items = [1, 2, 3, 4]
let squares = items |> filter(x => x > 2) |> map(x => x * x)
print(squares[0], squares[1])
```

`a?.field` 只对可选记录做安全字段读取。缺失时返回 `none`，存在时读取字段并保留一层 `Option`，已经可选的字段不会再套一层。问号与点必须相邻。`x ?? d` 取出存在的值，只有缺失时才计算 `d`。`a?.method()` 和带类型实参的方法调用仍按先传播 `?` 再调用方法解析。对 `Result` 的成功值访问字段时可写 `(result?).field` 明确分组。

<!-- expect: 9 0 -->
```vl
struct UnitInfo:
    hp: Int

struct Wave:
    leader: Option[UnitInfo]

fn life(next: Option[Wave]) -> Int:
    return next?.leader?.hp ?? 0

print(life(Some(Wave(Some(UnitInfo(9))))), life(none))
```

<a id="stmt"></a>
## 6. 语句、分支与迭代

```ebnf
block       = ":" NL INDENT statement {statement} DEDENT
statement   = {condition} [branchHint] (simple NL | assignment | conditional | loopStmt | matchStmt | tryStmt
            | "defer" block | "unsafe" block | "region" name block | function | compileBlock)
simple      = "return" [values] | "yield" expr | "raise" expr | "break" | "continue" | expr
assignment  = ("let" | "var") (name [":" type] | names | "(" names ")") "=" initializer
            | targets "=" initializer
names       = discardable "," discardable {"," discardable}
discardable = name | "_"
targets     = place {"," place} | "(" place "," place {"," place} ")"
conditional = "if" expr block {"elif" expr block} ["else" block]
loopStmt    = "while" expr block | "loop" block | "for" iterationPattern "in" expr block
iterationPattern = pattern {"," pattern}
matchStmt   = "match" expr ":" NL INDENT arm {arm} DEDENT
arm         = "case" pattern ["if" expr] block
pattern     = "_" | literal | name | path "(" pattern {"," pattern} ")" | qualifiedVariant | tuplePattern
tuplePattern = "(" pattern "," pattern {"," pattern} ")"
tryStmt     = "try" block "catch" pattern block {"catch" pattern block}
```

`place` 是具有存储位置的名字、字段或下标，解包时还可用 `_`。`qualifiedVariant` 指带枚举类型限定的无载荷变体。上文的 `literal` 覆盖数值、布尔、字符、字符串和 `none`，模式中不执行插值表达式。

**绑定。** `let` 固定绑定，`var` 允许重新赋值。无修饰的 `x = value` 在没有可见绑定时按 `let` 建立新名字，已有绑定则要求可写。初始化式先于新绑定进入作用域。类型标注用于单名声明，值必须与标注或推导出的类型相符。绑定不可重新赋值与容器能否通过方法修改分别判断。

**解包。** 逗号分隔的多值先按书写顺序全部求出，再依次写入左侧。可解包一次求出的元组返回值。动态向量解包先检查长度是否恰好匹配，静态项数及各项类型在编译时检查。除 `_` 外，同一组不能重复使用同一名字。裸多元赋值可同时更新已有可写变量和建立新绑定。

<!-- expect: 3 7 49 -->
```vl
fn bounds(x: Int, y: Int) -> Int, Int:
    return min(x, y), max(x, y)

var lo, hi = bounds(3, 7)
lo, hi = hi, lo
let square = lo * lo
println(f"{hi} {lo} {square}")
```

**控制流。** `if` 与 `elif` 依次测试布尔条件，只运行首个成立的分支。`while` 在每轮开始测试条件，`loop` 无条件重复。`for` 对源只求值一次。`lo..hi` 左闭右开，`lo..=hi` 包含上界，边界是 `Int`，从小到大递增，下界大于上界时为空。区间供迭代使用，`range` 则构造向量。向量和切片按索引递增遍历，映射按无序的键值对遍历，不得在遍历时通过别名改写源映射。循环模式须能匹配每个元素。

`continue` 转至最近一层循环的下一次测试或取项，`break` 退出该层循环，均不可跨越函数边界。`return` 先求返回值再退出当前函数。各可达正常出口须符合返回声明，省略值适用于 `Unit` 或生成器结束。

**匹配。** `match` 的目标只求值一次，依书写顺序尝试各个 `case`。`_` 忽略值，裸名字创建分支内的不可变绑定，构造器递归匹配变体与载荷。模式成功后才计算守卫。第一条成功且守卫为真的分支执行完毕即离开匹配。一个模式不能重复绑定同名变量。必须能由无守卫分支证明穷尽，不能含不可达分支。

<!-- expect: hit 3\nblocked -->
```vl
enum Action:
    Hit(Int)
    Shield

fn explain(a: Action) -> String:
    match a:
        case Action.Hit(n) if n > 0:
            return f"hit {n}"
        case Action.Hit(_):
            return "miss"
        case Action.Shield:
            return "blocked"

print(explain(Action.Hit(3)))
print(explain(Action.Shield))
```

<a id="calls"></a>
## 7. 函数、方法、闭包与重载

### 7.1 签名和参数绑定

```ebnf
signature  = ["async"] "fn" name [generics] "(" [params] ")" ["->" type {"," type}] [bounds]
params     = (receiver | param) {"," param}
receiver   = [access | "var"] "self"
param      = ["move" | access] name ":" type ["=" expr]
function   = signature block
arguments  = "(" [argument {"," argument}] ")"
argument   = [name (":" | "=")] [access] expr | pitchSlide
pitchSlide = "freq" (":" | "=") expr "->" expr
```

形参和调用实参的列表均不允许尾逗号。`pitchSlide` 的适用范围见第 14 节。仅方法可以有接收者，且必须排在首位。接收者省略类型。点调用由接收者的静态类型解析方法，自动提供相应的 `self` 借用。无接收者的关联函数由类型名调用。可变接收方式见第 10 节。

直接调用先写位置参数，再写命名参数。标签允许 `:` 和 `=`。必填参数不得遗漏，标签不能重复或引用不存在的形参。默认参数位于尾部，值在声明环境中按常量规则确定，不能读取调用者局部变量或赋给可写形参。显式实参按书写顺序各求值一次，之后按形参位置传入。间接函数类型不携带参数名和默认值。下例先计算 `b`，再计算 `a`。

<!-- expect: 21 2 -->
```vl
fn code(a: Int, b: Int = 0) -> Int:
    return a * 10 + b

fn main():
    var count = 0
    fn tick() -> Int:
        count = count + 1
        return count
    let encoded = code(b: tick(), a: tick())
    print(encoded, count)
```

### 7.2 捕获与局部函数

局部 `fn` 从声明处起可见，允许递归，有独立返回、清理与循环边界。局部函数支持同步、无独立泛型参数的形式，可以使用外层泛型类型。它在调用时读取所需的外层绑定。修改外层变量须有写权限。

箭头闭包以表达式为体。可写 `lambda (x: Int) => …` 或 `(x: Int) => …`，单个未标注形参可直接写 `x => …`。省略的参数类型须能从目标函数类型推导。普通闭包按值捕获创建时的值，复制引用仍可能指向同一对象。`move` 闭包转移捕获的所有权。以下程序同时展示创建时的值与局部函数修改后的值。

<!-- expect: 6 11 -->
```vl
fn apply(f: fn(Int) -> Int, x: Int) -> Int:
    return f(x)

fn main():
    var n = 5
    let f: fn(Int) -> Int = x => n + x
    fn bump():
        n = n + 5
    bump()
    print(apply(f, 1), n + 1)
```

### 7.3 运算符方法

在记录的固有实现中声明同步方法。运算由左操作数的类型选择候选，仍按可见性、借用、类型与单态化规则检查。除明确的反转约定外，不从某一比较方法自动合成所有关系。

| 语法 | 方法 | 约束 |
| --- | --- | --- |
| 加、减、乘、除、余、一元负号 | `__add__`、`__sub__`、`__mul__`、`__div__`、`__mod__`、`__neg__` | 返回有效值 |
| 中缀 `@` | `__matmul__` | 按一次普通方法调用绑定右操作数 |
| `==`、`!=`、`<` | `__eq__`、对 `__eq__` 取反、`__lt__` | 结果为 `Bool` |
| 下标读写 | `__index__`、`__index_set__` | 写入先求右值，方法须有可写接收者且返回 `Unit` |
| 对象调用 | `__call__` | 允许按声明绑定默认和命名实参 |
| 文本表示 | `__str__` | 只读，返回 `String`，供打印、插值等调用 |

<!-- expect: 12 -->
```vl
struct Distance:
    n: Int

impl Distance:
    fn __add__(self, other: Distance) -> Distance:
        return Distance(self.n + other.n)

let total = Distance(5) + Distance(7)
print(total.n)
```

<a id="static"></a>
## 8. 编译期计算、派生与布局

### 8.1 编译期函数与块

`comptime fn` 或 `@comptime` 标记可参与编译期计算的同步函数。普通调用在参数适合时可以折叠，含运行期输入时可以保留运行期调用。常量、静态初始化、默认参数和显式 `comptime:` 块要求求值成功。编译期块可位于模块、语句或初始化等值位置，在需要结果时用 `return` 交付，它只退出本次编译期块。

求值器接受可静态处理的数值运算、短路、局部变量、条件、循环、定长数组和记录操作。只能写当前求值环境允许修改的值。访问运行时局部状态、外部 I/O、外部函数和需要运行期析构的资源不能满足强制编译期求值要求。越界、除零、整数溢出、递归超限与预算耗尽均产生诊断。5.0.0 求值器的保护预算为 1,000,000 步、96 层深度和 64 MiB 累计数据量，循环回边也消耗步数。

<!-- expect: 25 -->
```vl
comptime fn build[const N: usize]() -> Array[Int, N]:
    var a: Array[Int, N] = [0] * N
    for i in 0..N:
        a[i] = i * i
    return a

const TABLE: Array[Int, 6] = build[6]()
print(TABLE[5])
```

### 8.2 常量泛型、定长数组与 SIMD

`const N: usize` 引入非负且可由 `Int` 表示的编译期整数。维度允许整数字面量、常量、常量形参、括号及 `+ - * / %`。形状属于类型的一部分。同一参数多次出现须绑定相同值。编译器可从实参直接推导维度，代入后折叠维度表达式，不负责由乘积反解参数。

- 期望 `Array[T, N]` 时，元素列举和重复初始化必须符合长度，允许零长数组。纯浮点定长数组可用全零重复初始化。当前内联数组支持 `Int`、`UInt`、`Float`、`Bool`、`Char` 及其嵌套定长数组。每标量槽 8 字节，最内层连续，含内联数组的单值上限 256 KiB。
- 定长值按值复制，`mut` 可原地更新。栈数组及内含栈数组的普通值不能直接逃逸进动态容器、枚举载荷、逃逸闭包或跨 REPL 轮次保存。需要动态寿命时选择拥有独立存储的表示。
- `std.simd` 提供 `f64x4`、`f32x8`、`i64x4`、`i32x8` 和 `u8x16`。同型向量逐通道运算，整数按通道宽度回绕。向量整数除法仍拒绝零除数。`load` 和 `store` 以元素计起点，整体访问须在边界内。对齐变体还要求索引是通道数的倍数。显式浮点 `fma` 只舍入一次。普通标量优化不因此取得任意重排浮点运算的权利。

<!-- expect: 3 8 -->
```vl
fn last[const N: usize](a: Array[Int, N]) -> Int:
    return a[N - 1]

let source: Array[Int, 3] = [1, 2, 3]
var copy = source
copy[2] = 8
print(last(source), last(copy))
```

<!-- expect: 10 -->
```vl
from std.simd import i64x4

let data = [1, 2, 3, 4]
let lanes = i64x4.load(data, 0)
print(lanes.reduce_sum())
```

### 8.3 自动派生

`@derive(…)` 用在有完整定义的具体 `struct` 上。条件裁剪后，按保留字段合成普通方法并继续类型检查。未知、重复的派生名、泛型结构、前向声明、不满足字段要求或已存在同名冲突方法均会导致诊断。

| 选项 | 合成行为 |
| --- | --- |
| `Debug` | `debug()` 按声明顺序显示类型名与字段，并提供 `__str__`。 |
| `Clone` | `clone()` 按字段复制，直接声明的 `Vec` 字段产生独立外层容器，引用元素仍可共享。 |
| `Eq` | `__eq__` 逐字段比较，向量同时比较长度与内容。 |
| `Json` | 实现 `std.json.ToJson`，提供 `to_json()` 和类型上的 `from_json(doc)`，后者返回 `Option`。支持相应标量、嵌套的派生记录和一维列表。 |
| `Save` | 提供实例 `save` 与类型 `load`，参数为槽位及可选的键和目录。定长消息按二进制编码，直接含向量字段的记录需要同时派生 `Json`。应用须安排字段变更后的存档迁移。 |

<!-- expect: true false -->
```vl
@derive(Debug, Clone, Eq, Json)
struct Scores:
    values: Vec[Int]

let before = Scores([2, 3])
var after = before.clone()
after.values[0] = 9
match Scores.from_json(before.to_json()):
    case Some(loaded):
        print(before == loaded, before == after)
    case none:
        print("lost")
```

### 8.4 分列实体

`@soa` 用在非 C 布局的值结构体上。当其作为 `Vec` 的元素时，底层按标量叶字段分列，独立记录仍按普通值使用。支持标量、文本和相容的嵌套值结构。含动态容器、显式借用或析构的实体不能选用该布局。推入、弹出和索引在逻辑上仍以完整元素为单位。读出整个实体需要重建记录，程序不能依赖字段列的物理地址。

<!-- expect: 1 7 3 -->
```vl
@soa
struct Spark:
    x: Int
    dx: Int

var parts = [Spark(1, 2), Spark(3, 4)]
for i in 0..parts.len():
    parts[i].x = parts[i].x + parts[i].dx
let last = parts[1].x
parts.pop()
print(parts.len(), last, parts[0].x)
```

<a id="cleanup"></a>
## 9. 传播、处理器和确定性清理

### 9.1 两种传播边界

| 表达式结果 | `?` 的成功分支 | `?` 的失败分支 |
| --- | --- | --- |
| `Option[T]` | `Some(x)` 产生 `x` | `none` 使最近的函数返回 `none`，要求返回类型为 `Option[U]`，不进入 `catch` |
| `Result[T, E]` | `Ok(x)` 产生 `x` | `Err(e)` 按 `raise e` 处理，要求有相容局部处理器或函数返回 `Result[U, E]` |

成功类型 `T` 不要求等于函数最终的成功类型 `U`。没有 `Option` 与 `Result` 之间的隐式转换。调用产生 `Err` 时，若未传播，它仍是一个可供匹配的普通结果值。显式 `return Err(e)` 直接返回给调用者。

<!-- expect: 4 -1 -->
```vl
fn next(value: Option[Int]) -> Option[Int]:
    let n = value?
    return Some(n + 1)

print(next(Some(3)) ?? -1, next(none) ?? -1)
```

`raise` 先计算错误值，再在当前函数内由内到外寻找包围它的 `try`。同一组内的 `catch` 按书写顺序模式匹配。首个匹配者执行后正常继续。处理器内再传播时由更外层处理。抵达同一边界的错误须有同一静态类型，每条传播路径都必须有合法去向。没有局部处理器时，`raise e` 通过函数的 `Result` 边界返回错误。

<!-- expect: 8\nempty -->
```vl
fn half(x: Int) -> Result[Int, String]:
    if x == 0:
        raise "empty"
    return Ok(x / 2)

try:
    print(16 |> half()?)
    print(0 |> half()?)
catch detail:
    print(detail)
```

### 9.2 离开词法作用域

`defer:` 在执行到该句时登记延迟块。它读取所引用的、退出时仍有效的局部位置。不得从延迟块向外转移控制、传播错误或挂起。禁止提前移走它仍要使用的资源。

自然结束、提前返回、循环跳出或继续、`raise` 和 `?` 均按以下次序处理每一层实际退出的块。

1. 先求出返回值或要传播的值。
2. 自内到外逐层清理。对每一层，先逆登记顺序执行延迟块，再逆声明顺序释放仍由本层拥有的值。
3. 转到返回点、循环后继或处理器。仍在作用域内的外层资源保持有效。

`__drop__(mut self)` 是结构体或类固有实现的同步析构方法，返回 `Unit`，没有自己的泛型参数。禁止手动调用或替换接收者。带此方法的资源由最后的所有者触发一次析构。移动后由新所有者承担责任。陷阱、进程强制终止与外部异常不保证上述清理。

<!-- expect: defer\n2\n1\n7 -->
```vl
struct Guard:
    n: Int

impl Guard:
    fn __drop__(mut self):
        print(self.n)

fn work() -> Int:
    let a = Guard(1)
    let b = Guard(2)
    defer:
        print("defer")
    return 7

print(work())
```

<a id="memory"></a>
## 10. 所有权、借用与区域

### 10.1 普通模式

可复制的标量和普通记录按值复制。复制强引用会共享同一对象并取得一份所有权。赋值先求右值，替换目标后释放旧所有权。最后一份强引用释放时回收对象及其持有的字段。ARC 不保证回收强引用环，应用应在最后的外部所有者释放前断开循环。优化器可省略无法观察的引用计数操作。

`move x` 转移完整局部绑定所持的所有权。它不会撤销其他独立所有者的引用。移动后，所有能到达下次读取的路径都必须已重新初始化该位置。单次消费的 `Future`、`Task` 和生成器状态不能随意复制。按值传递或等待此类值会消费它们。

### 10.2 权限与传参

| 参数形式 | 调用及写权限 |
| --- | --- |
| 普通标量 | 默认按值传递。 |
| 同步函数的普通容器或记录参数 | 默认只读访问。不得经直接别名调用修改源对象的操作。 |
| `ref x: T` | 显式共享借用，实参写 `ref x`。 |
| `ref var x: T` | 显式独占借用，实参须显式可写借用。 |
| `mut x: T` | 可写访问，传入可写位置，允许省略实参的修饰符。 |
| `move x: T` | 接受所有权，调用方显式转交。 |

`let` 与 `var` 控制重新绑定。局部 `let` 向量可通过允许的容器方法追加元素，不能因此把它作为任意 `mut` 参数。需要修改根绑定或传递独占写权限时用 `var` 或相应可写形参。裸 `self` 从方法体推断读写权限。`ref self` 限定只读，`mut self` 和 `ref var self` 要求可写接收者。

<!-- expect: 8 -->
```vl
fn add(mut data: Vec[Int], extra: Int = 1):
    data[0] = data[0] + extra

var data = [6]
add(data, extra: 2)
print(data[0])
```

同一位置允许同时有多个活跃共享借用，或者只有一个独占借用。同次调用中的参数也受此限制。独占期间只能通过该借用访问原位置。无法证明互不重叠的字段或下标可以保守地拒绝。借用不得超过被借用位置的寿命，不能跨挂起点。

### 10.3 `@noarc`、显式寿命和区域

`@noarc` 可选择单个函数或方法。文件起始的 `@noarc module` 选择整个文件。标注 `mod` 时应用于相应子模块树。头和实现应匹配所有权签名及内存模式。

- 在独占模式下，局部新建的动态资源有唯一所有者。将已命名的资源交给别的绑定、拥有型字段或返回值需要 `move`。局部读视图可用 `ref x`，独占视图可用 `ref mut x`。局部借用通常在最后一次使用后结束，循环与延迟块可延长它。
- 借用返回结果必须能追溯到输入借用。歧义用匹配的标签消除，标签本身不延长对象寿命。可写返回借用需要有相应的独占输入。不能返回本地栈或局部区域中的数据。标量跨函数写回使用可变形参。
- 零 ARC 保证覆盖标记函数本身的 SSA，包括优化和 LTO 后的指令以及直接引用计数调用。该函数调用的普通函数仍遵守普通模式。独占销毁和区域回退仍可发生，零 ARC 不意味着零分配。

<!-- expect: 11 -->
```vl
@noarc
fn view(x: ref[a] Vec[Int]) -> ref[a] Vec[Int]:
    return ref x

@noarc
fn main():
    let values = [11, 13]
    let read = view(ref values)
    print(read[0])
```

`region name:` 在进入时保存线程局部区域标记。只允许最内层活动区域通过 `name.alloc(…)` 分配。支持可原地构造的记录、向量字面量、空向量、重复初始化、列表推导和标量。已有堆句柄、独立字符串、映射及有析构的资源不能直接作为区域分配值。

区域内引用字段应写 `ref[g] T` 或 `ref mut[g] T`。持有记录与被引用对象须归属同一个实际区域，绑定后不能改指。区域数据不得经外层变量、堆容器、返回值或逃逸闭包泄漏。退出时先运行相关清理，再回退区域标记。回退本身是常数时间，分配器可留存内存块以便同线程复用。

<!-- expect: 42 -->
```vl
@noarc
fn main():
    region scratch:
        let values = scratch.alloc([17, 25])
        print(values[0] + values[1])
```

普通 ARC 调用方可只读借给独占函数。交付堆资源的所有权时需显式移动且运行时检查唯一性。已有共享别名可能导致交付失败。不能把普通共享资源直接借为独占视图，也不能把区域指针作为拥有型资源转交给普通函数。下面的第一次调用只读，第二次调用消费向量。

<!-- expect: 17 42 -->
```vl
@noarc
fn first(xs: Vec[Int]) -> Int:
    return xs[0]

@noarc
fn consume(move xs: Vec[Int]) -> Int:
    return xs[0] + xs[1]

let data = [17, 25]
let n = first(data)
print(n, consume(move data))
```

<a id="jobs"></a>
## 11. 生成器、异步与线程

### 11.1 生成器

含 `yield` 的同步函数声明返回 `Iterator[T]`，产生值的类型须为 `T`。调用建立迭代状态，取项启动或恢复执行。`yield` 产生一项并保存恢复位置，挂起本身不会退出所在块。无值 `return` 或自然结束表示耗尽。禁止使用 `await` 或带值 `return`。不要把借用存到下一次恢复。

<!-- expect: 9 -->
```vl
fn odds() -> Iterator[Int]:
    for i in 0..3:
        yield 2 * i + 1

var total = 0
for n in odds():
    total = total + n
print(total)
```

### 11.2 Future 与 Task

调用 `async fn` 时按通常顺序计算参数，得到尚未执行的 `Future[T]`。函数体内的 `return` 和传播按完成类型 `T` 检查。`await` 只可出现在异步体内，消费等待对象并产生完成值。对异步结果做传播时使用 `(await f())?`。单独创建 Future 不会自动提交后台任务。

一元 `spawn` 将可跨任务的 Future 交给调度器，返回 `Task[T]`。`std.async.join` 或相应 `join` 方法消费任务句柄并转交结果。结果在任务完成之后可见。丢弃句柄不表示取消，正常程序退出前运行时等待已提交工作。没有任务间的隐式执行顺序或特定线程分配保证。预导入的 `sleep_ms` 是阻塞调用，`std.task.sleep_ms` 返回惰性异步操作。

<!-- expect: 42 -->
```vl
from std.async import join

async fn value() -> Int:
    return 21

async fn twice() -> Int:
    let n = await value()
    return n + n

let task = spawn twice()
print(join(task))
```

### 11.3 并发同步

`std.async.spawn` 也可接收无参同步函数或可验证捕获的闭包。工作线程之间传递的类型及捕获须满足线程安全约束。原生后端可共享标量、不可变文本、显式支持的同步或网络句柄，以及成员全部可安全共享的适用复合值。普通可变容器、类实例和可变局部绑定不能任意跨线程共享。`Send` 所要求的可转移性并不自动赋予共享写权限。

- `std.sync.Channel[T]` 为 FIFO。容量 0 表示无界。满的有界队列等待空间，关闭后发送返回假。已入队元素仍可取出，关闭且排空后接收返回 `none`。
- `std.sync.Mutex[T]` 封装同步状态。`get` 读取快照，`swap` 替换并返回旧值，`update` 在一次受保护操作内计算新值并返回更新结果。独立的 `get` 和 `set` 不构成原子读改写。避免在更新回调中再次等待同一把锁。

<!-- expect: 2 -->
```vl
import std.async as jobs
from std.sync import mutex

let count = mutex(0)
let job = jobs.spawn(lambda () => count.update(n => n + 1))
count.update(n => n + 1)
jobs.join(job)
print(count.get())
```

<a id="abi"></a>
## 12. 目标、导出与外部调用

### 12.1 目标条件

| 目标名 | `os` | `arch` | 边界 |
| --- | --- | --- | --- |
| `windows-x86_64` | `windows` | `x86_64` | AMD64 COFF 目标文件，链接为 PE32+ |
| `linux-x86_64` | `linux` | `x86_64` | ELF64 目标文件或可执行文件 |
| `macos-arm64` | `macos` | `aarch64` 或 `arm64` | ARM64 Mach-O，链接取决于目标环境 |
| `wasm32-wasi`、`wasm32-wasip1` | `wasi` | `wasm32` | WASI Preview 1 核心模块 |
| `wasm32-wasip2` | `wasi` | `wasm32` | WASI Preview 2 命令组件，须有入口 |
| `wasm32-browser`、`wasm32-unknown-unknown` | `unknown` | `wasm32` | 浏览器核心模块，游戏使用单独的 VeloPlay 宿主 |

输出目标文件、链接可执行文件和在目标机执行是三个不同的能力。非宿主目标取决于可用链接环境与目标运行时。精简运行时仅支持其实现的原语。WASI、普通浏览器模块和 VeloPlay 网页包的宿主接口互不替代。文件、网络、线程、设备和图形能力须由具体运行环境提供。

### 12.2 `@export`

`@export("name")` 标注顶层同步函数，使其成为外部可调用的可达性根。外部名须非空、在本构建单元中唯一，不含控制字符，不占用运行时保留名。禁止泛型、借用、所有权交付形参、异步、测试和外部函数签名。参数使用 `Int`、`UInt`、`Float`、`Bool` 或 `Char`，返回类型还可为 `Unit`。导出不改变 Velo 模块的 `pub` 可见性。

Wasm 外部签名中 `Float` 对应 `f64`，整数、布尔和字符对应 `i64`，`Unit` 不占返回槽。JavaScript 调用时分别传 `Number` 和 `BigInt`。线性地址与字节长度在宿主接口按 32 位偏移传递。原生导出使用 Velo 的 64 位值槽，浮点通过位模式传递。不要把该签名直接当作下节的外部 C 函数签名。

<!-- expect: 12 -->
```vl
@export("area")
fn rectangle(w: Int, h: Int) -> Int:
    return w * h

print(rectangle(3, 4))
```

### 12.3 应用层 FFI

文法中的 `C_ABI` 为字符串字面量 `"C"`。`extern "C" fn` 在模块顶层声明固定参数的 C ABI 函数，只有 `unsafe:` 块内可以调用。参数无默认值，仅 `@repr(C)` 结构体可以按引用传递。跨界的地址使用 `std.ffi.Ptr`，字符串参数可以用 `CStr` 或 `CString`。`@link("库路径")` 可限定符号来源。无显式库时先查已打开的模块，再查系统导出。装载与符号查找要求宿主原生运行时。模块载入后，调用者负责签名、地址、对齐、有效长度、所有权和寿命。

| 声明 | 边界表示 |
| --- | --- |
| `i8 i16 i32 i64`、`u8 u16 u32 u64` | 按标注位宽传递，窄整数返回时分别符号扩展或零扩展 |
| `isize usize`、`f32 f64` | 当前原生目标为 64 位，单精度浮点返回时提升为宿主 `Float` |
| `Bool Char`、`Unit void` | 布尔 1 字节，标量字符 4 字节，后两者表示无返回载荷 |
| `@repr(C) struct` | 字段按声明顺序自然对齐，嵌套结构内联，尾部补齐到结构对齐 |
| `@repr(C) enum` | 只接受无载荷变体，32 位判别值从 0 依次递增 |

`std.ffi` 的 `CString` 提供带结尾 NUL 的存储，拒绝内部 NUL。`CStr` 和由其得到的指针须遵守原有存储的读写限制。外部返回的裸指针不自动取得所有权。外部 ABI 不支持可变参数、位域、压缩布局、C++ 对象和跨语言异常展开。AArch64 上跨越剩余参数寄存器边界的结构体签名可能被拒绝。`unsafe` 不关闭普通的名称、类型和可见性检查。下面的示例需要能提供 `sqrt` 的本机系统库。

<!-- expect: 9 -->
```vl
extern "C" fn sqrt(x: f64) -> f64

fn main():
    unsafe:
        print(sqrt(81.0))
```

<a id="gpu"></a>
## 13. 设备计算内核

`@kernel` 修饰同步、非泛型、顶层的 `Unit` 函数，不接受宿主导出、测试、外部绑定、默认实参和移动形参。设备与宿主的值域、可用操作各自独立。

- `@kernel(workgroup = [x, y, z])` 的默认值为 64 × 1 × 1。各维必须为正整数，乘积至多 256，z 至多 64。硬件另有上限。
- 参数是 `Buffer[T]` 或相应的 `GpuBuffer[T]`，按形参顺序绑定到组 0，至多 8 项。存储元素为 `f32`、`i32` 或 `u32`。`ref` 禁止写，`mut` 明确允许写，普通参数按实际写入推断。单次提交中可写缓冲不能与其他绑定重叠。
- 局部可使用设备标量、布尔值及 2、3、4 分量同型向量。允许设备内建调用、局部赋值、分支、循环与下标。内核不得捕获宿主对象、执行 ARC、动态堆分配、递归、系统 I/O 或任意宿主函数。
- `gpu.shared[T](n)` 使用静态长度，每组共享存储总量上限 16 KiB，计算大小需计入向量对齐。每个 `gpu.barrier()` 要求同组所有线程以相同顺序抵达，禁止放在非一致控制流中。
- 宿主以 `dispatch` 提交工作组数量，网格一至三维，省略的维度为 1。缓冲按位置绑定。队列按提交次序执行，回读拷贝等待前序工作完成。向上取整的最后一个工作组应检查有效下标。

下面的独立程序让编译器检查内核声明，宿主计算覆盖 65 个元素需要的工作组数。示例没有提交 GPU 工作，硬件执行可参考[完整矩阵项目](../examples/gpu_matmul.vl)。

<!-- expect: 2 -->
```vl
@kernel(workgroup = [64, 1, 1])
fn increment(mut dst: Buffer[u32]):
    let i = gpu.global_id().x
    if i < dst.len():
        dst[i] = dst[i] + 1

fn main():
    let count = 65
    print((count + 63) / 64)
```

<a id="game"></a>
## 14. VeloPlay 托管入口

`@game` 是入口文件指令，每个主源文件至多一条，禁止写在头文件中。它引入 `std.game` 相关名称并生成窗口驱动入口，不能再声明竞争的显式 `main`。配置使用 `名称: 字面量` 形式，每项至多出现一次。

| 参数 | 默认值 | 约束 |
| --- | --- | --- |
| `title` | `"VeloPlay"` | 字符串，不含 NUL |
| `width`、`height` | 800、600 | 十进制整数，各在 1 至 32767 内 |
| `fps` | 0 | 非负 32 位整数，0 表示不另设固定帧率上限 |
| `vsync`、`resizable` | `true`、`true` | 布尔值 |

托管回调为同步、无返回载荷函数。窗口打开后先登记关闭操作，运行顶层脚本语句，再调用 `init()`。每帧处理事件回调 `on_event(e: Event)`，按积累的时长执行零次或多次 `fixed_update(dt: f32)`，再调用 `update(dt: f32)`、`draw(g: Canvas)` 并提交画面。框架只调用已提供的相应回调。入口文件中的这些单参回调允许省略形参类型，由回调名确定。`on_reload()` 可接收热重载通知。显式工程也可自行管理 `Window.open`、`next_frame`、`present` 与资源寿命。

**滑音。** 当接收者解析为 `std.game.audio.Synth`（含导入别名）时，`square`、`sine`、`saw`、`triangle`、`noise`、`pink` 接受第 7 节的滑音实参。箭头左、右两端分别绑定到 `freq` 与 `to`，表示起止频率。同一调用中不得重复指定它们。其他接收者上的同名方法不获得这种简写。

### 文件指令与属性文法索引

```ebnf
gameEntry  = "@game" ["(" [setting {"," setting} [","]] ")"] NL
setting    = name ":" literal
attribute  = condition | ("@inline" ["(" ("always" | "never") ")"] | "@cold" | "@test" | "@comptime") NL
           | ("@noarc" | "@soa" | "@repr" "(" "C" ")" | kernelAttr | deriveAttr
           | "@export" "(" STRING ")" | "@link" "(" (STRING | RAW_STRING) ")") [NL]
branchHint = ("@likely" | "@unlikely") NL
kernelAttr = "@kernel" ["(" "workgroup" "=" "[" DECIMAL "," DECIMAL "," DECIMAL [","] "]" ")"]
deriveAttr = "@derive" "(" deriveName {"," deriveName} [","] ")"
deriveName = "Debug" | "Clone" | "Eq" | "Json" | "Save"
```

上表列出应用源码可用的拼写。`DECIMAL` 指十进制整数字面量。多条属性一般逐行排列，最后一条标记为可省略换行的属性可直接接相应声明，例如 `@noarc fn`。各属性仅能修饰所属章节指定的声明或语句。多条 `@cfg` 可以共存，互斥的提示、重复的单值选项、未知名称或错误位置都要报告诊断。

`velo run --hot-reload` 是开发工具行为。成功编译的代码在帧边界切换，失败保留当前版本。局部变量没有自动迁移保证，显式窗口程序可以重新进入 `main`。桌面预设将资源附入发布程序，网页预设带浏览器宿主与资源包，游戏中的相对资产路径须与打包路径一致。

<a id="std"></a>
## 15. Prelude 与标准库

### 15.1 默认名称

Prelude 按需解析，普通可见声明可以遮蔽默认函数。内建类型与 `Some`、`Ok`、`Err` 可直接使用。`Display`、`Eq`、`Hash`、`Send` 和 `Iterator[T]` 是预定义接口。`none` 是保留字。默认函数按用途分组如下。

| 用途 | 默认名称 | 关键约定 |
| --- | --- | --- |
| 控制台 | `print println input input_int input_float input_ints scan` | 两种打印函数均换行，多个值用空格分隔。无换行写入用 `std.io.write`。`input` 读一行，`input_ints` 解析一行，`scan` 与快速扫描器共享输入。 |
| 数值 | `abs min max sum divmod gcd lcm pow clamp lerp` | 按类型和实参数量选择实现。`lerp` 不自动截断插值参数。 |
| 序列 | `len sort sorted reversed swap range enumerate zip filter map` | `sort` 原地排序，`sorted`、`reversed` 生成新向量。`zip` 截至较短序列。`range` 支持一至三个参数，终点排除，步长不能为零。 |
| 文件与时间 | `glob read_text write_text sleep_ms` | `glob` 排序返回匹配路径。文本读写采用 UTF-8 且返回可处理的结果。睡眠阻塞当前线程。 |
| 随机 | `rand_int rand_float` | 整数包含两端。浮点默认在 [0, 1) 内，相同上下界返回该值。 |

### 15.2 公开模块

表中模块名均省略 `std.` 前缀。标准库方法与关联函数以[离线 API 索引](../website/public/docs/index.html)中的公开签名为准。各目标仅提供能够由相应宿主实现的接口。

| 领域 | 模块 |
| --- | --- |
| 环境与系统 | `cli env error ffi fs io mem os path process time` |
| 数据与文本 | `collections csv db excel fmt img iter json pdf regex save str text zip` |
| 计算 | `ai algo gpu math num simd` |
| 网络与并发 | `async crypto http net sync task` |
| 入口与支持 | `prelude test wasm` |
| VeloPlay | `game game.audio game.d3 game.fx game.i18n game.net game.physics game.tilemap game.ui` |

`@test` 用于同步、无参、非泛型、返回 `Unit` 的测试函数。测试驱动可发现这些函数，测试包不要求另写 `main`。标准库内部绑定运行时符号的 `@extern` 和内建操作的 `@intrinsic` 不属于应用层外部接口。应用需要原生接口时使用第 12 节的 C ABI。

<a id="lts"></a>
## 16. LTS 兼容边界与诊断

1. **冻结对象。** 5.0 LTS 的源码兼容基线包括上述语法、静态约束、合法程序的可观察语义及公开标准库签名。对给定目标和特性配置，维护修订应保持合法调用的含义。语言不承诺未定义行为、诊断逐字措辞、内部缓存格式、编译器私有符号、生成代码字节、默认布局细节、散列遍历顺序、调度时序或硬件帧率不变。
2. **静态失败。** 词法与布局、语法、依赖、名称、类型、覆盖性、借用及编译期计算各阶段可报告错误。诊断可携带源范围、相关位置和修改提示。恢复产生的部分语法树不得被当作完整成功结果。`velo check` 成功后，目标降级、链接或运行仍可能因所选平台缺少实现、动态库、资源或硬件而失败。
3. **实现限额。** 5.0.0 的递归解析有 48 层保护，表达式树高上限 64。解析递归深度与源码块数不必相同。宏、模式覆盖、泛型展开、常量与内联布局还有独立预算。超限应缩短单个表达式或拆分定义。编译期资源限制不等价于运行期调用深度保证。
4. **优化。** `-O0` 至 `-O3` 可通过 `@cfg` 选择不同源码。对同一活动程序，常规优化须保持求值次数、错误、析构、身份及别名等可观察行为。`@inline`、`@inline(always)` 是内联提示，仍受递归和膨胀预算限制。`@inline(never)` 禁止内联。`@cold` 标注冷函数，`@likely` 与 `@unlikely` 互斥，只能标在 `if` 或 `while` 前。程序不能依赖自动尾递归消除、向量化或展开倍数。
5. **显式放宽检查。** `--unchecked-bounds` 允许省略单下标检查。调用方必须保证所有相应访问合法，违反时行为未定义。它不取消切片边界和普通整数溢出约束。`--fast` 选择本机 `-O3`、LTO、当前 CPU 与该下标选项，产物可能需要当前 CPU 指令集。分发时应评估目标机与可接受的输入范围。
6. **目标覆盖。** 原生 JIT、原生 AOT、Wasm、设备内核与自举编译器各有适用子集。相同合法输入在共同支持的确定性语义范围内应得到一致结果。一次自举固定点或有限测试集不证明任意目标能执行全部库。

### 实现与回归索引

- [词法表](../crates/velo-lexer/src/lib.rs) · [表达式优先级](../crates/velo-parser/src/expr.rs) · [入口和类型解析](../crates/velo-parser/src/item.rs)
- [编译期求值](../crates/velo-sema/src/constant.rs) · [自动派生](../crates/velo-sema/src/derive.rs) · [线程传递检查](../crates/velo-ir/src/lower/threads.rs) · [无 ARC 回归](../crates/velo-ir/tests/noarc.rs)
- [目标与链接](TARGETS.md) · [外部接口](FFI.md) · [设备计算](GPU.md) · [游戏发布](GAME_BUNDLE.md)
- [稳定性与多后端回归](../tests/stability/main.rs) · [5.0 语义测试](../examples/phase42/syntax.vl) · [图形应用实例](../examples/games/velo_defender_5/README.md)
