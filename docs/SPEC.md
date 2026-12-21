# Velo 编程语言正式规范

**基础规范 0.1 · 含阶段 27 的脚本与 Prelude 增补**

本规范定义 Velo 源程序的合法形式、静态约束与可观察行为。“必须”表示实现需要满足的要求，“可以”表示允许但不强制的实现选择。文法和相应的静态限制共同决定程序是否合法。

以下各章描述语言设计。静态分析的检查范围、原生后端、运行时接口和验收方式见第 10 节。

## 1. 源文件与词法

### 1.1 文件、位置与记号

源文件扩展名为 `.vl`，编码为 UTF-8。物理行以 LF 或 CRLF 结束，末行可以没有换行符。注释始于字符串、字符字面量之外的 `#`，延伸到本行末尾。按最长匹配切分记号，例如 `->`、`=>`、`|>`、`<=`、`!=` 都是独立记号。两个可以合并为一个标识符的词必须用空白或标点分隔。

源码位置 `Span` 为原文件 UTF-8 字节偏移的左闭右开区间 `[start, end)`。行、列从 1 开始，列按 Unicode 标量值计数，显示时按终端字符宽度对齐。合成的结束记号可占零字节。

EBNF 中 `=` 定义产生式，`;` 结束产生式，邻接表示顺序，`|` 表示选择，`[ ]` 表示可选，`{ }` 表示重复零次或多次，`( )` 用于分组。双引号内是源代码拼写。大写记号由词法分析器产生，`? … ?` 给出字符集合或词法条件。文法中的引号不会成为目标程序的一部分，除非由 `DQ`、`SQ` 或 `BS` 明确指代。

### 1.2 缩进与逻辑行

1. 缩进栈初始为 `[0]`。每个逻辑行以半角空格计缩进，一级恰为四个空格。行首缩进含制表符是错误。空行和纯注释行不改变栈，也不产生 `NEWLINE`。
2. 在非续行的首个记号之前，若宽度等于栈顶则不发记号。增加时必须恰多四格，压栈并发出一个 `INDENT`。减少时逐层弹栈，每次发出一个 `DEDENT`，直至匹配已有宽度。宽度非法或无法匹配时在行首报错。
3. 逻辑行结束时发出一个 `NEWLINE`。在配对的 `()`、`[]`、`{}` 内允许跨物理行，内部换行与行首空格相当于词间空白，不发缩进记号。字面量内部的括号不影响外层计数。跨行必须正确配对括号，禁止用反斜杠续行。插值字符串仍遵守第 1.3 节的单行限制。花括号的词法续行规则不引入花括号语句块。
4. 文件结束时先结束尚未终止的逻辑行，再将缩进栈弹回 0，最后发出 `EOF`。块必须由冒号引入，至少含一项。意外缩进和缺失缩进由语法分析器报告。

例如，两个相邻函数之间的关键记号顺序为 `… ":" NEWLINE INDENT … NEWLINE DEDENT "fn" …`。嵌套退出时可连续出现多个 `DEDENT`。

普通 `#` 注释不产生记号。以 `###` 起始的注释产生 `DocComment`，范围包含三个井号及后续正文，不含行终止符。文档注释不参与缩进和语句解析，按源码顺序保存在模块的 `docs` 中。真实换行的范围包含完整 LF 或 CRLF，`INDENT` 覆盖该行的行首空格，`DEDENT` 位于下一个有效记号或文件末尾。

### 1.3 标识符与字面量

```ebnf
IDENT      = (LETTER | "_") { LETTER | DIGIT | "_" } ;
LETTER     = ? ASCII A–Z 或 a–z ? ;
DIGIT      = ? 0–9 ? ;
BIN        = "0" | "1" ;
OCT        = ? 0–7 ? ;
HEX        = DIGIT | ? A–F 或 a–f ? ;
digits     = DIGIT { ["_"] DIGIT } ;
INTEGER    = digits | "0b" BIN { ["_"] BIN }
             | "0o" OCT { ["_"] OCT } | "0x" HEX { ["_"] HEX } ;
exponent   = ("e" | "E") ["+" | "-"] digits ;
FLOAT      = digits "." digits [exponent] | digits exponent ;
DQ         = ? U+0022 双引号 ? ;
SQ         = ? U+0027 单引号 ? ;
BS         = ? U+005C 反斜杠 ? ;
escape     = BS (BS | SQ | DQ | "n" | "r" | "t" | "0" | "u{" HEX { HEX } "}") ;
CHAR       = SQ (escape | ? 除 SQ、BS、换行外的单个标量 ? ) SQ ;
STRING     = DQ { escape | ? 除 DQ、BS、换行外的单个标量 ? } DQ ;
RAW_STRING = "r" DQ { ? 除 DQ、换行外的单个标量 ? } DQ ;
MULTILINE  = DQ DQ DQ { escape | ? 非 BS 且不开始连续三个 DQ 的单个标量 ? } DQ DQ DQ ;
f_string   = "f" DQ { F_TEXT | escape | "{{" | "}}" | "{" expr "}" } DQ ;
F_TEXT     = ? 不含 DQ、BS、换行及左右花括号的非空文本段 ? ;
```

标识符区分大小写，须排除第 2 节的保留字。单独的 `_` 只作通配模式。数字中的下划线仅可置于相邻数位之间。正负号属于运算符，指数中的符号除外。进制前缀之后必须有有效数字。`1.0`、`2e-3` 是浮点数，`1.` 不能构成浮点字面量。

转义 `\n`、`\r`、`\t`、`\0` 分别表示换行、回车、制表与空字符。转义引号和反斜杠得到字符本身。`\u{…}` 要求 1 至 6 位十六进制数字，值须为合法 Unicode 标量。未知转义、未闭合字面量和包含多个标量的字符字面量均非法。

原始字符串的 `r` 紧邻双引号，反斜杠按原字符保留，第一个双引号结束正文。例如 `r"a\nb"` 含四个字符。连续三个双引号优先开启多行字符串，直至下一个未转义的三引号。多行字符串解析普通转义，保留内部实际换行和缩进，这些换行不产生布局记号。三种字符串字面量的类型均为 `String`。

识别 `f_string` 时，`f` 必须紧邻起始双引号，且优先于拆分为 `IDENT` 和 `STRING`。插值扫描遇到单个左花括号后进入表达式模式，按嵌套的括号和字面量边界识别配对的右花括号，再返回文本模式。文本中的 `{{`、`}}` 分别产生一个左、右花括号。空插值、未配对的括号和跨物理行的插值字符串均非法。每个表达式按出现顺序求值一次，通过 `Display` 产生文本。例如 `n = 3` 时 `f"{{n}} = {n + 1}"` 的值为 `"{n} = 4"`。

## 2. 关键字

Velo 的 51 个关键字拼写分为 **46 个保留关键字**和 **5 个上下文关键字**。词法分析器在扫描完整标识符后查表，故 `letdown` 仍是普通名字。`self` 与 `Self` 是不同的词。

### 2.1 保留关键字（46 个）

| 关键字 | 语义 |
| --- | --- |
| `let` | 初始化不可重新赋值的局部绑定。 |
| `var` | 初始化可重新赋值的局部绑定，也修饰独占借用。 |
| `const` | 声明编译期可求值的具名常量。 |
| `static` | 声明具有程序寿命、仅初始化一次的只读存储。 |
| `if` | 在条件成立时执行条件分支，也用于模式守卫。 |
| `elif` | 前面分支均未命中时继续检查条件。 |
| `else` | 执行条件链的最终兜底分支。 |
| `match` | 将一次求值的结果按顺序与分支模式匹配。 |
| `for` | 逐项迭代，也在 trait 实现中指定目标类型。 |
| `in` | 分隔循环模式与可迭代对象。 |
| `while` | 每轮开始前检查布尔条件。 |
| `loop` | 无条件重复执行块。 |
| `break` | 退出最近一层循环。 |
| `continue` | 跳到最近一层循环的下一轮。 |
| `return` | 结束当前函数，可携带返回值。 |
| `defer` | 注册退出当前词法块时执行的动作。 |
| `fn` | 引入函数、方法签名或函数类型。 |
| `await` | 挂起当前异步计算并取得等待结果。 |
| `spawn` | 调度独立任务并取得任务句柄。 |
| `yield` | 产生生成器的下一项，保留恢复位置。 |
| `lambda` | 构造表达式体的匿名函数。 |
| `struct` | 定义具名值类型及字段。 |
| `class` | 定义具有对象身份的 ARC 引用类型。 |
| `enum` | 定义由若干变体组成的值类型。 |
| `trait` | 声明一组静态接口约束。 |
| `impl` | 为类型定义固有方法或实现 trait。 |
| `type` | 定义透明类型别名。 |
| `self` | 表示当前方法的接收者值。 |
| `Self` | 表示当前实现或 trait 的接收者类型。 |
| `super` | 在路径起点引用直接父模块。 |
| `import` | 导入模块或选定名称。 |
| `from` | 指定选择性导入的来源。 |
| `pub` | 导出可由模块外访问的声明。 |
| `mod` | 在当前模块中声明子模块。 |
| `try` | 建立局部错误传播边界。 |
| `raise` | 显式将错误转交最近的匹配处理器或返回边界。 |
| `unsafe` | 标明需要程序员保证额外安全条件的词法块。 |
| `ref` | 借用位置而不取得所有权。 |
| `move` | 转移绑定的所有权或按转移方式捕获闭包环境。 |
| `true` | 布尔真值。 |
| `false` | 布尔假值。 |
| `none` | `Option[T]` 的缺失变体。 |
| `and` | 短路逻辑与。 |
| `or` | 短路逻辑或。 |
| `not` | 布尔取反。 |
| `is` | 检查两个同类型 ARC 引用是否指向同一对象。 |

### 2.2 上下文关键字（5 个）

这些词在词法层均为 `IDENT`。解析器只在下列位置将它们按关键字解释。其他位置可以使用 `let case = 1` 等普通绑定。

| 关键字 | 位置与语义 |
| --- | --- |
| `case` | 在 `match` 的分支起点引入模式与可选守卫。 |
| `async` | 在函数或方法声明的 `fn` 之前声明异步执行。 |
| `where` | 在已完整的声明头之后引入泛型约束。 |
| `as` | 在导入项之后指定本地别名。 |
| `catch` | 在 `try` 块或同一组处理器之后引入错误模式及处理块，须与 `try` 对齐。 |

## 3. 模块、声明与类型文法

### 3.1 编译单元与导入

```ebnf
program     = { item | statement } EOF ;
item        = import_decl NEWLINE | ["pub"] declaration | impl_decl
            | "@" "test" NEWLINE ["pub"] function
            | "@" "extern" "(" STRING ")" NEWLINE ["pub"] signature NEWLINE ;
import_decl = "import" path [alias]
            | "from" path "import" imported { "," imported } ;
imported    = IDENT [alias] ;
alias       = "as" IDENT ;
path        = (IDENT | "super") { "." IDENT } ;
declaration = "mod" IDENT NEWLINE | global NEWLINE | type_alias NEWLINE
            | function | record | enumeration | trait_decl ;
global      = ("const" | "static") IDENT ":" ty "=" expr ;
type_alias  = "type" IDENT [generics] "=" ty ;
```

一个文件定义一个模块。包根文件声明 `mod math` 时，从同目录的 `math.vl` 加载子模块。对于非根模块 `a.vl`，其子模块 `b` 位于 `a/b.vl`。模块路径从包根或预定义的 `std` 起解析，也可由 `super` 锚定父模块。根模块不能使用 `super`。每个模块只加载一次，同一文件不能以不同模块身份重复声明。

`import std.math as math` 绑定模块，省略别名时绑定末段名称。`from std.math import sqrt as root` 仅引入 `root`。声明默认对所在模块私有。公开成员须通过可见的声明路径访问，导入不会自动再次导出。同一作用域中不得定义两个同名实体。内部块可遮蔽外层名称，局部绑定自初始化表达式结束后才可见。

`const` 初始化器仅允许字面量、其他常量以及无副作用且可静态求值的内建运算。`static` 初始化器也必须是常量表达式，存储位置在入口执行前建立并保持唯一。循环依赖是编译错误。

可执行包有一个无参、非泛型、同步且返回 `Unit` 的入口。可以显式定义 `fn main()`，也可以在 `.vl` 顶层写可执行语句。解析器把这些语句按源码顺序归入隐式 `main`，保留原始位置。导入、类型、函数、`const` 和 `static` 仍在模块作用域，脚本局部变量只在入口内可见。条件编译裁剪后同时存在显式入口和脚本语句会报错。仅含声明的文件不生成入口，`.vlh` 不接受脚本语句。

`@test` 标记同步无参、非泛型且返回 `Unit` 的测试函数，测试包无需定义 `main`。`@extern("符号名")` 仅供随编译器发布的标准库使用，签名须对应运行时登记的原语。两种属性均独占一行。使用 `std.async.spawn` 时，`spawn` 也可出现在点号之后及选择性导入中。

### 3.2 类型、参数与约束

```ebnf
ty          = named_type | "fn" "(" [param_types] ")" "->" ty ;
named_type  = (path | "Self") [type_args] ;
type_args   = "[" types "]" ;
types       = ty { "," ty } ;
param_types = param_type { "," param_type } ;
param_type  = [borrow] ty ;
borrow      = "ref" ["var"] ;
generics    = "[" IDENT { "," IDENT } "]" ;
bounds      = "where" bound { "," bound } ;
bound       = IDENT ":" named_type { "+" named_type } ;
signature   = ["async"] "fn" IDENT [generics] "(" [params] ")"
              ["->" ty] [bounds] ;
params      = (receiver | param) { "," param } ;
receiver    = [borrow] "self" ;
param       = [borrow] IDENT ":" ty ;
function    = signature block ;
```

类型参数列表引入新名字，类型实参列表代入具体类型。`Vec[T]`、`Map[K, V]`、`Map[String, Vec[Int]]` 均使用方括号，可逐层嵌套。尖括号用于比较。类型参数不能重名，实参数量必须与形参数量相等。约束项左边须为当前可见的类型参数，右边须为 trait，`+` 表示所有约束同时成立。

`fn(ref String, Int) -> Bool` 表示两个参数的函数类型。只有方法的第一个参数可为接收者。`self` 按值接收，`ref self` 只读，`ref var self` 独占可写。点调用 `x.f(a)` 从 `x` 的静态类型选择唯一可见方法，并按接收者声明自动传值或借用。没有接收者的方法通过类型名调用。`Self` 仅在 trait 与实现的类型上下文中可用。

### 3.3 具名类型与实现

```ebnf
record      = ("struct" | "class") IDENT [generics] [bounds] ":"
              NEWLINE INDENT field { field } DEDENT ;
field       = ["pub"] IDENT ":" ty NEWLINE ;
enumeration = "enum" IDENT [generics] [bounds] ":"
              NEWLINE INDENT variant { variant } DEDENT ;
variant     = IDENT ["(" types ")"] NEWLINE ;
trait_decl  = "trait" IDENT [generics] [bounds] ":"
              NEWLINE INDENT requirement { requirement } DEDENT ;
requirement = signature NEWLINE ;
impl_decl   = "impl" [generics] named_type ["for" named_type] [bounds] ":"
              NEWLINE INDENT method { method } DEDENT ;
method      = ["pub"] function ;
```

结构体和类使用类型名按字段声明顺序构造，所有字段必须可见且各传一次。枚举以 `Type.Variant(args)` 构造，无载荷时省略括号。枚举变体和 trait 要求随所属声明公开。`impl T` 定义固有方法，`impl Trait for T` 提供接口的完整实现，其中接口方法的可见性由 trait 决定。实现体须位于声明目标类型或声明 trait 的包内。

```velo
struct Pair[K, V]:
    key: K
    value: V

trait Size:
    fn size(ref self) -> Int

impl[K, V] Size for Pair[K, V]:
    fn size(ref self) -> Int:
        return 2

fn identity[T](x: T) -> T:
    return x
```

## 4. 语句与控制流

### 4.1 块和语句

```ebnf
block       = ":" NEWLINE INDENT statement { statement } DEDENT ;
statement   = simple NEWLINE | conditional | match_stmt | iteration
            | try_stmt | "defer" block | "unsafe" block ;
simple      = binding | parallel | "return" [expr] | "break" | "continue"
            | "yield" expr | "raise" expr | expr ["=" expr] ;
binding     = ("let" | "var") IDENT [":" ty] "=" expr ;
parallel    = ["let" | "var"] expr "," expr { "," expr } "=" expr { "," expr } ;
conditional = "if" expr block { "elif" expr block } ["else" block] ;
iteration   = "while" expr block | "loop" block
            | "for" pattern "in" expr block ;
match_stmt  = "match" expr ":" NEWLINE INDENT arm { arm } DEDENT ;
arm         = "case" pattern ["if" expr] block ;
pattern     = "_" | literal | IDENT | constructor ;
constructor = path "(" pattern { "," pattern } ")"
            | (IDENT | "super") "." IDENT { "." IDENT } ;
try_stmt    = "try" block handler { handler } ;
handler     = "catch" pattern block ;
```

一条简单语句占一个逻辑行。首次给未绑定的局部名字赋值会建立不可变绑定。再次赋值要求可写位置，例如 `var` 绑定、可写字段或可写索引。赋值没有表达式值，禁止链式赋值。用表达式作语句时丢弃正常结果。`return` 省略值仅适用于 `Unit` 或生成器结束。 并行赋值先求值右侧。元组解包在编译期检查项数，单个动态向量解包在写入前检查长度是否恰好等于目标数。

`if`、`elif`、`while` 和守卫要求 `Bool`。条件自上而下测试，只执行第一条为真的分支。`for` 对右侧只求值一次，依次取得迭代器的 `Some(item)`，直到 `none`。向量和切片按索引递增遍历。循环模式必须能匹配每一项。`continue` 在 `while` 中重新检查条件，在 `for` 中取下一项，在 `loop` 中重启循环。`break` 和 `continue` 不可跨函数边界。

### 4.2 模式与块退出

`match` 的目标求值一次。`_` 忽略值，裸名字创建只在当前分支可见的不可变绑定，字面量按值匹配，构造器递归匹配变体和载荷。自定义无载荷变体在模式中使用限定名，如 `Color.Red`。预导入的 `none` 直接按字面量匹配。同一模式不能重复绑定名字。守卫仅在模式成功后求值。第一条成功且守卫为真的分支执行后即结束匹配。编译器必须证明不带守卫的分支覆盖全部可能值，否则要求补足模式或使用 `case _:`。不可达的分支是错误。

```velo
fn describe(value: Option[Int]) -> String:
    match value:
        case Some(n) if n > 0:
            return f"positive {n}"
        case Some(_):
            return "non-positive"
        case none:
            return "missing"
```

执行到 `defer` 时登记块，登记动作捕获当前可见的局部位置，退出时读取其最终值。正常结束、`return`、`break`、`continue` 和错误传播均触发所退出各块的延迟动作，先内层后外层，同层后登记先执行。返回值先求值再清理。延迟动作不得向外转移控制、传播错误或挂起，所引用的位置在执行时必须仍有效。陷阱终止不保证清理。

`unsafe` 只允许在其词法范围内调用标为需要额外安全保证的底层原语，调用者负责满足该原语规定的地址、寿命和别名条件。类型、可见性与普通表达式的检查仍然有效。安全代码不得依赖未声明的底层布局。

## 5. 表达式与运算符

### 5.1 优先级文法

以下各层从低到高给出结合关系。重复项按左结合折叠，前缀运算按右结合，后缀按书写顺序处理。赋值只出现在语句中。

```ebnf
expr        = lambda_expr | pipeline ;
lambda_expr = ["move"] ("lambda" "(" [lambda_args] ")" | IDENT | "(" [lambda_args] ")") "=>" expr ;
lambda_args = lambda_arg { "," lambda_arg } ;
lambda_arg  = IDENT [":" ty] ;
pipeline    = coalesce { "|>" stage } ;
coalesce    = logic_or [ "??" coalesce ] ;
stage       = path [type_args] [arguments] ["?"] ;
logic_or    = logic_and { "or" logic_and } ;
logic_and   = negation { "and" negation } ;
negation    = "not" negation | comparison ;
comparison  = sum { cmp_op sum } ;
cmp_op      = "==" | "!=" | "<" | "<=" | ">" | ">=" | "is" | ["not"] "in" ;
sum         = product { ("+" | "-") product } ;
product     = unary { ("*" | "/" | "%") unary } ;
unary       = ("+" | "-" | "await" | "spawn") unary | "move" IDENT | postfix ;
postfix     = primary { suffix } ;
suffix      = "." IDENT | "?." IDENT | arguments | type_args arguments | subscript | "?" ;
arguments   = "(" [argument { "," argument }] ")" ;
argument    = [IDENT (":" | "=")] [borrow] expr ;
subscript   = "[" (expr | [expr] ":" [expr]) "]" ;
primary     = literal | f_string | IDENT | "self" | "super" "." IDENT
            | "(" [expr] ")" | "[" [expr { "," expr }] "]" ;
literal     = INTEGER | FLOAT | CHAR | STRING | RAW_STRING | MULTILINE
            | "true" | "false" | "none" ;
```

`()` 表示 `Unit`，`(expr)` 表示分组。`[a, b]` 构造元素同型的 `Vec[T]`。调用实参从左到右按形参位置匹配，数量与借用方式必须一致。借用实参的表达式必须指向有效的存储位置。`move` 直接作用于绑定，若要访问转移后的结果须显式分组。

类型位置的方括号只表示类型实参。表达式位置的 `f[T](x)` 若方括号内容可解析为类型列表、紧跟调用且 `f` 解析为泛型函数、方法或类型构造器，则表示显式实例化。其余按索引后调用解释。`a[i](x)` 在 `a` 为向量时调用第 `i` 项，`(a[i])(x)` 可强制此解释。解析器可以保留两种候选直至名字解析完成。含顶层冒号的下标始终是切片。`a < b` 和 `a > b` 始终是比较。

### 5.2 运算与求值

- 除短路和传播外，操作数按源码顺序求值一次。`and` 在左侧为假时跳过右侧，`or` 在左侧为真时跳过右侧，两者返回 `Bool`。`not a == b` 等价于 `not (a == b)`。
- 算术要求同一数值类型。前缀负号限于 `Int` 和 `Float`。整数除法向零截断，余数与被除数同号或为零。`%` 仅接受整数。两个 `String` 使用 `+` 时产生连接后的新文本。
- `==` 和 `!=` 对可比较的同型值按值判断，字符串按标量序列比较，浮点数遵循 IEEE 754 的 NaN 规则。`is` 对同型 ARC 引用检查对象身份。顺序比较适用于同型数值、字符和字符串，文本按标量字典序。
- v5 支持链式比较。从左到右比较相邻操作数，中间表达式只求值一次，任一比较失败就跳过剩余表达式。显式括号可以将子比较固定为独立的布尔值。
- `in` 和 `not in` 与其他比较同级。对于 `Map` 检查键，对于 `Set` 检查成员，二者使用哈希查表。对于 `Vec`、`Slice` 和定长数组依次比较，首个匹配即停止。对于字符串检查子串。`not in` 只反转当前成员判定结果。
- v5 的 `?.` 在 `Option` 上按字段安全访问。遇到 `none` 时跳过后续字段并得到 `none`，已有可选字段不再额外包装一层。`??` 右结合，优先级低于 `or`、高于管道，仅在左侧为空时求值右侧默认值。方法调用前或 `Result` 上的 `?` 保留原有传播语义。参见[分支、成员与可选值测试](../examples/phase42/syntax.vl)。
- `lambda (x: Int) => x + 1` 的结果类型来自表达式体。默认按值捕获自由变量在创建时的值，`move lambda` 转移这些绑定。捕获的借用受第 8 节限制。形参和闭包捕获须能静态确定类型。

### 5.3 下标与切片

向量和切片从 0 开始以 `Int` 索引。对长度为 `n` 的序列，`a[i]` 要求 `0 ≤ i < n`。`a[l:r]` 取左闭右开范围，依次求值 `a`、`l`、`r`，缺省左端为 0，缺省右端为 `n`。要求 `0 ≤ l ≤ r ≤ n`，不做负数折算或越界截断。`a[:0]` 为空，`a[:]` 覆盖全部，`a[1:]` 略过第一项。

向量或切片再切片得到只读 `Slice[T]`，不复制元素。对 `String` 切片时边界为 UTF-8 字节偏移，必须落在标量边界上，结果为拥有所有权的 `String`。字符串不支持单下标，按字符遍历使用 `std.text.chars`。范围或边界错误在常量求值时诊断，运行时触发陷阱。`Map[K, V]` 的单下标接受 `K` 并返回 `Option[V]`，缺键为 `none`，不支持切片。写入向量下标必须满足独占访问要求。

### 5.4 管道与后缀传播

`|>` 将左侧结果作为右侧调用的第一个按值实参。`x |> f |> g(a)` 等价于 `g(f(x), a)`，`x |> f()` 等价于 `f(x)`。一段管道先完成上一段求值，再依次求值该段的额外实参并调用目标。管道不自动解包容器。 单参数箭头闭包可省略参数列表括号，参数类型从目标函数签名推导。多参数或带类型的参数列表须加括号。

后缀 `?` 在当前点拆开成功值或提前传播失败。它可用于普通调用、管道阶段和其他产生相应容器的表达式。

| 操作数 | 成功路径 | 提前退出路径 |
| --- | --- | --- |
| `Result[T, E]` | `Ok(v)?` 产生 `T` 类型的 `v` | `Err(e)?` 按 `raise e` 处理。 |
| `Option[T]` | `Some(v)?` 产生 `T` 类型的 `v` | `none?` 直接让最近的函数返回 `none`，不经过 `catch`。 |

`?` 不改变成功值的类型。传播 `none` 要求所在函数返回 `Option[U]`。传播 `Err(e)` 必须有可处理 `E` 的局部边界，或函数返回 `Result[U, E]`。`U` 可与 `T` 不同。禁止在这两种容器间隐式转换。失败后不得执行管道后续阶段或尚未求值的实参。

例如，下面两个函数对同一输入具有相同的调用次序和错误行为。

```velo
from std.fs import read_text
from std.text import byte_len

fn file_size(name: String) -> Result[Int, String]:
    let text = name |> read_text()?
    return Ok(byte_len(ref text))

fn file_size_direct(name: String) -> Result[Int, String]:
    let text = read_text(name)?
    return Ok(byte_len(ref text))
```

## 6. 错误边界、异步执行与生成器

### 6.1 错误处理

`raise e` 先求出错误值，随后沿当前函数的词法嵌套由内向外查找包围它的 `try`。同一 `try` 的 `catch` 按书写顺序用第 4 节的模式匹配错误，命中后执行对应块，正常结束则继续执行整组分支后的语句。没有命中时继续向外传播。处理器内再次传播的错误由外层处理。每条可能的传播路径都须在编译时证明有合法去向。退出作用域时执行 `defer`。

同一 `try` 中抵达处理器的错误必须具有同一静态类型。没有局部处理器时，`raise e` 等价于 `return Err(e)`，错误类型必须与返回声明一致。调用返回 `Result` 的函数本身只产生一个值，只有显式传播才会进入处理器。直接 `return Err(e)` 绕过本函数的 `catch`。程序陷阱和编译诊断不能被 `catch` 捕获。

```velo
fn print_file(name: String):
    try:
        let text = read_text(path(name))?
        print(text)
    catch err:
        print(f"read failed: {err}")
```

此例沿用第 5.4 节的导入，`Error` 实现 `Display`。

### 6.2 异步与任务

`async fn f() -> T` 被调用时按常规顺序求值实参，返回一个尚未运行的 `Future[T]`。`await` 消费 `Future[T]` 或 `Task[T]`，在结果就绪前挂起当前异步函数，恢复后表达式的值为 `T`。`await` 只允许在异步函数体中。等待返回 `Result` 的异步操作后再传播，应写成 `(await f())?`。异步体内的 `return` 和 `?` 按声明的完成类型检查。

`spawn f()` 消费一个满足跨任务要求的 `Future[T]`，将其交给调度器并立即返回 `Task[T]`。同一计算只能消费一次。丢弃句柄不会取消已调度任务。任务完成先于等待者读取结果，独立任务之间不保证执行顺序。`main` 正常返回后运行时等待已调度任务结束。未调度的 Future 被丢弃时释放其捕获。

### 6.3 生成器

含 `yield` 的同步函数须声明返回 `Iterator[T]`。调用时建立迭代状态，首次取项才开始执行。`yield v` 要求 `v: T`，向调用者返回 `Some(v)` 并保留后续执行位置。恢复时从该语句之后继续，直到下一次挂起。无值 `return` 或自然结束产生 `none`，此后继续请求也为 `none`。挂起本身不退出块。丢弃未完成的迭代器时须执行已登记的清理动作。生成器不得使用 `await` 或返回带值的 `return`。

## 7. 类型系统与静态检查

### 7.1 类型及其取值

Velo 静态定型，区分值语义、共享所有权与临时借用。类型名称区分大小写。

| 类型 | 值域与语义 |
| --- | --- |
| `Bool` | 仅有 `true`、`false`。条件及逻辑运算要求 `Bool`，无隐式真值转换。 |
| `Int`、`UInt` | 分别为 64 位有符号整数和无符号整数，范围为 −2⁶³ 至 2⁶³−1、0 至 2⁶⁴−1。 |
| `Float` | IEEE 754 binary64，默认舍入到最近值，正好居中时取偶数。 |
| `Char` | 单个 Unicode 标量值，排除代理码位。 |
| `Unit` | 唯一值表示无有效载荷的正常完成，与 `none` 不同。 |
| `struct`、`enum` | 具名值类型。结构体包含所有字段，枚举包含一个变体及其载荷。 |
| `String`、`Vec[T]`、`Map[K, V]`、`class` 实例 | ARC 强引用，分别表示不可变 UTF-8 文本、动态数组、映射和具名对象。 |
| `Slice[T]` | 一段连续元素的只读借用，逻辑上由起始位置和元素数构成。 |

结构体、类、枚举和 trait 按声明身份区分。`type` 别名展开后与目标类型相同。泛型实例仅在构造器和各个实参均相同时相等。禁止循环别名以及没有间接层、因而大小无限的递归值类型。类不支持继承。`Option[T]` 和 `Result[T, E]` 是普通值枚举，分别用 `Some(x)` / `none` 和 `Ok(x)` / `Err(e)` 表示。引用本身不可为空。

整数运算结果超出值域，或整数除法、取余的除数为零，均为错误。常量求值时必须给出编译诊断，运行时则触发陷阱并终止程序。发布构建也不得静默回绕。浮点运算遵循 IEEE 754 语义。

### 7.2 标注与局部推导

1. 先收集声明签名，再逐个检查函数体。具名函数的普通形参必须标注类型，接收者由所属类型确定。允许省略返回标注时，其含义为返回 `Unit`。标准库公开接口另须满足第 9.1 节的显式标注要求。所有可达的正常出口必须符合声明的返回类型。字段、`const` 和 `static` 必须显式标注类型。
2. 局部 `let` 和 `var` 从初始化表达式推导。显式标注、赋值目标、调用形参和返回位置向表达式提供期望类型。首次绑定确定类型，后续赋值不得改变它。仅可读出所有到达路径均已初始化且尚未移走的值。
3. 整数字面量在期望整数类型中检查范围，无约束时取 `Int`。直接取负的整数字面量按取负后的数学值检查。浮点、字符和字符串字面量分别为 `Float`、`Char` 和 `String`。不隐式转换不同数值类型。
4. 每次调用为省略的泛型实参引入新的类型变量，按实参及期望返回类型逐层统一，再验证全部约束。lambda 的未标注形参从期望函数类型获得。同一函数内的后续使用可以补全尚未确定的类型实参。约束互相矛盾，或函数检查结束时仍有未定类型，均须报错并指出可添加标注的位置。推导不依赖其他函数体。

例如，`let n = 3` 推得 `Int`，`let n: UInt = 3` 取 `UInt`。`let value: Option[Int] = none` 合法，孤立的 `let value = none` 缺少元素类型。空向量字面量同样需要上下文确定元素类型。

类型别名 `i64`、`u64`、`f64`、`str`、`bool`、`char` 分别对应 `Int`、`UInt`、`Float`、`String`、`Bool`、`Char`。它们共享同一类型身份和单态化实例。下例中，`arr` 推得 `Vec[Int]`，`scores` 推得 `Map[String, Float]`。

```velo
fn collect():
    let arr = Vec.new()
    arr.push(42)
    let scores = Map.new()
    scores.insert("velo", 1.5)
```

### 7.3 泛型、trait 与派发

泛型定义只能使用其约束保证的操作。例如，`pub fn show[T](x: T) -> String where T: Display` 要求实参类型实现 `Display`。`show[Int](1)` 显式指定类型，`show(1)` 推导出相同的类型。实现的每个方法必须匹配 trait 签名，包括替换 `Self` 后的参数类型、借用方式和返回类型。对于相同的 trait 实例和目标类型，整个程序至多有一个匹配的实现。缺失实现或实现重叠都是编译错误。

编译器对可达的具体类型组合单态化，在编译期选定实现。一般点调用优先选择固有方法，否则必须有唯一可用的 trait 方法。泛型定义通过 `where` 约束选定的 trait 方法在实例化后仍绑定该 trait 的实现。返回位置的 `Iterator[T]` 可隐藏由函数定义唯一确定的具体迭代器类型，所有正常返回路径必须给出同一实现。该约定不引入隐式装箱或虚表派发。

## 8. 内存模型与执行保证

### 8.1 所有权与释放

按值绑定、赋值和传参默认复制可复制的值。复制结构体或枚举时递归复制其有效字段，复制强引用时共享原对象并取得一份所有权。赋值先求出右侧的值，再替换目标并释放旧值。`move x` 转移该绑定持有的所有权，原绑定在重新初始化前不可读，已存在的其他强引用仍有效。

`Future[T]`、`Task[T]`、生成器状态及按值含有这些成员的复合值不可复制。对这类值进行按值绑定、传参、返回、`spawn` 或 `await` 时自动转移所有权。再次读取已转移的绑定是编译错误。不得从共享对象中直接移走字段。若闭包捕获不可复制的值，必须写 `move lambda`，闭包本身也不可复制。

每份强引用离开其有效期时释放一次。最后一份强引用释放时销毁对象并释放其持有的字段。局部所有者在作用域退出时按与声明相反的顺序释放，该作用域的 `defer` 在释放前逆序执行。ARC 不保证回收强引用环，互相持有的对象需要在最后一个外部所有者释放前显式断开环。

### 8.2 借用与别名

形参 `ref x: T` 在调用期间提供只读访问，`ref var x: T` 需要可写的存储位置并提供独占访问。显式实参分别写作 `ref x` 和 `ref var x`。借用不增加强引用计数。对同一存储区域可同时存在多个只读借用，独占借用期间只允许通过该借用访问。检查范围包括经别名可达的相同区域。无法证明访问互不冲突时，编译器必须拒绝有冲突风险的写入。

借用不得长于所有者。切片的借用持续到其最后一次使用，期间禁止写入被借用区域、移走所有者或使底层缓冲区重新分配。借用和包含借用的数据不得作为函数结果逃逸、存入堆或静态存储、由任务捕获，也不得跨越挂起点。由于异步函数和生成器会推迟执行，这两类函数不能接收借用参数、借用接收者或按值含借用的数据，构造其状态时也不得捕获借用。

### 8.3 逃逸、并发与优化

编译器按控制流跟踪值及其别名。返回给调用者、存入更长寿命的对象、被逃逸闭包捕获、传入无法证明不保留实参的调用，都视为可能逃逸。可能逃逸的所有者必须有足够长的存储寿命。能证明对象仅在当前调用内可见时，允许将分配移至栈上或拆成寄存器中的独立字段。优化失败不得改变合法程序的含义。

跨任务转移的值必须满足 `Send`，包括捕获、参数和传回的结果。不可变数据可共享，可变数据须转移独占所有权或通过提供同步保证的类型共享。跨线程共享的 ARC 计数更新必须是原子的。计数操作只保护对象寿命，不为对象字段的并发访问提供同步。

零开销抽象要求类型别名、静态约束及已解析的泛型调用不产生运行期类型查询。编译器可内联、消除成对的引用计数操作并复用等价机器码，但必须保留求值顺序、对象身份、可观察的释放顺序、错误传播和同步效果。容器扩容、实际共享、边界检查与任务调度仍可能产生运行期开销。

## 9. 标准库与公开 API

本节规定 Velo 标准库的模块边界和最低接口。阶段 1 确立源代码契约，后续实现须分别通过编译、运行和错误路径测试。

### 9.1 名称与签名

模块路径以 `std` 开头。模块外只能访问 `pub` 声明。例示签名省略函数体，编写普通函数定义时仍须按文法提供函数体。

- 原生类型名 `Int`、`UInt`、`Float`、`Char`、`Bool`、`Unit` 始终可见。预导入 `String`、`Vec`、`Map`、`Slice`、`Option`、`Some`、`Result`、`Ok`、`Err`、`Error`、`Iterator`、`Future`、`Task`、`Display`、`Eq`、`Hash` 和 `Send`。
- 默认提供 `print`、`println`、`input`、`input_int`、`input_float`、`input_ints`、`scan`、`len`、`sum`、`min`、`max`、`abs`、`sort`、`sorted`、`reversed`、`swap`、`range`、`enumerate`、`zip`、`map`、`filter`、`pow`、`gcd` 和 `lcm`。先解析局部、模块及显式导入的同名声明，再查找默认函数。其他模块成员可显式导入或使用限定名。详见 [Prelude 约定与用例](STAGE27_AUDIT.md#prelude-约定)。
- 函数名使用 `snake_case`，类型和 trait 名使用 `UpperCamelCase`，常量名使用 `UPPER_SNAKE_CASE`。公开函数须写明参数类型和返回类型，包括 `Unit`。泛型形参置于函数名之后，约束写在返回类型之后。公开接口不得暴露模块私有类型。
- 普通参数按值传递。传递 ARC 引用只共享对象，`move` 显式转移持有权。`ref` 只读借用，`ref var` 独占可写借用。函数不得把这两类借用保存到调用结束后仍可访问的对象中。
- 正常缺失用 `Option[T]`，可恢复的失败用 `Result[T, E]`。阶段 7 的系统接口以 `String` 返回错误消息，运行时内部保留结构化错误。异步函数签名中的返回类型表示等待完成后的值。

### 9.2 模块清单

下表包含语言设计中的预置模块和随编译器发布的标准库。随构建嵌入的模块、完整接口和验证脚本见[标准库索引](../stdlib/README.md)。完整路径、模块别名和选择性导入共享同一份源文件，每个标准库模块只解析一次。

| 模块 | 公开类型或函数签名 | 行为约定 |
| --- | --- | --- |
| `std.core` | `Eq`、`Hash`、`Send` | 相等的键必须产生相同的哈希值。`Send` 表示可跨任务转移。 |
| `std.option` | `Option[T]`、`pub fn is_some[T](ref value: Option[T]) -> Bool` | 仅 `Some(x)` 返回 `true`，`none` 表示缺失。 |
| `std.result` | `Result[T, E]`、`pub fn is_ok[T, E](ref value: Result[T, E]) -> Bool` | 仅 `Ok(x)` 返回 `true`，`Err(e)` 携带失败原因。 |
| `std.error` | `Error`、`ErrorKind`、`pub fn kind(ref error: Error) -> ErrorKind`、`pub fn message(ref error: Error) -> String` | 用 `kind` 判断错误类别，用 `message` 获取诊断文本。 |
| `std.fmt` | `Display`、`pub fn format[T](ref value: T) -> String where T: Display` | 与字符串插值使用同一显示规则，不添加换行。原生标量、`String` 和 `Error` 实现 `Display`。 |
| `std.text` | `String`、`pub fn byte_len(ref text: String) -> Int`、`pub fn chars(text: String) -> Iterator[Char]` | 长度按 UTF-8 字节计。`chars` 按 Unicode 标量值顺序迭代。 |
| `std.collections` | `Vec[T]`、`Map[K, V]`、`Slice[T]`、`Set[T]`、`PriorityQueue[T]`、`Deque[T]`、`Indexed[T]` | 向量支持映射、过滤、原地排序、反转与枚举。映射键和集合元素须满足 `Eq` 和 `Hash`。切片是只读借用视图。 |
| `std.iter` | `Iterator[T]`、`pub fn next[I, T](ref var items: I) -> Option[T] where I: Iterator[T]` | 按序取下一项。耗尽后再次调用仍返回 `none`。 |
| `std.math` | `PI`、`E`、`INF`、`Xoshiro256`、`pub fn pow_mod(base: Int, exponent: Int, modulus: Int) -> Int` | 三角函数以弧度为单位。快速模幂要求正模数与非负指数。 |
| `std.io` | `FastScanner`、`BufferedReader`、`BufferedWriter`、`pub fn read_line() -> Result[Option[String], String]` | `print` 和 `println` 换行，`write` 不换行。`read_line` 移除行尾 LF 或 CRLF，空行返回 `Ok(Some(""))`，无剩余数据时返回 `Ok(none)`。 |
| `std.str` | `pub fn split(text: String, separator: String) -> Vec[String]` | 支持模块函数及字符串方法。查找结果使用 UTF-8 字节偏移。 |
| `std.regex` | `pub fn compile(pattern: String) -> Result[Regex, String]` | 模式可复用，匹配失败可通过 `Option` 表示。 |
| `std.json` | `pub fn loads(source: String) -> Result[Json, String]`、`pub fn dumps[T](value: T) -> String where T: ToJson` | 动态值支持按键名和数组下标读取。 |
| `std.path` | `Path`、`pub fn path(text: String) -> Path`、`pub fn join(base: Path, child: String) -> Path` | 按目标平台的路径规则构造和拼接路径。若子路径为绝对路径则使用子路径，不访问文件系统。 |
| `std.fs` | `pub fn read_text(path: String) -> Result[String, String]` | 以 UTF-8 读取整个文件。另有二进制、逐行和目录接口。 |
| `std.os` | `pub fn getenv(name: String) -> Option[String]` | 支持环境变量、当前目录、进程和平台信息。 |
| `std.cli` | `pub fn args() -> Vec[String]`、`pub fn parse_args() -> Arguments` | 参数列表排除可执行文件名及编译器选项。 |
| `std.env` | `pub fn get(name: String) -> Result[Option[String], Error]` | 变量未定义返回 `Ok(none)`，值为空字符串时返回 `Ok(Some(""))`。 |
| `std.process` | `pub fn args() -> Result[Vec[String], Error]` | 按原顺序返回程序名之后的参数。不能无损转换为字符串时返回错误。 |
| `std.time` | `Instant`、`pub fn now() -> Instant`、`pub fn elapsed_ms(start: Instant) -> UInt` | 使用单调时钟计算经过的整毫秒数，向下取整。 |
| `std.task` | `Future[T]`、`Task[T]`、`pub async fn sleep_ms(duration: UInt) -> Unit` | 暂停当前任务至少指定的毫秒数，等待期间让出执行线程。 |
| `std.async` | `pub fn spawn[T](job: fn() -> T) -> Task[T]`、`pub fn join[T](task: Task[T]) -> T` | 提交线程池任务，等待时消费任务句柄。任务返回值和所有捕获须能跨线程传递。 |
| `std.sync` | `Mutex[T]`、`Channel[T]`、`pub fn channel[T](capacity: Int) -> Channel[T]` | 提供互斥更新和 FIFO 消息传递。容量为零表示无上限。 |
| `std.net` | `TcpStream`、`TcpListener`、`UdpSocket`、`pub fn connect(host: String, port: UInt) -> Result[TcpStream, String]` | 阻塞式套接字及明文 HTTP/1.x。远端端口须在 1 至 65535 之间。 |
| `std.crypto` | `pub fn sha256(text: String) -> String`、`pub fn base64_decode(encoded: String) -> Result[String, String]` | 散列使用小写十六进制。另有字节向量接口。 |
| `std.test` | `pub fn assert(condition: Bool) -> Unit`、`assert_eq`、`assert_near` | 条件为 `false` 时终止当前测试并报告调用栈，测试运行器继续执行其余测试。 |

### 9.3 运行时边界

公开模块的源文件位于 `stdlib/`，例如 `std.io` 对应 `stdlib/io.vl`。集合算法、格式化和错误封装优先用 Velo 表达。内存分配、ARC 计数、任务调度和系统调用通过编译器识别的内部原语绑定至纯 Rust 的 `velo-rt`。内部符号、内存布局与平台句柄不属于公开 API。JIT 与 AOT 必须提供相同的签名、所有权语义、返回值和失败行为。

### 9.4 集合的关联函数与方法

`Vec.new[T]()` 和 `Map.new[K, V]()` 创建空集合，可省略能推导出的类型实参。向量提供 `push(value: T) -> Unit` 与 `pop() -> Option[T]`。映射提供 `insert(key: K, value: V) -> Unit` 与 `get(key: K) -> Option[V]`。向量、切片与映射均提供 `len() -> Int`。

`let` 固定绑定本身。集合的 `push`、`pop`、`insert` 可以通过此绑定独占访问底层对象，禁止在只读借用或仍存活的切片上执行冲突写入。重新赋值、通过下标写入向量、传入显式 `ref var` 和调用自定义的 `ref var self` 方法均要求可写位置。

## 10. 诊断与阶段 7 验收

源码诊断必须有文件名、起始行号与列号、错误原因、源码上下文、对应范围的波浪线和可操作的修复建议。缺失记号至少标记一个位置。插值内的错误映射回原文件。多个诊断按文件与源位置稳定排序。语法恢复可在逻辑行末或与当前块匹配的 `DEDENT` 处继续，含错误的单元不得执行。

例如，调用未定义的 `prnt` 应标出调用名。

```text
bad.vl:2:5 错误：未定义的函数
  |     prnt("Hello")
  |     ~~~~
建议：使用 print 输出字符串
```

`velo_lexer::lex` 同时返回记号和诊断。插值依次产生起始标记、文本片段或由插值边界包围的表达式记号、结束标记。内部表达式沿用外层文件的字节位置。`velo_parser::parse_recovering` 返回包含有效声明和语句的部分模块及按位置排序的诊断，`parse` 在出错时返回第一条诊断，`parse_expression` 单独检查完整表达式。

`velo check` 加载根文件及其 `mod` 声明的子模块，检查词法、语法和静态语义。成功时可用 `--ast` 查看语法树，用 `--sema` 查看求值后的常量、具体类型、函数实例、静态调用目标和逃逸标记。终端默认使用中文，`--lang en` 选择英文，`--color always` 强制彩色输出。`velo-lsp` 为单文件发布语义诊断，涉及外部模块时仅发布词法和语法诊断。位置使用从零开始的 UTF-16 行内偏移。解析调用嵌套限制为 48 层，表达式树高度上限为 256，超出时报告诊断。

`velo_sema::analyze` 分析单个模块，`analyze_package` 接收合并的语法树及按起始字节排序的模块路径表。泛型定义先按约束检查，再根据具体调用生成去重的类型化函数体和字段布局。后端可使用实例的类型替换表、表达式类型表与直接调用表。只在诊断为空时使用分析结果生成代码。局部对象标为 `Stack` 表示允许后端考虑栈分配，未知调用、返回值和跨挂起点的对象保守处理。当前借用检查覆盖直接别名、参数借用方式与局部切片的最后使用，复杂别名和跨过程借用仍需后续分析。

`velo check --ir` 从显式或隐式入口开始，沿调用和函数地址引用降低具体实例，显示经过验证的 SSA。`velo run` 直接执行 JIT 代码，`velo build` 生成目标文件和静态链接运行时的独立程序。默认优化等级分别为 `-O0` 和 `-O2`。当前实现范围和原生调用约定见[原生后端](NATIVE.md)。原生异步与生成器的执行方式和适用范围见[阶段 27 核对记录](STAGE27_AUDIT.md)。

阶段 5 的 [运行时 ABI](../crates/velo-rt/RUNTIME.md) 统一规定 JIT 和 AOT 调用约定、句柄所有权与错误码。调用点可通过函数名、文件名和从 1 开始的行列号维护源码栈。可恢复错误在产生时保留该栈，任务等待者可取得工作线程的错误。不可恢复的 `velo_panic` 按从内到外的顺序打印调用帧并终止进程。原生示例使用同一份 Velo 源码分别验证 JIT 执行和 AOT 静态链接。

在配置好 Rust 工具链的工作区根目录运行以下命令。

```sh
cargo check --workspace
cargo test -p velo-lexer -p velo-parser
cargo test -p velo-sema
cargo test -p velo-rt
cargo test -p velo-ir -p velo-codegen
cargo test -p velo-cli --test stdlib
cargo run -p velo-cli -- test examples/stdlib_tests/test.vl
cargo run -p velo-cli -- check --ir -O2 examples/stage6/match.vl
cargo run -p velo-cli -- run examples/stage6/fibonacci.vl
cargo run -p velo-cli -- build examples/stage6/sort.vl -O3 -o target/velo-sort.exe
cargo run -p velo-codegen --example runtime
cargo test --workspace
cargo run -p velo-cli -- check examples/frontend.vl
cargo run -p velo-cli -- check --sema examples/semantics.vl
cargo run -p velo-cli -- run examples/constants.vl
cargo run -p velo-cli -- run examples/strings.vl
cargo run -p velo-cli -- run examples/hello.vl
```

最后一条命令应在标准输出写出 `Hello, Velo!` 并换行。第 3 至 9 节中的代码用于说明正式文法与语义，解析器测试逐段检查这些示例的语法。
