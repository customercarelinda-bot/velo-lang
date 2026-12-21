# Velo v4.0 完整学习步骤

从两行加法开始，最后做一个既能独立运行、又能放进网页的计分器。全书有 **8 步、39 个可运行示例，其中 16 个是练习参考答案**。每一步先猜结果，再把代码放进一个新的文件运行，最后改一个条件，看结果是否仍符合预期。

第一次编程可以从第 1 步顺序读。做算法题的读者可以先完成第 2、3 步再跳到第 6 步。准备交付应用时，先按第 8 步做出带测试数据的可执行文件，再按第 7 步定位值得优化的部分。

| 步骤 | 这一步要做出的东西 | 过关标志 |
| --- | --- | --- |
| 1 | 两数相加的脚本 | 能区分源码、标准输入、标准输出 |
| 2 | 分数统计器 | 能解释哪些值会变、哪些名字不能重新赋值 |
| 3 | 名单查询和筛选 | 能区分 0 分和没有记录 |
| 4 | 可复用的计价模块 | 能让一个头文件和两个源文件一起工作 |
| 5 | 有类型的计分规则 | 能让编译器检查变体、方法和泛型约束 |
| 6 | 区间计分与队伍合并 | 能用多组样例找出边界错误 |
| 7 | 区域内存、并行计算与性能分析 | 能用结果和生成产物验证一次优化 |
| 8 | 原生程序、浏览器版本和 API 文档 | 同一份源码在两种目标上给出同一答案 |

**阅读约定**　每个标为 `velo` 的代码块都是一个独立入口。除第 4 步的三文件示例外，不需要前面写过的文件。只复制程序，把“输入”框中的内容交给运行中的程序。“输出”框是程序的标准输出，不含工具栏、命令提示符、编译日志、计时或你敲入的文字。练习答案放在题目下方，建议先自己写一遍。

**版本口径**　本教程按 Velo Studio 4.1.0 和本仓库 v4 开发源码编写。随包的编译器目前仍显示 `velo 3.0.0`。终端里碰巧也叫 `velo` 的旧版本不一定能运行这些例子。教程所述 Studio 快捷键以 Windows 版为准。

## 第 1 步　安装 Studio，写出第一份脚本

### 安装后，用 30 秒看到第一行输出

1. 在 Velo 官网下载 Windows x64 [安装包 VeloStudio-Setup-4.1.0-x64.exe](../dist/VeloStudio-Setup-4.1.0-x64.exe)，核对下载页上的 SHA-256。双击安装。文件关联可选，已经用其他编辑器打开 `.vl` 的同学可以保留原设置。
2. 启动 Velo Studio。按 `Ctrl+N`，或选择“文件 → 新建空白脚本”。看到启动示例时也可以直接新建标签页。
3. 在代码区写下这一行。按 `Ctrl+S` 保存为 `hello.vl`，选一个自己有写权限的目录。工具栏选择 **JIT 秒运行**，按 **F11**。笔记本若把功能键映射给了音量或亮度，试试 `Fn+F11` 或点“编译并运行”。

<!-- verify: s1-hello -->

```velo
println("你好，Velo！")
```

**输出**

```text
你好，Velo！
```

`println` 把括号里的值写到控制台，随后换行。半角双引号标出字符串，里面可以写中文，外面的括号和引号要用英文输入法。控制台显示退出码 0 说明程序正常结束。

### 两行完成 A+B

另存为 `add.vl`。按 F11 后，程序在等你输入。在 **底部控制台的输入框** 一次敲入同一行的两个整数，按 Enter。

<!-- verify: s1-sum -->

```velo
a, b = input_ints()
println(a + b)
```

**输入**

```text
19 23
```

**输出**

```text
42
```

`input_ints()` 读取一整行，以空白分隔并解析整数。左边有两个名字，要求这一行恰有两个整数。`a + b` 先计算，`println` 再显示结果。把输入换成 `-2 2`，先想一想两个数的符号是否会影响读取。

| 操作 | 适用场景 |
| --- | --- |
| F9 | JIT 模式只检查源码。其他模式按当前目标构建 |
| F10 | 运行当前程序。原生模式能复用本次会话中符合条件的产物 |
| F11 | 编译并运行当前文件。JIT 的编译包含在运行过程中 |
| Ctrl+Shift+F | 用随包的格式化器统一排版 |
| F5 | 启动调试，暂停后继续。可先点行号旁的断点栏 |
| Shift+F5 | 停止当前任务，例如输入一直没有读完时 |

出错先看“问题”面板的第一条，点击跳到对应源码。空白脚本本身不会打印内容。若用“导出 Wasm”模式，F11 会生成网页产物，改回 JIT 才能在 Studio 控制台直接看结果。

### 练习 1　做一张名字卡

读入整行姓名，输出一句带姓名的问候。思考这里读的是整数还是文本。

**参考答案**

<!-- verify: s1-q1 -->

```velo
name = input()
println(f"你好，{name}！")
```

**输入**

```text
林夏
```

**输出**

```text
你好，林夏！
```

`input()` 得到一行字符串。引号前的 `f` 开启插值，`{name}` 会被换成变量的内容。

### 练习 2　计算地毯面积

同一行给出长和宽两个正整数，输出面积。不要输出提示词或单位，方便以后用程序对拍。

**参考答案**

<!-- verify: s1-q2 -->

```velo
width, height = input_ints()
println(width * height)
```

**输入**

```text
5 7
```

**输出**

```text
35
```

## 第 2 步　给数据命名，控制变化

### 类型说明一个值能做什么

给一支队伍加分。先判断下面哪些量会被更新，再看对应的声明。

<!-- verify: s2-types -->

```velo
let name: String = "蓝队"
let base: Int = 80
var bonus = 2
bonus = bonus + 3
score = base + bonus
let ratio: Float = 0.5
let passed: Bool = score >= 60
println(name, score, passed)
println(ratio + 1.0)
```

**输出**

```text
蓝队 85 true
1.5
```

| 写法 | 含义 | 本例 |
| --- | --- | --- |
| `let` | 绑定后不能把这个名字重新赋给另一个值 | `base` 始终为 80 |
| `var` | 可以重新赋值，类型仍要一致 | `bonus` 从 2 变成 5 |
| 局部首次赋值 | 自动推断类型并建立不可重新赋值的绑定 | `score` 推断为 `Int` |
| `: 类型` | 显式标注，声明变量时放在 `let` 或 `var` 后的名字旁 | `ratio` 是 `Float` |

`Int` 是 64 位有符号整数，`Float` 是双精度浮点数，`Bool` 有 `true` 和 `false` 两个值，`String` 保存 UTF-8 文本。标识符用英文字母、数字和下划线，数字不能放在开头，大小写有区别。变量名不要占用 `if`、`return` 等保留字。

### 为什么交换不会丢值

<!-- verify: s2-swap -->

```velo
var a = 9
var b = 4
a, b = b, a
println(a, b)
swap(a, b)
println(a, b)
```

**输出**

```text
4 9
9 4
```

多元赋值先读完右侧的旧值，再写左侧。第一轮交换后 `a` 是 4，`b` 是 9。`swap` 在原位置再交换一次。交换需要写回两边，所以两个名字都用 `var`。

### 零导入的常用工具

Prelude 是编译器默认带入的常用名字。先试以数组为输入的统计，再试以单个数字为输入的运算。

<!-- verify: s2-prelude -->

```velo
scores = [8, -2, 3, 3]
println(len(scores), sum(scores), min(scores), max(scores))
println(abs(-7), pow(2, 5), gcd(24, 18), lcm(4, 6))
println(sorted(scores))
println(scores)
sort(scores)
println(scores[0], scores[3])
```

**输出**

```text
4 12 -2 8
7 32 6 12
[-2, 3, 3, 8]
[8, -2, 3, 3]
-2 8
```

- `len` 数元素，`sum` 求和，`min`、`max` 找极值。取极值前应保证有元素。
- `abs` 取绝对值，`pow` 求幂，`gcd` 和 `lcm` 分别求最大公约数、最小公倍数。
- `sorted` 给出新顺序，原序列仍保留。`sort` 原地改动容器。容器可以修改内容和名字能否重新绑定是两件事。
- 长度为 4 的序列从下标 0 数到 3。`scores[4]` 已越过末尾。

### 练习 1　去掉最高分和最低分

一行至少有三个整数。最高分和最低分各去掉一次，求剩余分数总和。用一条算式完成，不需要排序。

**参考答案**

<!-- verify: s2-q1 -->

```velo
xs = input_ints()
println(sum(xs) - min(xs) - max(xs))
```

**输入**

```text
4 9 7 7 1
```

**输出**

```text
18
```

这里去掉 9 和 1，剩下 4、7、7。即使最高分重复，减去的也只有一次。

### 练习 2　约分

输入正整数分子和分母，输出最简分数的分子和分母，中间留一个空格。

**参考答案**

<!-- verify: s2-q2 -->

```velo
a, b = input_ints()
g = gcd(a, b)
println(a / g, b / g)
```

**输入**

```text
18 24
```

**输出**

```text
3 4
```

两边都能被 `g` 整除，所以这里使用整数除法没有丢失余数。

## 第 3 步　让程序做选择、重复和查询

### 控制流靠缩进划分范围

每层使用四个空格。在 `if`、`for`、`while` 的条件后写冒号，缩回一层就离开上一个代码块。下面把负数当作无效记录，把大于 10 的数当作结束标记。

<!-- verify: s3-flow -->

```velo
scores = [0, -1, 8, 12, 5]
var total = 0
for x in scores:
    if x < 0:
        continue
    elif x > 10:
        break
    else:
        total = total + x
println(total)
while total > 0:
    total = total - 4
    println(total)
```

**输出**

```text
8
4
0
```

`continue` 只跳过本轮的负数，`break` 退出整个循环，所以 12 后面的 5 不参与求和。第二个循环每轮先减 4 再打印。写 `while` 时要能指出哪个量在向结束条件靠近。

### 字典推导式与模式匹配

一份名单可以有重复记录。这里约定同一个名字采用最后一次录入的分数。

<!-- verify: s3-map -->

```velo
pairs = [("A", 2), ("B", 7), ("A", 6)]
scores = {name: n for (name, n) in pairs}
for name in ["A", "C"]:
    match scores[name]:
        case Some(n):
            println(name, n)
        case none:
            println(name, "缺考")
```

**输出**

```text
A 6
C 缺考
```

`(name, n)` 将一对数据拆开。花括号中的 `name: n` 指定字典的键和值。按键取值有两种结果，`Some(n)` 表示找到了，`none` 表示缺失。把缺失直接写成 0 会混淆零分和缺考。

### 列表推导式和管道

<!-- verify: s3-pipe -->

```velo
nums = [-3, 4, 0, 2, -1]
positive = [x * x for x in nums if x > 0]
println(positive)
nums |> filter(x => x > 0) |> map(x => x * x) |> sorted |> println
println([i for i in 1..4])
println([i for i in 1..=4])
```

**输出**

```text
[16, 4]
[4, 16]
[1, 2, 3]
[1, 2, 3, 4]
```

方括号里的推导式把“保留正数”和“计算平方”写在一起。它保留输入顺序。第二行计算路径多了一次 `sorted`，因此结果变成升序。管道 `|>` 把左侧结果送入右侧函数的第一个参数，`x => x * x` 是接收一个值、返回其平方的短函数。

`1..4` 不取右端点。`1..=4` 取右端点。遍历下标时通常写 `0..len(xs)`，不要多访问一个元素。

### 练习 1　筛选并降序排列

读入一行整数，只保留严格大于零的值，按降序输出。重复值保留。

**参考答案**

<!-- verify: s3-q1 -->

```velo
nums = input_ints()
nums |> filter(x => x > 0) |> sorted |> reversed |> println
```

**输入**

```text
5 -1 2 0 5
```

**输出**

```text
[5, 5, 2]
```

### 练习 2　区别零分与缺考

名单只记录 A 得 0 分、B 得 7 分。按 A、B、C 的顺序查询，缺考输出 -1。

**参考答案**

<!-- verify: s3-q2 -->

```velo
pairs = [("A", 0), ("B", 7)]
table = {k: v for (k, v) in pairs}
for k in ["A", "B", "C"]:
    match table[k]:
        case Some(v):
            println(v)
        case none:
            println(-1)
```

**输出**

```text
0
7
-1
```

## 第 4 步　把重复逻辑写成函数

### 默认值和命名参数

<!-- verify: s4-fn -->

```velo
fn price(units: Int, unit_cost: Int = 3) -> Int:
    return units * unit_cost

println(price(5))
println(price(unit_cost: 4, units: 5))
```

**输出**

```text
15
20
```

函数签名从左往右依次给出名称、参数、返回类型。`price(5)` 使用默认单价 3。第二次按名字传参，即使调换书写顺序，单价和件数也不会弄反。定义默认值用等号，调用处给参数命名用冒号。

### 闭包怎样使用外面的值

<!-- verify: s4-closure -->

```velo
factor = 3
items = [1, 2, 3]
println(items |> map(x => x * factor))
println(items)
```

**输出**

```text
[3, 6, 9]
[1, 2, 3]
```

`x` 来自当前元素，`factor` 来自外层。这样的短函数称为闭包。`map` 得到新的结果序列，原来的 `items` 仍然可用。要是转换逻辑还要在别处调用，可以像 `price` 那样单独命名。

### 第一次分文件开发

新建一个空目录。按下列文件名保存三个文件，保持同级。头文件给出契约，实现文件定义计算方式，入口只负责调用。先保存前两个，再在 `main.vl` 标签中按 F11。不要把三个文件贴在一个编辑器标签里。

<!-- verify: s4-header -->

**文件 `cost.vlh`**

```vlh
fn subtotal(count: Int, price: Int) -> Int
```

**文件 `cost.vl`**

```vl
include "cost.vlh"

fn subtotal(count: Int, price: Int) -> Int:
    return count * price
```

**文件 `main.vl`**

```velo
include "cost.vlh"

fn main():
    println(subtotal(3, 14))
```

**输出**

```text
42
```

`include` 后的双引号表示从当前文件附近查找本地头文件。编译器依据同名的 `cost.vlh` 和 `cost.vl` 配对，签名要一致。若报重复定义或找不到实现，先检查实际扩展名，尤其是 `cost.vlh.txt`，再核对文件夹、函数名、参数和返回类型。

已安装命令行工具时，在该目录运行以下两条命令。`check` 只检查，`--pch-stats` 把头文件缓存统计写到标准错误，标准输出仍是 42。第一次可能需要建立缓存，第二次再看命中数。

```powershell
velo check main.vl
velo run main.vl --pch-stats
```

只装了 Studio 的读者可在它的安装目录找到 `resources\tools\velo.exe`。在 PowerShell 中先把这一路径加入当前终端的 PATH，或将命令中的 `velo` 换成 `& "实际安装目录\resources\tools\velo.exe"`。Studio 自己直接调用随包工具，不需要这一步。

### 练习 1　计算配送费

配送费按起步价加里程乘每公里单价计算。默认起步价 6，默认单价 2。计算 4 公里的默认价，再只把单价改为 3。

**参考答案**

<!-- verify: s4-q1 -->

```velo
fn fee(km: Int, base: Int = 6, rate: Int = 2) -> Int:
    return base + km * rate

println(fee(4))
println(fee(4, rate: 3))
```

**输出**

```text
14
18
```

### 练习 2　提取超过阈值的分数

把过滤逻辑封装为 `above`。它接收整数序列和一个阈值，只保留严格大于阈值的元素。

**参考答案**

<!-- verify: s4-q2 -->

```velo
fn above(scores: Vec[Int], limit: Int) -> Vec[Int]:
    return scores |> filter(x => x > limit)

println(above([2, 3, 5, 8], 3))
```

**输出**

```text
[5, 8]
```

这里的 `Vec[Int]` 表示整数向量。`scores` 在函数里只被读取。要在函数内原地修改传入的向量，需要在形参处写 `mut`。

## 第 5 步　为业务规则设计类型

### 结构体把数据和操作放在一起

把积分包成一个类型后，两个积分相加应该仍是积分。

<!-- verify: s5-struct -->

```velo
struct Points:
    value: Int

impl Points:
    fn __add__(self, other: Points) -> Points:
        return Points(self.value + other.value)

a = Points(12)
b = Points(30)
total = a + b
println(total.value)
```

**输出**

```text
42
```

`struct` 声明字段，`impl` 定义方法。`a + b` 会使用 `Points` 上的 `__add__`，其中 `self` 代表左操作数。这里返回一个新值，没有改动 `a` 和 `b`。

### 枚举表达互斥状态

<!-- verify: s5-enum -->

```velo
enum Attempt:
    Scored(Int)
    Absent

fn report(x: Attempt) -> String:
    match x:
        case Attempt.Scored(n):
            return f"得分 {n}"
        case Attempt.Absent:
            return "缺考"

println(report(Attempt.Scored(0)))
println(report(Attempt.Absent))
```

**输出**

```text
得分 0
缺考
```

有成绩时才需要一个整数。`Absent` 不带负载，不用约定某个神秘数字。这里每个变体都做了处理。增加“待复查”变体时，也要回到 `match` 补上对应处理。

### Trait 约定能力，泛型复用同一条规则

<!-- verify: s5-trait -->

```velo
trait Rated:
    fn points(ref self) -> Int

struct Round:
    count: Int

impl Rated for Round:
    fn points(ref self) -> Int:
        return self.count * 3

fn doubled[T](ref item: T) -> Int where T: Rated:
    return item.points() * 2

fn main():
    t = Round(7)
    println(doubled(ref t))
```

**输出**

```text
42
```

按以下顺序读这段程序。

1. `Rated` 要求实现者能返回一个整数分数。
2. `Round` 把每次完成折算成 3 分。7 次即 21 分。
3. `doubled[T]` 是泛型函数，`where T: Rated` 保证传来的类型有 `points` 方法。
4. `ref` 明确借用对象来读，`doubled` 再把 21 乘 2。这里保留显式借用，让方法签名和调用关系容易核对。

### 练习 1　同一结构装不同类型的数对

定义一个泛型数对，左右两项类型一致。分别构造字符串数对、整数数对，输出两个右值。

**参考答案**

<!-- verify: s5-q1 -->

```velo
struct Pair[T]:
    left: T
    right: T

fn main():
    p = Pair("east", "west")
    q = Pair(4, 5)
    println(p.right, q.right)
```

**输出**

```text
west 5
```

### 练习 2　让二维坐标逐分量相加

定义 `Point` 并重载加法。让 `(2, 3)` 和 `(-1, 5)` 相加，分别输出结果的横、纵坐标。

**参考答案**

<!-- verify: s5-q2 -->

```velo
struct Point:
    x: Int
    y: Int

impl Point:
    fn __add__(self, b: Point) -> Point:
        return Point(self.x + b.x, self.y + b.y)

p = Point(2, 3) + Point(-1, 5)
println(p.x, p.y)
```

**输出**

```text
1 8
```

## 第 6 步　算法题从快读到多组对拍

### 先约定输入的形状

第一段输入给出长度 `n`，接下来有 `n` 个整数，最后给出区间 `l r`。每个数都可以由空格或换行分隔。

<!-- verify: s6-scan -->

```velo
n = scan.i64()
values = scan.i64(n)
l, r = scan.i64(2)
println(sum(values[l:r]))
```

**输入**

```text
5
1 3 5 7 9
1 4
```

**输出**

```text
15
```

- `scan.i64()` 取一个整数。`scan.f64()` 取一个浮点数，`scan.str()` 取一个以空白分隔的词。
- `scan.i64(n)` 中的 `n` 是运行时读入的长度，结果是整数向量。`scan.i64(2)` 的 2 是写在源码里的固定数量，可以直接解包成两个整数。
- 区间 `[l, r)` 包含左端点，不含右端点。这里 `values[1:4]` 取到 3、5、7。做题前先确认题目使用的编号约定。把从 1 开始的闭区间 `[L, R]` 转成从 0 开始的半开区间，结果是 `[L - 1, R)`。
- 先写清数据范围。以下区间题要求 `n > 0`、`0 ≤ l ≤ r ≤ n`，所有计算结果均应能放入 `Int`。不要把未经检查的输入交给省略边界检查的构建。

### 线段树处理交错的更新和查询

有 `n` 个分数和 `q` 次操作。第 1 类操作给区间内每项加上 `delta`，格式为 `1 l r delta`。第 2 类操作询问区间和，格式为 `2 l r`。若每次都重新走完整个区间，最坏要访问约 `n × q` 个元素。

把下面的程序保存为 `tree.vl`。

<!-- verify: s6-tree -->

```velo
from std.algo import SegTree

n, q = scan.i64(2)
var tree = SegTree.new(scan.i64(n))
for _ in 0..q:
    op, l, r = scan.i64(3)
    if op == 1:
        tree.range_add(l, r, scan.i64())
    else:
        println(tree.range_sum(l, r))
```

**输入**

```text
4 3
1 2 3 4
2 0 4
1 1 3 4
2 0 3
```

**输出**

```text
10
14
```

手算一次。最初四项和为 10。更新 `[1, 3)` 后得到 1、6、7、4。最后一次查的是前三项，和为 14。线段树把区间拆成可复用的子区间，整段加法可以先记在节点上，等到访问更小区间时再传下去。建树需要 O(n) 时间，每次区间更新或查询需要 O(log n) 时间。

### 在 Studio 中跑两组样例

1. 打开 `tree.vl`，选“运行 → 试题样例与对拍”，或点击左侧烧瓶图标。把上一段的“输入”和“输出”分别放入第一组的“标准输入”和“期望输出”。
2. 点加号添加第二组。下表中 `↵` 表示真的换行，录入时不要键入箭头。这个例子检验单元素、负值和空区间。
3. 确认每组时间限制，例如 2000 ms，点“一键对拍”。面板按 `AOT --fast` 编译，再分组运行。这里只使用已经检查过下标的程序和可信样例。看每组耗时和峰值内存，确认两组均为 AC。
4. 故意把第一组的 14 改成 15，再对拍一次。确认 WA 后核对差异，最后改回 14。这个动作可以检查你的期望值是否真的参与比较。

| 第二组标准输入 | 第二组期望输出 |
| --- | --- |
| `1 4↵-3↵2 0 1↵1 0 1 5↵2 0 1↵2 0 0` | `-3↵2↵0` |

| 标记 | 优先检查 |
| --- | --- |
| AC | 当前样例一致。补测最小输入、重复值和边界，不能仅凭 AC 推断所有输入都正确 |
| WA | 检查第一个不同的字符或行。面板统一换行符并忽略末尾一个换行，额外空格仍会影响结果 |
| TLE | 检查死循环、读入数量和算法复杂度，再判断时间限制是否合理 |
| RE | 检查运行错误、异常与退出码 |
| CE | 检查编译信息，先处理第一处错误 |

### 并查集维护连通性

问两个人是否已经间接组队，只需要保存集合关系。`DSU` 把每个成员归到一个代表节点，合并时连接代表，查找时压缩路径。它不能替你找出图上的最短路线。

<!-- verify: s6-dsu -->

```velo
from std.algo import DSU

var group = DSU.new(5)
group.union(0, 1)
group.union(1, 3)
println(group.connected(0, 3))
println(group.connected(0, 2))
println(group.size(1), group.components())
```

**输出**

```text
true
false
3 3
```

0 与 3 通过 1 相连。集合分别为 {0, 1, 3}、{2}、{4}。第一个集合有 3 个成员，整个系统也恰好有 3 个集合。

### 练习 1　负倍数会怎样改变最值

数组初始为 2、4、1、3。将前三项乘以 -2，输出整个数组的最小值和最大值，再输出总和。

**参考答案**

<!-- verify: s6-q1 -->

```velo
from std.algo import SegTree

var tree = SegTree.new([2, 4, 1, 3])
tree.range_mul(0, 3, -2)
println(tree.range_min(0, 4), tree.range_max(0, 4))
println(tree.range_sum(0, 4))
```

**输出**

```text
-8 3
-11
```

更新后是 -4、-8、-2、3。负数乘法会交换受影响区间中最小值和最大值的相对角色。

### 练习 2　至少还要修几条路

输入 `n m`，后面有 `m` 条无向边，顶点编号为 0 到 `n - 1`，其中 `n ≥ 1`。允许任意两点新增一条边。至少还要多少条边才能连通全图？

**参考答案**

<!-- verify: s6-q2 -->

```velo
from std.algo import DSU

n, m = scan.i64(2)
var group = DSU.new(n)
for _ in 0..m:
    a, b = scan.i64(2)
    group.union(a, b)
println(group.components() - 1)
```

**输入**

```text
5 3
0 1
1 2
2 0
```

**输出**

```text
2
```

前三个节点已经构成一个环，另有两个孤立点。一条新边至多把集合数减少 1。依次连接不同集合就能达到这个下界。

## 第 7 步　先验证，再优化

性能问题先分成三类。分配和回收占时，考虑区域。大量相同的数值运算，试 SIMD 或 GPU。多个相互独立的任务，可以并发提交。任何一次修改都先与简单实现核对输出。下面每段放到不同目录，保存为 `main.vl`，命令在对应目录运行。

### 区域内存与零 ARC

在普通代码中，共享的堆对象可以靠自动引用计数管理。`@noarc` 要求编译器在这个作用域内检查所有权与借用，避免插入 ARC 引用计数。它不保证所有对象都在栈上，也不表示永远没有分配。

<!-- verify: s7-arena -->

```velo
@noarc
fn main():
    region arena:
        var dist = arena.alloc([0] * 4)
        for i in 1..4:
            dist[i] = dist[i - 1] + i
        println(dist[3])
```

**输出**

```text
6
```

四个距离依次是 0、1、3、6。`region arena:` 限定这批数据的存活范围。离开区域时整体回收，不要返回 `dist` 或保留指向其中元素的引用。需要把结果带出去时，先取出独立的标量。发生移动后不要再次使用原值，同一数据有可变借用时不要再创建并存的其他借用。

```powershell
velo build main.vl -O3 --emit-ir -o arena.exe
```

检查 `arena.after.ir` 中的 `main`。本例能看到 `velo_region_enter`、`velo_region_exit`，没有 `retain`、`release` 或对应的 ARC 调用。教程的附加检查会自动验证这一点。

### SIMD 计算点积，别丢掉最后一项

`f64x4` 表示四个双精度浮点通道。`load` 从指定下标开始读完整一组，乘法逐通道进行，`reduce_sum` 再把各通道相加。

<!-- verify: s7-simd -->

```velo
from std.simd import f64x4

fn main():
    a = [1.0, 2.0, 3.0, 4.0, 5.0]
    b = [5.0, 4.0, 3.0, 2.0, 1.0]
    x = f64x4.load(a, 0)
    y = f64x4.load(b, 0)
    dot = (x * y).reduce_sum() + a[4] * b[4]
    println(dot)
```

**输出**

```text
35
```

前四项的乘积之和为 30，还剩 `5 × 1`。一般长度应只在剩余元素至少有四个时加载，余下部分逐项处理。对浮点结果应留出误差容限，下面的 GPU 例子演示了比较方法。

### 用 spawn 并发计算两段平方和

<!-- verify: s7-spawn -->

```velo
import std.async as jobs

fn squares(a: Int, b: Int) -> Int:
    var total = 0
    for i in a..b:
        total = total + i * i
    return total

fn main():
    left = jobs.spawn(lambda () => squares(1, 6))
    right = jobs.spawn(lambda () => squares(6, 11))
    a = jobs.join(left)
    b = jobs.join(right)
    println(a + b)
```

**输出**

```text
385
```

`jobs.spawn` 提交一个不接收参数的函数，返回任务句柄。先提交左右两段，再分别 `join` 一次，让两个任务有机会并行。区间 `[1, 6)` 和 `[6, 11)` 没有重叠，也没有漏掉 6。结果由主线程汇总和打印，避免多个线程争抢输出。十个数只是验证拆分思路，任务调度本身也有开销。

### GPU 内核把每个元素乘二

`@kernel` 函数描述单个计算单元要做的事。普通函数负责分配设备缓冲、提交工作组和下载结果。先检查 `available()`。没有可用计算适配器时，下面的程序显式选择 CPU 路径，输出仍然可核对。

<!-- verify: s7-kernel -->

```velo
from std.gpu import GpuBuffer, available
from std.test import assert_near

@kernel(workgroup = [4, 1, 1])
fn twice(a: Buffer[f32], mut out: Buffer[f32]):
    i = gpu.global_id().x
    if i < out.len():
        out[i] = a[i] + a[i]

fn main():
    xs = [1.0, 2.0, 3.0, 4.0]
    if available():
        a = GpuBuffer.from_slice(xs)
        out = GpuBuffer.from_slice([0.0] * 4)
        twice.dispatch(1, a, out)
        result = out.to_vec()
        for i in 0..4:
            assert_near(result[i], xs[i] * 2.0, 0.00001)
        println(sum(result))
    else:
        println(sum([x * 2.0 for x in xs]))
```

**输出**

```text
20
```

工作组有 4 个计算单元，`dispatch(1, ...)` 提交一组。每个计算单元只写自己负责的下标。主机逐项核对下载的结果，最后才求和。内核中不要读文件、打印、递归或动态扩容。真实的数据量还要考虑上传、下载、同步的时间。

```powershell
velo build main.vl --emit-wgsl -o gpu.exe
```

打开 `gpu.wgsl` 可检查生成的着色器。生成成功和设备实际完成运算是不同的验证目标。即使看到 20，也需要结合 `available()` 的结果判断走了哪条路径。

### 从火焰图定位热点

下面的函数计算平方和。`@inline(never)` 保留函数边界，方便在调用栈里找它。

<!-- verify: s7-profile -->

```velo
@inline(never)
fn energy(values: Vec[Int]) -> Int:
    var total = 0
    for i in 0..values.len():
        total = total + values[i] * values[i]
    return total

fn main():
    data = range(1, 1001)
    println(energy(data))
```

**输出**

```text
333833500
```

Studio 中选择“运行 → 性能剖析”。也可以使用终端。

```powershell
velo profile main.vl --mode instrument -o flame.html
velo build main.vl --fast --emit-asm -o hot.exe
.\hot.exe
```

在 `flame.html` 中搜索 `energy`，点击对应帧放大。累计耗时包括子调用，自身耗时扣除了子调用。宽度大的父函数有时只是在等待耗时的子函数。插桩会改变调用成本，比较机器码速度时单独运行原生程序。这个例子很短，用它学看图即可。

**只对已检查下标的程序和可信输入使用 `--fast`。** 这个预设展开为 `-O3 --lto -C target-cpu=native --unchecked-bounds`。越界可能损坏内存，针对本机指令集编译也可能使产物无法在其他 CPU 上运行。普通发布先采用下一步的 `-O2`。做性能比较时固定输入、核对输出、预热后重复测量，用中位数判断是否真有改善。

### 练习 1　整数向量加收尾

给定 1 到 6，使用 `i64x4` 对前四项向量化，剩余项用循环。求平方和。

**参考答案**

<!-- verify: s7-q1 -->

```velo
from std.simd import i64x4

fn main():
    xs = [1, 2, 3, 4, 5, 6]
    block = i64x4.load(xs, 0)
    var total = (block * block).reduce_sum()
    for i in 4..xs.len():
        total = total + xs[i] * xs[i]
    println(total)
```

**输出**

```text
91
```

### 练习 2　把任务正确切成两段

把 1 到 100 的和拆成两个任务，子任务不打印，只由主线程输出一个结果。

**参考答案**

<!-- verify: s7-q2 -->

```velo
import std.async as jobs

fn main():
    left = jobs.spawn(lambda () => sum(range(1, 51)))
    right = jobs.spawn(lambda () => sum(range(51, 101)))
    a = jobs.join(left)
    b = jobs.join(right)
    println(a + b)
```

**输出**

```text
5050
```

## 第 8 步　毕业项目，发布一个计分器

### 约定输入和交付物

比赛有 `n` 轮，第一项是非负整数 `n`，接下来给出恰好 `n` 个整数分数。分数允许为负，累计结果要在 `Int` 范围内。程序只输出总分。网页还应允许直接调用“加入一轮”的函数。

新建一个空文件夹，把程序保存为 `main.vl`。它使用 `std.wasm` 提供的读写接口，便于原生和浏览器版本共享相同的输入格式。

<!-- verify: s8-project -->

```velo
from std.wasm import scanner, println

### 将本轮得分累加到总分。
pub fn add(total: Int, points: Int) -> Int:
    return total + points

@cfg(arch = "wasm32")
@export("add")
fn web_add(total: Int, points: Int) -> Int:
    return add(total, points)

fn main():
    sc = scanner()
    n = sc.next_i64()
    var total = 0
    for _ in 0..n:
        total = add(total, sc.next_i64())
    println(total)
```

**输入**

```text
4 9 11 15 7
```

**输出**

```text
42
```

`###` 是文档注释，`pub` 让函数成为公开接口，`@cfg(arch = "wasm32")` 只在编译 WebAssembly 时保留下方的包装函数。`@export("add")` 把 `web_add` 以 `add` 这个名字提供给网页，避免原生构建引入不需要的外部导出符号。`main` 负责读取和循环，`add` 只做加法。这样既能用完整样例检查程序，又能单测其中一条计分规则。

### 交付一　Windows 原生程序

在项目目录打开 PowerShell。以下命令沿用第 4 步的命令行约定。

```powershell
velo check main.vl
velo build main.vl -O2 -o score.exe
"4 9 11 15 7" | .\score.exe
```

最后一条把同一份数据送到新程序，应得到 42。在 Windows x64 上可以把 `score.exe` 拷到另一目录再试一次。用终端运行便于看到结果，双击短程序时窗口可能一闪而过。这个程序没有额外的数据文件或动态库依赖需要你手工复制。发布其他程序时仍须单独检查应用自己打开的文件和库。

### 交付二　离线网页

```powershell
velo build main.vl --target wasm32-browser --emit-web-glue -o score.wasm
```

保留同目录中的 `score.wasm`、`score.js`、`score.html`。直接打开 `score.html`，按下面两种方式分别验证。

| 入口函数 | 填写的位置 | 填写内容 | 预期 |
| --- | --- | --- | --- |
| `main()` | 标准输入 | `4 9 11 15 7` | 42 |
| `add(i64, i64)` | 函数参数 | `35 7` | 42 |

选择 `main()` 后调用的是带读入的完整入口。直接选 `add` 时只需要两个参数，不需要轮数。每次点击运行都会得到新的实例，页面不会自动记住上一轮的积分。

### 交付三　离线 API 文档

```powershell
velo doc main.vl --no-std -o api
```

打开 `api/index.html`，搜索 `add`，核对函数签名和“将本轮得分累加到总分”这句说明。分发时要保留整个 `api` 目录。`--no-std` 使项目文档不附带整套标准库。想查标准库时，可从官网“API 文档”进入。

### 验收清单

- 用 `0` 测零轮，结果应为 0。用 `3 7 -10 3` 测负分，结果也应为 0。
- 在原生程序和网页入口分别运行同一组数据。若出现差异，先检查是否选错入口，或把轮数当作了分数。
- 修改计分规则后重新构建原生程序和网页，再重新生成文档。验收时把测试输入、预期输出和发布版本一起保存。

### 练习 1　双倍积分赛

每轮得分都翻倍再累计。保留原来的输入格式和网页导出能力，导出名改为 `reward`。

**参考答案**

<!-- verify: s8-q1 -->

```velo
from std.wasm import scanner, println

### 计算双倍奖励后的新总分。
pub fn reward(total: Int, points: Int) -> Int:
    return total + 2 * points

@cfg(arch = "wasm32")
@export("reward")
fn web_reward(total: Int, points: Int) -> Int:
    return reward(total, points)

fn main():
    sc = scanner()
    n = sc.next_i64()
    var total = 0
    for _ in 0..n:
        total = reward(total, sc.next_i64())
    println(total)
```

**输入**

```text
4 9 11 15 7
```

**输出**

```text
84
```

### 练习 2　统计达标轮数

分数至少为 60 的轮次计为达标，输出达标次数。导出一个判断单轮是否达标的 `passed` 函数。用 59 和 60 检查分界点。

**参考答案**

<!-- verify: s8-q2 -->

```velo
from std.wasm import scanner, println

### 及格记一分，未及格记零分。
pub fn passed(points: Int) -> Int:
    if points >= 60:
        return 1
    return 0

@cfg(arch = "wasm32")
@export("passed")
fn web_passed(points: Int) -> Int:
    return passed(points)

fn main():
    sc = scanner()
    n = sc.next_i64()
    var count = 0
    for _ in 0..n:
        count = count + passed(sc.next_i64())
    println(count)
```

**输入**

```text
5 60 59 99 0 80
```

**输出**

```text
3
```

---

**复验整本手册**　如果你有仓库源码、Rust 工具链和已构建的 Release 编译器，在仓库根目录执行下面的命令。普通读者可以直接使用 Studio，不需要安装 Rust 来学习这些程序。

```powershell
rustc --edition 2024 tools/verify_tutorial.rs -o target/verify_tutorial.exe
.\target\verify_tutorial.exe --velo .\target\release\velo.exe --artifacts
```

验证器把每个 `velo` 入口和同组的头文件、实现文件放进独立目录。它向 `velo run` 写入对应输入，检查进程是否成功退出，再逐字比较标准输出，只统一 Windows 和 Unix 换行。去掉 `--artifacts` 只运行示例，保留该选项还会检查预编译头、区域 IR、WGSL、火焰图、汇编、原生程序、Wasm 和 API 文档。输出目录位于 `target/tutorial/`，每个示例保留源码、测试数据、预期输出与实际输出。
